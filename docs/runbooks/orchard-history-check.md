# Orchard Pre-Cutover History Check

This runbook checks Asset-Orchard pool history from genesis through the
pre-cutover boundary inclusive and establishes pool solvency at a named audit
height and state root.

On `postfiat-wan-devnet-2`, `orchard_ingress_binding_v1` (`#482`) activated at
block 2263 and `asset_orchard_sound_circuits_v1` (`#497`) activated at block
2264, so the pre-cutover history window is **genesis (block 1) through block
2263 inclusive**. On another network, the pre-cutover window is block 1 through
`max(H_ingress, H_sound) - 1` inclusive.

Do not run these commands against a live validator or a live service data
directory. Never paste, print, pass as a command-line argument, or commit any
key, note seed, or raw wallet note file.

## Scope, coverage, and verdict rules

This audit answers two separate questions:

1. **Observed economic misuse in pre-cutover history (blocks `1..=2263`).**
   Requires authenticated, gap-free block coverage from block 1 through block
   2263 inclusive, established against your own verified archive—including
   verified absence of relevant shielded actions in any empty sub-range (for
   example, blocks 2260–2263 on `postfiat-wan-devnet-2` must be verified in
   your own archive rather than assumed from an earlier handoff or report).
2. **Pool solvency at a named tip `(H_audit, block_tip_hash, state_root)`.**
   Identify `H_audit`, `block_tip_hash`, and `state_root` separately from the
   pre-cutover cutoff. If `H_audit > 2263`, you must also include every accepted
   Asset-Orchard action in `2264..=H_audit` so cumulative commitments,
   nullifiers, and per-asset `live_total` values match the exact state at
   `H_audit`.

Record one of three outcomes for each question:

- **Reconciled ("no unexplained economic discrepancy in the covered history").**
  Only when every block `1..=H_audit` is authenticated, every on-chain output
  commitment and spent nullifier is uniquely matched, every action reconciles
  under Step 4, and per-asset unspent note sums equal `live_total` at
  `(H_audit, state_root)`. Even complete economic reconciliation establishes
  only "no unexplained economic discrepancy in the covered history": a
  historical zero-knowledge proof transcript does not reveal which private
  witness an old prover actually used.
- **Inconclusive.** Mandatory whenever any block in `1..=H_audit` is missing,
  any required output commitment lacks a verified opening/note, or any required
  swap pricing record is unavailable (for example, pre-pricing archive swaps
  that omit `pricing_claim`). An individual wallet's notes establish only that
  wallet's own coverage unless the combined verified note set opens every
  relevant output commitment in the covered history.
- **Discrepancy / Incident.** Mandatory whenever any verified note or action
  contradicts on-chain public fields, swap pair conservation or pricing rules,
  nullifier/anchor ordering, or per-asset `live_total`.

## What public chain data can and cannot establish

### Checkable without wallet notes (from a verified full canonical export)

Complete authenticated history (`blocks.json`, `batch_archive.json`,
`receipts.json`, and `shielded.json` from `postfiat-node snapshot-export`, or
an equivalent complete `NodeStore` reader) is enough to verify:

- Every accepted shielded action conserves public pool accounting per asset `A`:
  - `asset_orchard_ingress_v1` (replay-only historical ingress) and
    `asset_orchard_ingress_v2`: `+amount` to `ingress_total[A]` and
    `live_total[A]`; appends 1 unique `output_commitment`.
  - `asset_orchard_egress_v1` (disclosed egress) and
    `asset_orchard_private_egress_v1`: `+amount` to `egress_total[A]` and
    `-amount` from `live_total[A]` (never below zero); records 1 unique
    `nullifier`.
  - `shielded_swap_v1`: zero change to every asset's `live_total`; records 2
    unique `nullifiers` and appends 2 unique `output_commitments`.
  - `asset_orchard_private_primary_issue_v1`: debits `settlement_asset_id` by
    `settlement_value_atoms` and credits `native_nav_asset_id` by
    `mint_amount_atoms`; records 1 unique `nullifier` and appends 1 unique
    `output_commitment`.
  - `asset_orchard_private_primary_redeem_v1`: debits `native_nav_asset_id` by
    `mint_amount_atoms` and **credits `settlement_asset_id` by
    `settlement_value_atoms`**; records 1 unique `nullifier` and appends 1
    unique `output_commitment`.
