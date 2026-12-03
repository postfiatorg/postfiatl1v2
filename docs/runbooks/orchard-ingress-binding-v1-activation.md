# Orchard Ingress Binding v1 Activation

This runbook switches on `orchard_ingress_binding_v1` on a running network. It is
a consensus change behind a governed activation height. While no height is set,
archived blocks replay unchanged and every upgraded node refuses ingress actions
that carry `commitment_opening`, keeping old and new binaries in agreement during
a rolling upgrade.

## What changes at the activation height `H`

From block `H` on:

1. **Asset-Orchard ingress v2 verifies commitment binding.** Every
   `AssetOrchardIngressV2` action must carry `commitment_opening` containing five
   64-character lowercase hex fields (`g_d`, `pk_d`, `rho`, `psi`, `rcm`).
   Consensus checks canonical non-identity Pallas points (`g_d`, `pk_d`),
   canonical base fields (`rho`, `psi`), canonical nonzero scalar (`rcm`), and
   recomputes the Sinsemilla note commitment under the chain's `pool_domain`,
   `AssetTag(asset_id)`, and burned `amount`. Missing openings are refused
   (`asset_orchard_ingress_v2_missing_commitment_opening`), malformed fields are
   refused (`asset_orchard_ingress_v2_invalid_commitment_opening`), and a
   recomputed commitment that does not match `output_commitment` is refused
   (`asset_orchard_ingress_v2_commitment_mismatch`).
2. **Disclosed egress runs governed egress policy checks.** `AssetOrchardEgressV1`
   invokes the same governed policy check (`AssetOrchardEgressPolicyRegistry`) as
   `AssetOrchardPrivateEgressV1`. Because disclosed egress carries no policy
   binding fields, it is refused for any asset with an active governed policy
   record (`asset_orchard_egress_policy_mismatch`) and for any ungoverned asset
   once global egress-policy activation is in force
   (`asset_orchard_egress_policy_not_governed`). Before `H`, disclosed egress
   keeps its historical pre-activation check order for replay compatibility.

A new chain can enable this rule from block 1 in `genesis.json`:
`"orchard_ingress_binding_v1_activation_height": 1`. Existing genesis files omit
the field so their bytes and hashes remain unchanged.

## Rollout order

Follow this order strictly on a running network. An unupgraded node drops the
unknown `commitment_opening` field on deserialization and computes a different
`batch_id`, refusing the block with `shielded batch id mismatch` (and refusing
`private_action_submit` with `private_action_unknown_fields`).

1. **Upgrade every validator and syncing/archive node first** with
   `orchard_ingress_binding_v1_activation_height` still unset:
   - Upgraded builders (`postfiat-node asset-orchard-ingress-create`,
     `pftl_swapd`, and `wallet-web` `buildAssetOrchardIngressPayload`) omit
     `commitment_opening` while the chain reports the height is unset.
   - Upgraded nodes refuse any `AssetOrchardIngressV2` carrying
     `commitment_opening` at admission, proposal, batch build, commit, and
     replay with `asset_orchard_ingress_v2_commitment_opening_not_active`, so no
     deposit carrying the field can enter a block while older binaries remain on
     the network.
   - Verify the release replays the archived chain cleanly:

     ```bash
     scripts/release-replay-check CANDIDATE_BINARY --work-dir /tmp/replay-check
     ```

2. **Upgrade `wallet-proxy` second** so the private-action gateway and shielded
   ingress routes recognize the optional `commitment_opening` field and enforce
   its strict five-field schema.
3. **Ratify `orchard_ingress_binding_v1_activation_height` at a strictly future
   block `H`** through governance:

   ```bash
   postfiat-node ratify-orchard-ingress-binding-v1-activation-height \
     --validators CSV --height H --amendment-file amendment.json
   ```

   Pick `H` far enough ahead of the amendment block to let in-flight legacy
   deposits settle. Sign with `governance-authorization-sign`, assemble with
   `governance-amendment-assemble`, and submit through the governance round.
   A height at or before the amendment block is refused
   (`invalid_orchard_ingress_binding_v1_activation_height`). Zero and paused
   amendments are refused.
4. **Clients begin attaching `commitment_opening` automatically once chain status
   reports the height is set.**
   - `status` reports `orchard_ingress_binding_v1_activation_height: H` and
     `orchard_ingress_binding_v1_active` (`false` before `H`, `true` from `H`).
   - `private_readiness` reports `orchard_ingress_binding` (`governance_kind`,
     `effective_height`, `active_at_next_height`) and includes
     `orchard_ingress_binding_v1_activation_absent` while unset or
     `orchard_ingress_binding_v1_activation_pending` while `next_height < H`.
     Because either reason sets top-level `private_readiness.ready` to `false`
     throughout Rollout Steps 1–4 until `tip.height + 1 >= H`, external wallets
     and operator health gates must inspect
     `orchard_ingress_binding.effective_height` (or
     `status.orchard_ingress_binding_v1_activation_height`) rather than blocking
     pre-activation deposits on top-level `private_readiness.ready`.
   - **Window between ratification and `H`:** every validator is already upgraded
     before step 3. Once the height is set, clients attach `commitment_opening`
     immediately. During blocks before `H`, validators accept bound deposits
     after verifying their `commitment_opening` (refusing malformed or
     mismatched openings) and continue accepting in-flight legacy deposits
     without `commitment_opening`. From block `H` onward, `commitment_opening`
     is mandatory.

