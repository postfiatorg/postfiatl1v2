# Orchard Pre-Cutover History Check

This runbook checks Asset-Orchard pool history from before the two December 2026
repairs went live (`orchard_ingress_binding_v1` from block 2263 and
`asset_orchard_sound_circuits_v1` from block 2264 on `postfiat-wan-devnet-2`, or
any pre-cutover window on another network).

Do not run these commands against a live validator or a live service data
directory. Never put keys, note seeds, or raw wallet note files in a repository,
issue, pull request, or shared log.

## What public chain data can and cannot prove

### Checkable without viewing keys

Public block history (`blocks.json`, `batch_archive.json`, `receipts.json`, and
`shielded.json`) is enough to verify:

- Every accepted shielded action conserves public value:
  `public_in == public_out + delta(asset_orchard_balances[asset_id].live_total)`.
- No asset's `live_total` rises without an accepted deposit
  (`asset_orchard_ingress_v2`) or primary issue
  (`asset_orchard_private_primary_issue_v1`), and no `live_total` underflows.
- Rejected shielded actions change neither pool balances, nullifiers, nor output
  commitments.
- Every accepted nullifier and output commitment is unique, and replaying the
  block log reproduces `shielded.json` exactly.

### Only settleable with wallet note seeds or saved wallet note files

Public chain data cannot prove internal note authenticity before the cutover
heights:

1. **Pre-`orchard_ingress_binding_v1` deposits (`asset_orchard_ingress_v2` without
   `commitment_opening`).** Public data proves the transparent burn of
   `(asset_id, amount)` and records an opaque `output_commitment`. It does not
   prove the note behind `output_commitment` committed to that same asset and
   amount.
2. **Pre-`asset_orchard_sound_circuits_v1` private egress (`v2`) and private
   primary (`v2`) spends.** Before circuit `v3`, two under-constrained gates
   meant a valid proof did not rule out spending a note of smaller value or
   another asset, as long as the shared pool `live_total` for the withdrawn
   asset covered the withdrawal.
3. **Pre-`asset_orchard_sound_circuits_v1` swaps (`v4` and `v3`).** Under the
   same circuit bugs, a pre-cutover swap proof alone does not guarantee per-asset
   value conservation between its hidden input notes and hidden output notes.
4. **Full shielded pool solvency.** Without opening the notes behind the
   unspent commitments, an observer cannot confirm that the sum of unspent note
   values for every asset equals `asset_orchard_balances[asset_id].live_total`
   and that no unexplained unspent commitment exists.

> **Key model note:** `postfiat-node orchard-scan --view-key-file` applies only
> to the legacy value-only Orchard pool. Asset-Orchard encrypts each `PFAOENC1`
> output to a per-note incoming viewing key derived from that note's
> `note_seed_hex`, and wallets store decrypted `AssetOrchardWalletNote` JSON
> files locally. Full settlement therefore requires collecting the note seeds or
> saved wallet note files from every wallet that held notes in the audited
> window.

## Prerequisites

- An isolated, single-user offline machine for any step that touches wallet note
  files or note seeds.
- A read-only copy of a synced read replica's data directory (or a verified
  offline archive replay directory), never a live validator's directory.
- A `postfiat-node` binary built from `public/main` (post-`#482` and `#497`).

## Step 1: Copy and verify the offline store

Copy the read replica or archive store into a working audit directory and check
its structural integrity first:

```bash
export AUDIT_DIR="/path/to/offline-audit-copy"

postfiat-node verify-state --data-dir "$AUDIT_DIR"
postfiat-node verify-shielded --data-dir "$AUDIT_DIR"
```

Both commands must report verified state with zero errors before you proceed.
Keep `$AUDIT_DIR` read-only for the rest of the audit.

## Step 2: Run the public conservation check (no keys)

Inspect every shielded block in the target window from `blocks.json`,
`batch_archive.json`, and `receipts.json` (strip any trailing `pftmac1:`
integrity line before JSON parsing):

1. Start from the per-asset `live_total` balances at the block before the window
   (or genesis `0` if replaying from block 1).
2. For each shielded block, match each action in `batch_archive.json` to its
   receipt in `receipts.json`.
3. Verify:
   - Rejected actions emit zero nullifiers, zero commitments, and zero balance
     changes.
   - `asset_orchard_ingress_v2` adds `+amount` to `live_total[asset_id]` and
     appends one unique `output_commitment`.
   - `asset_orchard_egress_v1` and `asset_orchard_private_egress_v1` subtract
     `-amount` from `live_total[asset_id]` (never below zero) and record one
     unique `nullifier`.
   - `shielded_swap_v1` changes no asset's `live_total`, records two unique
     `nullifiers`, and appends two unique `output_commitments`.
   - `asset_orchard_private_primary_issue_v1` and
     `asset_orchard_private_primary_redeem_v1` apply their exact public pool
     deltas and record one unique `nullifier` and one unique
     `output_commitment`.