- Rejected shielded actions emit zero nullifiers, zero output commitments, and
  zero balance changes.
- Replaying all blocks `1..=H_audit` reproduces the exact ordered
  `output_commitments`, exact `nullifiers` set, and exact per-asset
  `asset_orchard_balances` in `shielded.json` at `(H_audit, state_root)`.

### Only settleable with verified wallet notes

Public chain data alone cannot settle pre-cutover internal note authenticity or
pool-wide solvency:

1. **Pre-`orchard_ingress_binding_v1` deposits (`asset_orchard_ingress_v2`
   without `commitment_opening`).** Public data records the burned
   `(asset_id, amount)` and an opaque `output_commitment`; it does not prove
   that the note opens to that same asset and amount.
2. **Pre-`asset_orchard_sound_circuits_v1` proofs (`v4`/`v3` swaps and `v2`/`v1`
   private egress or `v2` private primary actions) and archive-allowlisted
   batches.** Before `v5`/`v3` activation at block 2264, historical circuit
   proofs (and on `postfiat-wan-devnet-2`, the 31 pre-pricing archive swaps at
   heights 17–596 and 28 pre-repin private egresses at heights 82–597 replayed
   without proof verification) do not by themselves establish per-asset
   conservation or exact input/output values.
3. **Full pool solvency.** Without verifying a unique opening and ownership
   check for every on-chain output commitment at `H_audit`, an observer cannot
   confirm that unspent note values sum to `live_total[A]` for every asset.

> **Key model note:** `postfiat-node orchard-scan --view-key-file` applies only
> to the legacy value-only Orchard pool. Asset-Orchard encrypts each `PFAOENC1`
> output to a per-note incoming viewing key derived from that note's seed, and
> wallets store `AssetOrchardWalletNote` JSON files locally. Full pool
> settlement requires verified coverage of every relevant output commitment from
> the participating holders. Participants do **not** need to hand spend-capable
> secrets to a central auditor: each holder can run Step 3 locally against the
> same verified snapshot and share only non-secret status reports and attested
> ownership checks.

## Prerequisites

- An isolated, single-user offline machine for any step that reads wallet note
  files.
- An immutable copy of a complete, unpruned read-replica or archive data
  directory covering block 1 through at least block 2263 (and through
  `H_audit`), never a live validator's directory.
- A `postfiat-node` binary built from `public/main` (`d5aaa8317` or later,
  post-`#482`, `#497`, and `#519`). Note: use global `postfiat-node --help` to
  inspect command syntax; individual `<subcommand> --help` is not supported and
  attempts to execute the subcommand.

## Step 1: Freeze original evidence, verify on a separate working copy, and export canonical JSON

Never run `postfiat-node verify-state` or `postfiat-node verify-shielded`
directly on your only copy of the evidence store:

- Normal store opening (`NodeStore::new` / `NodeStore::try_new`) can initialize
  a missing `.integrity.key` file inside `--data-dir`.
- `verify-state` calls `verify_blocks`, which runs ordered commit journal
  recovery (`recover_ordered_commit_journal`) before verifying history and can
  mutate a pending journal in place.

Freeze the original evidence first, record baseline hashes, run verification
and canonical export against a separate working copy, and check every JSON
`verified` field explicitly (the CLI prints JSON and exits 0 even if a report
sets `"verified": false`):