## What `commitment_opening` publishes and privacy boundary

Once `orchard_ingress_binding_v1_activation_height` is set, each new
`AssetOrchardIngressV2` payload publishes five note-commitment inputs alongside
the already-public `asset_id` and `amount`:

- `g_d` and `pk_d`: the recipient diversified base and transmission key points;
- `rho` and `psi`: the note domain/nullifier-input field elements;
- `rcm`: the Sinsemilla note-commitment trapdoor scalar.

Together with `pool_domain`, `AssetTag(asset_id)`, and `amount`, these five
values open the Sinsemilla commitment `output_commitment` in public consensus
state, RPC relays, and permanent block archives.

What remains hidden: `nk`, `rivk`, `spend_auth_signing_key`, `rseed`, and
`diversifier` are never included in `commitment_opening`. Because spend
nullifiers depend on `nk` through Poseidon and spend-authorization verification
keys (`rk`) are freshly rerandomized per spend, an external observer without
`nk` cannot compute the spend nullifier or link `(g_d, pk_d)` to `rk` on
private egress or private-primary input spends. Anyone who holds `nk` can derive
the deposit's spend nullifier directly from the published `rho`, `psi`, and
`output_commitment` without decrypting `PFAOENC1`.

**Partial reversal of `P0-PRIVACY-02`:** Publishing these five opening fields
partially reverses the July 2026 `P0-PRIVACY-02` change that omitted note-opening
fields from `AssetOrchardIngressV2` (see the `P0-PRIVACY-02` addendum in
`docs/status/OPEN-SOURCE-PRODUCTIONIZATION-AUDIT-20260716.md`). Consensus needs
verifiable binding between the public burn (`asset_id`, `amount`, chain
`pool_domain`) and the inserted `output_commitment`, which an opaque commitment
without a proof or opening does not check. Mandatory `PFAOENC1` authenticated
note ciphertext (no plaintext fallback), fail-closed JSON inspection, and
swap-output confidentiality remain unchanged. Replacing plaintext
`commitment_opening` with a zero-knowledge commitment-opening proof is deferred
to a future ingress version.

**Fresh note seed required for every deposit:** `g_d`, `pk_d`, `rho`, `psi`, and
`rcm` are derived deterministically from `note_seed_hex` with no per-note
diversifier rotation. Reusing a `note_seed_hex` across two deposits publishes
identical `(g_d, pk_d)` values on chain and links those deposits to the same
recipient. Every deposit must use a fresh 32-byte CSPRNG `note_seed_hex`.
`postfiat-node asset-orchard-ingress-create` generates a fresh random seed by
default when `--note-seed-hex` is omitted (while keeping `--note-seed-hex` as an
explicit flag), and `asset-orchard-local-service` always derives each note from
OS CSPRNG entropy.

The node/CLI builder (`create_asset_orchard_ingress`) maintains a local-only
index (`asset-orchard-ingress-seed-index.v1.json`) under `--data-dir` keyed by
SHA3-384 digests of `note_seed_hex` and `(g_d, pk_d)`, failing closed on I/O or
index corruption errors and never bypassed by `--overwrite`. Together with the
local prover vault check (`asset-orchard-local-service`) and the `wallet-web`
builder (`buildAssetOrchardIngressPayload` / `LocalAssetOrchardProverClient`),
duplicate seeds or recipient `(g_d, pk_d)` openings are refused with
`asset_orchard_ingress_reused_note_seed`.

- **What this refusal protects against:** accidental reuse of a note seed or
  derived recipient `(g_d, pk_d)` across deposits built against the same
  `--data-dir` (across separate processes and even with `--overwrite`),
  duplicate `output_commitment` already present in the local shielded pool,
  duplicate `(g_d, pk_d)` across notes stored in the same
  `asset-orchard-local-service` vault directory, and duplicate `(g_d, pk_d)`
  within a `LocalAssetOrchardProverClient` instance or caller-provided
  `seenNoteSeeds`/`existingNotes` collection in `wallet-web`.
- **What this refusal does not protect against:** the index is strictly local
  and never enters consensus, snapshots, or state roots. It does not prevent
  reusing a seed across different hosts or different `--data-dir` / vault
  directories, after deleting or resetting the local index file, across browser
  reloads when the caller does not pass persisted note history, or when a
  caller constructs and submits raw ingress payloads outside these builders.
  Consensus enforces `output_commitment` uniqueness and note-commitment
  binding, not global `(g_d, pk_d)` uniqueness.

## Check it

- `postfiat-node verify-governance` passes on every validator and lists the
  committed height `H`.
- `status` reports `orchard_ingress_binding_v1_activation_height: H` and
  `orchard_ingress_binding_v1_active: false` before `H` (`true` at/after `H`).
- `private_readiness` reports `orchard_ingress_binding.effective_height == H`
  and `active_at_next_height` flipping to `true` at tip `H - 1`.
- After `H`, `verify-blocks` passes on every validator.

## The way back

- **Before the amendment block:** do not submit it, or ratify with `--paused` /
  `--veto-until-height`.
- **After the amendment block:** the activation height is one-way (earliest
  committed height wins). Any later amendment that does not move the height
  strictly earlier (`value >= current`) is refused with
  `orchard_ingress_binding_v1_activation_not_earlier`. A strictly earlier future
  height (`block_height < value < current`) pulls activation forward and passes
  `verify-governance` and `verify-blocks`. Stopping activation before `H` or
  changing rules after `H` requires a software release.