4. Confirm that replayed per-asset totals, nullifier count, and commitment count
   at the tip equal `shielded.json`.

Record the complete list of accepted actions, commitments, and nullifiers for
Step 4.

## Step 3: Recover and verify wallet notes (offline, with wallet keys)

Create a private workspace with strict permissions:

```bash
export NOTES_DIR="/path/to/private-audit-notes"
mkdir -p "$NOTES_DIR"
chmod 700 "$NOTES_DIR"
```

Prefer existing saved `AssetOrchardWalletNote` JSON files from each wallet's
vault over CLI seed flags whenever they exist, because `--note-seed-hex` exposes
the seed in the host process table (`ps`).

### 3a. Recover notes when only per-note seeds are available

For each note seed held by a participating wallet, scan the offline store copy:

```bash
postfiat-node asset-orchard-scan \
  --data-dir "$AUDIT_DIR" \
  --note-seed-hex "$NOTE_SEED_HEX" \
  --note-file "$NOTES_DIR/note-<label>.json"
```

`asset-orchard-scan` scans every `PFAOENC1` entry in
`shielded.orchard.asset_orchard_outputs`, decrypts the matching ciphertext,
recomputes the Sinsemilla note commitment under the chain's `pool_domain`, and
verifies it matches the on-chain `output_commitment`.

### 3b. Verify commitment opening, nullifier, and spend status

Run `asset-orchard-note-status` on every saved or recovered wallet note file:

```bash
postfiat-node asset-orchard-note-status \
  --data-dir "$AUDIT_DIR" \
  --note-file "$NOTES_DIR/note-<label>.json"
```

Each call verifies that:

- The note opening (`g_d`, `pk_d`, `rho`, `psi`, `rcm`) recomputes
  `output_commitment` for `(asset_id, amount)` under `pool_domain`.
- `pool_output` is `true` (the commitment is present on chain).
- `nullifier` is the Poseidon nullifier derived from `(pool_domain, nk, rho,
  psi, output_commitment)`.
- `spent` and `spendable` match `shielded.orchard.nullifiers`.

## Step 4: Reconcile notes against every pre-cutover action and pool totals

Using the verified note list from Step 3 and the action list from Step 2, check
all five invariants:

1. **Every pre-cutover deposit matches its note.** For each accepted
   `asset_orchard_ingress_v2`, locate the note with the same
   `output_commitment` and confirm `note.asset_id == payload.asset_id` and
   `note.amount == payload.amount`.
2. **Every pre-cutover private egress matches its spent note.** For each
   accepted `asset_orchard_private_egress_v1`, locate the note whose derived
   `nullifier` equals `payload.nullifier` and confirm
   `note.asset_id == payload.asset_id` and `note.amount == payload.amount`.
3. **Every pre-cutover swap conserves value per asset.** For each accepted
   `shielded_swap_v1`, locate the two spent notes by `nullifiers` and the two
   created notes by `output_commitments`. Confirm that for every asset involved,
   `sum(input_amounts[asset]) == sum(output_amounts[asset])` and that the ratio
   matches the public `pricing_claim`.
4. **Every pre-cutover private primary issue or redeem matches its notes.** Match
   the spent input `nullifier` and created `output_commitment` to their notes
   and confirm the amounts and assets match the public settlement and NAV fields.
5. **Full pool solvency and zero unexplained outputs.** Collect every note with
   `spendable == true`:
   - Confirm every commitment in `shielded.orchard.output_commitments` whose
     nullifier is absent from `shielded.orchard.nullifiers` is present in your
     verified note set (zero unexplained unspent commitments).
   - For every asset `A` in `shielded.orchard.asset_orchard_balances`, confirm:
     `sum(note.amount for unspent notes of asset A) == live_total[A]`.
   - Confirm `total_commitments - total_nullifiers == count(unspent_notes)`.

## Step 5: Record outcome and clean up

- **If every check passes:** Record the height range checked, the store state
  root, the count of verified commitments and nullifiers, and the per-asset
  solvency confirmation (no keys, seeds, or note openings).
- **If any check fails:** Stop, preserve the offline audit copy, treat the
  discrepancy as a security incident under
  [incident-response.md](incident-response.md), and do not publish raw keys or
  unredacted exploit details in public channels.
- Remove temporary recovered note files from `$NOTES_DIR` when finished.