```bash
export AUDIT_ORIG_DIR="/path/to/immutable-evidence-original"
export AUDIT_WORK_DIR="/path/to/offline-audit-work"
export AUDIT_EXPORT_DIR="/path/to/offline-audit-export"
export AUDIT_META_DIR="/path/to/offline-audit-reports"

mkdir -p "$AUDIT_META_DIR"

# 1. Freeze the original evidence directory and record baseline SHA-256 hashes.
chmod -R a-w "$AUDIT_ORIG_DIR"
(cd "$AUDIT_ORIG_DIR" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) \
  > "$AUDIT_META_DIR/original-evidence.sha256"

# 2. Copy to a separate working directory for journal recovery and verification.
cp -a "$AUDIT_ORIG_DIR" "$AUDIT_WORK_DIR"
chmod -R u+w "$AUDIT_WORK_DIR"

# 3. Verify full state, shielded state, and local block range on the working copy.
postfiat-node verify-state --data-dir "$AUDIT_WORK_DIR" \
  > "$AUDIT_META_DIR/verify-state.json"
postfiat-node verify-shielded --data-dir "$AUDIT_WORK_DIR" \
  > "$AUDIT_META_DIR/verify-shielded.json"
postfiat-node history-status --data-dir "$AUDIT_WORK_DIR" \
  > "$AUDIT_META_DIR/history-status.json"

# 4. Require verified == true on every report and gap-free coverage from block 1
#    through at least 2263 (and up to H_audit == last_height).
jq -e '.verified == true and .block_log.verified == true and .shielded.verified == true' \
  "$AUDIT_META_DIR/verify-state.json"
jq -e '.verified == true' "$AUDIT_META_DIR/verify-shielded.json"
jq -e '.block_log_verified == true and .local_block_range.first_height == 1 and .local_block_range.last_height >= 2263 and .local_block_range.count == .local_block_range.last_height' \
  "$AUDIT_META_DIR/history-status.json"

# 5. Export complete canonical JSON (merges any *.jsonl append logs and redb
#    transactional storage into portable JSON files with snapshot_manifest.json).
postfiat-node snapshot-export \
  --data-dir "$AUDIT_WORK_DIR" \
  --snapshot-dir "$AUDIT_EXPORT_DIR" \
  > "$AUDIT_META_DIR/snapshot-manifest.json"
chmod -R a-w "$AUDIT_EXPORT_DIR"

# 6. Confirm the frozen original evidence directory is unchanged.
(cd "$AUDIT_ORIG_DIR" && sha256sum -c "$AUDIT_META_DIR/original-evidence.sha256")
```

Record `chain_id`, `genesis_hash`, `block_height` (`H_audit`), `block_tip_hash`,
and `state_root` from `$AUDIT_META_DIR/snapshot-manifest.json`, and confirm
`block_height == block_log.block_count`, `block_tip_hash == block_log.tip_hash`,
and `state_root == block_log.state_root` against `$AUDIT_META_DIR/verify-state.json`.

> **Why canonical export is required:** Reading raw `blocks.json`,
> `batch_archive.json`, `receipts.json`, or `shielded.json` directly from a
> synced store can miss data stored in `*.jsonl` append logs or the
> transactional `redb` backend. Always read from the verified
> `snapshot-export` directory (`$AUDIT_EXPORT_DIR`) or an equivalent `NodeStore`
> reader that merges append logs and transactional storage.

## Step 2: Run the public conservation and history-binding check (no keys)

Read `$AUDIT_EXPORT_DIR/blocks.json`, `$AUDIT_EXPORT_DIR/batch_archive.json`,
`$AUDIT_EXPORT_DIR/receipts.json`, `$AUDIT_EXPORT_DIR/shielded.json`, and
`$AUDIT_EXPORT_DIR/ledger.json` (canonical snapshot JSON has no `pftmac1:`
integrity trailer):

1. **Authenticate block continuity from genesis through `H_audit`.**
   - Verify blocks cover every integer height `1..=H_audit` with no gaps and
     exact parent-hash linkage (`block[h].header.parent_hash == block[h-1].block_hash`
     for `h > 1`). If any block in `1..=2263` (or `1..=H_audit`) is missing,
     stop and record **inconclusive**.
   - Record explicitly whether any shielded block exists in `2260..=2263` (and
     in `2264..=H_audit` if `H_audit > 2263`).
2. **Bind every shielded block to its exact archived batch and ordered receipts.**
   - For each block with `header.batch_kind == "shielded"`, locate the exact
     archived batch in `batch_archive.json` matching `header.batch_id`.
   - Bind each action at index `i` in `batch.actions` to its ordered receipt ID
     in `block.receipt_ids[i]` and the corresponding receipt in `receipts.json`
     (noting that `verify-blocks` already checks exact receipt-id sequence and
     any consensus-allowlisted legacy receipt-id drift).
3. **Replay every accepted Asset-Orchard action from genesis (`0` balances)
   through `H_audit` in block/action order:**
   - **Rejected actions (`receipt.accepted == false`):** zero nullifiers, zero
     commitments, zero balance changes.
   - **`asset_orchard_ingress_v1` (replay-only historical ingress) and
     `asset_orchard_ingress_v2`:** `+amount` to `ingress_total[asset_id]` and
     `live_total[asset_id]`; append `output_commitment` (must be unique). For
     `asset_orchard_ingress_v1`, also check that its embedded `note`
     (`AssetOrchardIngressNote`) recomputes `output_commitment` under
     `pool_domain` and matches `(asset_id, amount)`.
   - **`asset_orchard_egress_v1` (disclosed egress) and
     `asset_orchard_private_egress_v1`:** `+amount` to `egress_total[asset_id]`
     and `-amount` from `live_total[asset_id]` (must not underflow below 0);
     record `nullifier` (must be unique).
   - **`shielded_swap_v1`:** parse `payload.swap_json` (note that the 31
     allowlisted `postfiat-wan-devnet-2` pre-pricing archive swaps at heights
     17–596 use `ArchivedAssetOrchardSwapReplayAction` without `pricing_claim`).
     Zero change to every asset's `live_total`; record both `nullifiers` (must
     be unique) and append both `output_commitments` (must be unique).
   - **`asset_orchard_private_primary_issue_v1`:** resolve `settlement_asset_id`
     and `native_nav_asset_id` for `route_id`; debit `settlement_asset_id` by
     `settlement_value_atoms` and credit `native_nav_asset_id` by
     `mint_amount_atoms`; record the outer `nullifier` (must be unique) and
     append `output_commitment` (must be unique). Do **not** add the inner
     `output_validity_action.nullifier` to the spent nullifier set at creation.
   - **`asset_orchard_private_primary_redeem_v1`:** resolve `settlement_asset_id`
     and `native_nav_asset_id` for `route_id`; debit `native_nav_asset_id` by
     `mint_amount_atoms` and credit `settlement_asset_id` by
     `settlement_value_atoms`; record the outer `nullifier` (must be unique) and
     append `output_commitment` (must be unique). Again, do **not** add the
     inner `output_validity_action.nullifier` to the spent nullifier set at
     creation.
4. **Compare exact ordered outputs, exact sets, and exact balance maps against
   `$AUDIT_EXPORT_DIR/shielded.json` at `H_audit` (not merely counts):**
   - Exact ordered list equality for `shielded.orchard.output_commitments`.
   - Exact set equality for `shielded.orchard.nullifiers`.
   - Exact per-asset equality for every `(asset_id, ingress_total, egress_total, live_total)`
     entry in `shielded.orchard.asset_orchard_balances`.

Save the complete ordered list of accepted actions, their heights, batch IDs,
anchors, output commitments, and nullifiers for Step 4.

## Step 3: Verify saved wallet notes offline (no seeds on command arguments)

Create a private workspace with strict permissions:

```bash
export NOTES_DIR="/path/to/private-audit-notes"
mkdir -p "$NOTES_DIR"
chmod 700 "$NOTES_DIR"
```

Place copies of the participating wallets' saved `AssetOrchardWalletNote` JSON
files in `$NOTES_DIR` (mode `0600`). Never paste keys or seeds into a terminal,
never print them to stdout or logs, and never pass a seed on a command line.

> **CLI seed limitation (no argv secrets):** On `public/main` (`d5aaa8317`),
> `postfiat-node asset-orchard-scan` only accepts `--note-seed-hex HEX` as a
> command-line argument, which exposes the seed via process inspection (`ps`,
> `/proc/<pid>/cmdline`, or audit tracing). Do **not** run `asset-orchard-scan`
> with an expanded seed on argv. Use saved `AssetOrchardWalletNote` files
> exclusively. If a participant holds only a raw seed without a saved note file
> and cannot recover it via an offline library/stdin helper that reads the seed
> from a `0600` file, treat that note as unrecovered and mark pool-wide
> reconciliation **inconclusive**.

### 3a. Run `asset-orchard-note-status` on every saved wallet note file

```bash
mkdir -p "$AUDIT_META_DIR/note-status"
shopt -s nullglob
for note_file in "$NOTES_DIR"/*.json; do
  label="$(basename "$note_file" .json)"
  postfiat-node asset-orchard-note-status \
    --data-dir "$AUDIT_WORK_DIR" \
    --note-file "$note_file" \
    > "$AUDIT_META_DIR/note-status/${label}.status.json"
done
```

`asset-orchard-note-status` prints a non-secret `AssetOrchardNoteStatusReport`
JSON (never printing `nk`, `rivk`, `spend_auth_signing_key`, or `rseed`).

Note the schema field-name difference:

- A saved `AssetOrchardWalletNote` file stores the quantity under **`value`**.
- An `AssetOrchardNoteStatusReport` printed by `asset-orchard-note-status`
  stores that same quantity under **`amount`** (alongside `asset_id`,
  `output_commitment`, `nullifier`, `pool_output`, `spent`, `spendable`).

Step 4 below consumes the verified **`AssetOrchardNoteStatusReport`** objects
(`report.amount`, `report.asset_id`, `report.output_commitment`,
`report.nullifier`, `report.pool_output`, `report.spent`, `report.spendable`).

### 3b. Enforce membership and ownership consistency

`asset-orchard-note-status` validates `pool_id`, `pool_domain`, `asset_id`/
`value`, and commitment recomputation (`cmx`), and returns a report **even when
`pool_output` is `false`**. Furthermore, the saved-file path derives `nullifier`
from the file's supplied `nk` without checking that the file's
`(spend_auth_signing_key, nk, rivk)` actually controls the committed recipient
point `pk_d` (`spendable` means only `pool_output && !spent`).

Therefore, before admitting any `AssetOrchardNoteStatusReport` into Step 4:

1. **Require `pool_output == true`.** Reject any report with
   `pool_output != true` (do not count non-pool notes).
2. **Retain spent members.** Keep every note with `pool_output == true` and
   `spent == true` for historical action reconciliation in Step 4.
3. **Require ownership consistency before trusting `report.nullifier`.** A
   forged or corrupted saved file with a wrong `nk` would derive a bogus
   unspent nullifier for a commitment that was actually spent. Establish
   ownership consistency for every saved note file via at least one of:
   - Independently authenticated wallet custody (for example, a file produced
     by `decrypt_asset_orchard_wallet_note`, which rebuilds the wallet note
     from the seed with `build_asset_orchard_wallet_note_with_rho` and verifies
     exact equality), **or**
   - An offline cryptographic ownership check on the saved file verifying
     `ak = [spend_auth_signing_key] * SpendAuthG` and
     `pk_d == [CommitIvk(ak, nk, rivk)] * g_d` (R6), without printing any secret
     field.
   If ownership consistency cannot be verified for a note, mark that note
   unverified and treat pool-wide solvency as **inconclusive**.

## Step 4: Reconcile notes against every action and establish solvency (non-circular)

Deduplicate admitted `AssetOrchardNoteStatusReport` records by
`output_commitment`. If two files claim the same `output_commitment` with any
differing `asset_id`, `amount`, or `nullifier`, stop immediately and record a
**discrepancy**.

### 4a. Require complete output coverage before claiming solvency

Compare the unique verified `output_commitment` set (from Step 3 plus any
on-chain opened `asset_orchard_ingress_v1` commitments) against the full
on-chain `shielded.orchard.output_commitments` list at `H_audit`:

- Every commitment in `shielded.orchard.output_commitments` must appear in the
  unique verified set, and no verified record may refer to an absent commitment
  (exact set equality; zero unexplained outputs).
- If any on-chain `output_commitment` is missing from your verified set, you may
  still record per-action checks for the actions whose notes you do hold, but
  you **must** record **inconclusive** for pool-wide historical reconciliation
  and solvency.

### 4b. Reconcile every accepted action in exact transaction order

Walk all accepted Asset-Orchard actions from block 1 through `H_audit` in exact
block/batch/action order, maintaining the set of created-so-far unspent
commitments and the retained Merkle root history (`root_history`):

1. **Deposits (`asset_orchard_ingress_v1` and `asset_orchard_ingress_v2`).**
   Locate the verified note record matching `payload.output_commitment` and
   confirm `report.asset_id == payload.asset_id` and
   `report.amount == payload.amount`. (For `asset_orchard_ingress_v2` with
   `commitment_opening`, also confirm the opening matches.) Mark the commitment
   created and unspent at this position.
2. **Disclosed egress (`asset_orchard_egress_v1`).**
   Verify the explicit on-chain `(payload.output_commitment, payload.nullifier)`
   join directly: confirm `payload.output_commitment` was created earlier and is
   currently unspent, `payload.note.value == payload.amount`, its tag matches
   `AssetTag(payload.asset_id)`, and `payload.nullifier` matches the derived
   nullifier from `(pool_domain, payload.nk, payload.note.rho, payload.note.psi,
   payload.output_commitment)`. If a wallet note report is also present, confirm
   exact agreement. Mark the commitment spent under `payload.nullifier`.
3. **Private egress (`asset_orchard_private_egress_v1`, including allowlisted
   pre-repin archive egresses at heights 82–597).**
   Locate the unique earlier unspent verified note whose `report.nullifier ==
   payload.nullifier` and whose commitment existed under `payload.anchor` (a
   retained root at or before this action). Confirm
   `report.asset_id == payload.asset_id` and `report.amount == payload.amount`.
   Mark that commitment spent under `payload.nullifier`.
4. **Swaps (`shielded_swap_v1`, both `AssetOrchardSwapAction` and allowlisted
   pre-pricing archive swaps at heights 17–596).**
   Parse `payload.swap_json`. Locate the two earlier unspent verified input
   notes `in0` and `in1` matching `nullifiers[0]` and `nullifiers[1]` (both
   created before and included under `anchor`), and locate the two verified
   output notes `out0` and `out1` matching `output_commitments[0]` and
   `output_commitments[1]`:
   - **Exact two-note pair permutation (required for all swaps):** Confirm that
     the two output `(asset_id, amount)` pairs equal the two input pairs in the
     same order or swapped: either `((in0.asset_id, in0.amount), (in1.asset_id,
     in1.amount)) == ((out0.asset_id, out0.amount), (out1.asset_id,
     out1.amount))` or `((in0.asset_id, in0.amount), (in1.asset_id, in1.amount))
     == ((out1.asset_id, out1.amount), (out0.asset_id, out0.amount))`. (Sum
     equality per asset is weaker than the swap circuit rule and is not
     sufficient.)
   - **Input role order and floor pricing (where `pricing_claim` is present):**
     Confirm `AssetTag(in0.asset_id)` equals the public base tag,
     `AssetTag(in1.asset_id)` equals the public quote tag, and
     `in1.amount == floor(in0.amount * ratio_numerator / ratio_denominator)`
     under the swap's `pricing_claim`, and confirm `pricing_claim` matches the
     applicable consensus price/band or FX-fix record at that block height.
   - **Pre-pricing archive swaps (no `pricing_claim` in `swap_json`):** The
     two-note pair permutation check still applies; record swap price
     compliance for those historical batches as **unavailable on chain** (or
     separately evidenced) and reflect that gap as **inconclusive** for
     historical price compliance unless independent price evidence exists.
   Mark `in0` and `in1` spent under `nullifiers[0..2]` and mark `out0` and
   `out1` created and unspent at this position.
5. **Private primary issue and redeem (`asset_orchard_private_primary_issue_v1`
   and `asset_orchard_private_primary_redeem_v1`).**
   Locate the unique earlier unspent verified input note matching the outer
   `payload.nullifier` (under `payload.anchor`) and the verified output note
   matching `payload.output_commitment`:
   - For **issue**: confirm input note is `(settlement_asset_id,
     settlement_value_atoms)` and output note is `(native_nav_asset_id,
     mint_amount_atoms)`.
   - For **redeem**: confirm input note is `(native_nav_asset_id,
     mint_amount_atoms)` and output note is `(settlement_asset_id,
     settlement_value_atoms)`.
   - Parse `payload.output_validity_action_json` and confirm the output note's
     derived `report.nullifier` equals `output_validity_action.nullifier`.
     (Remember: this published output nullifier is **not** a spent nullifier at
     creation; it only enters `shielded.orchard.nullifiers` if that output note
     is later spent.)
   Mark the input commitment spent under the outer `payload.nullifier` and mark
   `payload.output_commitment` created and unspent at this position.

### 4c. Complete nullifier reconciliation and non-circular solvency check

1. **Exact nullifier match:** Confirm the set of all spent nullifiers matched
   in Step 4b equals `shielded.orchard.nullifiers` at `H_audit` (zero
   unexplained spends, zero unmatched on-chain nullifiers).
2. **Union-of-assets unspent sum:** Let `U` be the set of unique verified notes
   created in `1..=H_audit` that were never matched to any spend in Step 4b
   (each must also have `report.spendable == true`). Let `Assets` be the union
   of all `asset_id` values present in `U` and all `asset_id` values present in
   `shielded.orchard.asset_orchard_balances` (treating any asset absent from
   `asset_orchard_balances` as `live_total = 0`).
3. **Per-asset solvency equality:** For every asset `A` in `Assets`, confirm:
   `sum(report.amount for report in U where report.asset_id == A) == live_total[A]`.
4. **Zero unexplained items gate:** Report solvency at
   `(H_audit, block_tip_hash, state_root)` **only** when unexplained outputs = 0,
   unexplained spends = 0, missing blocks = 0, unverified ownership notes = 0,
   and every asset in `Assets` balances exactly.

## Step 5: Record separate outcomes and clean up

Record a non-secret audit summary containing no keys, seeds, raw wallet note
files, or private openings:

- **Chain and archive identity:** `chain_id`, `genesis_hash`, baseline SHA-256
  manifest hash of `$AUDIT_ORIG_DIR`, pre-cutover window checked (`1..=2263`
  inclusive), and whether any shielded actions occurred in `2260..=2263`.
- **Solvency snapshot identity:** `H_audit`, `block_tip_hash`, `state_root`,
  and intervening action coverage (`2264..=H_audit` if `H_audit > 2263`).
- **Verdict 1 — Observed economic misuse (`1..=2263`):** `reconciled` ("no
  unexplained economic discrepancy in the covered history"), `inconclusive`
  (naming every missing block, unopened output commitment, unverified note, or
  missing price record), or `discrepancy` (naming the exact height, batch ID,
  and invariant violated).
- **Verdict 2 — Pool solvency at `(H_audit, state_root)`:** `solvent` (with
  unique commitment count, spent nullifier count, unspent note count, and
  per-asset `live_total` totals, zero unexplained outputs/spends),
  `inconclusive` (naming missing coverage), or `insolvent / discrepancy`.

If any check reports a **discrepancy**, stop, preserve `$AUDIT_ORIG_DIR` and
`$AUDIT_EXPORT_DIR`, follow [incident-response.md](incident-response.md), and do
not publish keys, seeds, or exploit details in public channels.

Remove temporary working copies and temporary note copies from `$NOTES_DIR`
when finished (leaving `$AUDIT_ORIG_DIR` preserved if retained for incident
response).
