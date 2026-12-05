# Orchard Pre-Cutover History Check

This runbook checks Asset-Orchard pool history from genesis through the
pre-cutover boundary inclusive and establishes pool solvency at a named audit
height and state root.

On `postfiat-wan-devnet-2`, `orchard_ingress_binding_v1` (`#482`) activated at
block 2263 and `asset_orchard_sound_circuits_v1` (`#497`) activated at block
2264, so the pre-cutover history window is **genesis (block 1) through
`H_PRE_CUTOVER = 2263` inclusive**. On another network, set
`H_PRE_CUTOVER = max(H_ingress, H_sound) - 1` (or `0` if both activated at
block 1); the two fixed archive allowlists named below (31 pre-pricing swaps
at heights 17–596 and 28 pre-repin private egresses at heights 82–597) apply
only to `postfiat-wan-devnet-2`.

Do not run these commands against a live validator or a live service data
directory. Never paste, print, pass as a command-line argument, or commit any
key, note seed, or raw wallet note file. Treat `AssetOrchardNoteStatusReport`
outputs and any linked note inventories as **confidential audit evidence**:
never commit them or paste them into public issues, pull requests, logs, or
chat.

## Scope, coverage, and separate verdict gates

This audit answers two separate questions with **two independent verdict
gates**:

### Verdict 1 — Observed economic misuse in pre-cutover history (`1..=H_PRE_CUTOVER`)

- **Height and scope:** Block 1 through `H_PRE_CUTOVER` inclusive (`1..=2263`
  on `postfiat-wan-devnet-2`). Missing evidence in later blocks
  `(H_PRE_CUTOVER + 1)..=H_audit` does **not** invalidate Verdict 1 when
  `1..=H_PRE_CUTOVER` is completely authenticated and reconciled.
- **Required evidence:**
  - Authenticated, gap-free block coverage from block 1 through `H_PRE_CUTOVER`
    inclusive against your own verified archive (empty when
    `H_PRE_CUTOVER == 0`)—including verified absence of relevant shielded
    actions in any empty sub-range (for example, blocks 2260–2263 on
    `postfiat-wan-devnet-2` must be verified in your own archive rather than
    assumed from an earlier handoff or report), with `chain_id` and
    `genesis_hash` matched against an independent trusted source.
  - Verified opening evidence for every **Asset-Orchard** commitment created in
    `1..=H_PRE_CUTOVER`, independently authenticated ownership/nullifier
    evidence for every privately matched **Asset-Orchard** spend in
    `1..=H_PRE_CUTOVER`, and a verified explicit join for every disclosed
    **Asset-Orchard** egress in `1..=H_PRE_CUTOVER` (when zero accepted
    Asset-Orchard actions occurred in `1..=H_PRE_CUTOVER`—including when
    value-only Orchard actions occurred—zero typed openings or wallet notes are
    required, though all Orchard-family actions in `1..=H_PRE_CUTOVER` must
    still pass Step 2's shared pool replay).
  - Authenticated consensus pricing records for every swap in
    `1..=H_PRE_CUTOVER` carrying a `pricing_claim` (and independent price
    evidence if price compliance is claimed for pre-pricing archive swaps).
- **Outcomes (discrepancy takes precedence over gaps):**
  - **`discrepancy / incident`:** Mandatory whenever **any** verified note or
    action in `1..=H_PRE_CUTOVER` contradicts on-chain public fields, deposit
    `(asset_id, amount)` binding, swap two-note pair conservation, swap price
    rules (against an authenticated price record), or nullifier/anchor
    ordering—**even when other blocks, notes, or price records are missing**
    (record both every verified discrepancy and every remaining coverage gap).
  - **`reconciled` ("no unexplained economic discrepancy in the covered
    pre-cutover history"):** Only when zero discrepancies exist in
    `1..=H_PRE_CUTOVER`, every block `1..=H_PRE_CUTOVER` is authenticated,
    Step 2's shared Orchard-family public replay matches `1..=H_PRE_CUTOVER`,
    every **Asset-Orchard** commitment and **Asset-Orchard** spend in
    `1..=H_PRE_CUTOVER` is uniquely matched with the required
    opening/ownership/nullifier evidence (vacuously satisfied when zero
    accepted Asset-Orchard actions occurred in `1..=H_PRE_CUTOVER`), and every
    swap's pair conservation and price compliance are verified. When zero
    discrepancies exist in `1..=H_PRE_CUTOVER`, if pre-pricing archive swaps
    omit `pricing_claim` and lack independent price evidence, record
    **historical price compliance** as `inconclusive` even when value and
    two-note pair conservation across `1..=H_PRE_CUTOVER` are reconciled. Even
    complete economic reconciliation establishes only "no unexplained economic
    discrepancy in the covered history": a historical zero-knowledge proof
    transcript does not reveal which private witness an old prover actually
    used.
  - **`inconclusive`:** Whenever no discrepancy is found in
    `1..=H_PRE_CUTOVER`, yet any block in `1..=H_PRE_CUTOVER` is missing, any
    required opening or ownership/nullifier evidence for an **Asset-Orchard**
    action in `1..=H_PRE_CUTOVER` is missing, or any required historical swap
    pricing record is unavailable.

### Verdict 2 — Pool solvency at named tip `(H_audit, block_tip_hash, state_root)`

- **Height and scope:** Block 1 through `H_audit` inclusive
  (`H_audit >= H_PRE_CUTOVER`). Identify `H_audit`, `block_tip_hash`, and
  `state_root` separately from `H_PRE_CUTOVER`. If `H_audit > H_PRE_CUTOVER`,
  include every accepted Orchard-family action in
  `(H_PRE_CUTOVER + 1)..=H_audit` (both Asset-Orchard and any value-only
  Orchard actions sharing `shielded.orchard`) so cumulative commitments,
  nullifiers, family partitions, and per-asset `ingress_total`, `egress_total`,
  and `live_total` match `shielded.json` at `(H_audit, state_root)`.
- **Required evidence:**
  - Authenticated, gap-free block coverage from block 1 through `H_audit`
    inclusive (with `chain_id` and `genesis_hash` matched against the
    independent trusted source; empty when `H_audit == 0`).
  - Exact public accounting replay across all accepted Orchard-family actions
    matching the shared pool lists (`shielded.orchard.output_commitments`,
    `shielded.orchard.nullifiers`, and `root_history`), the exact family
    partition (`encrypted_outputs` for value-only Orchard actions and
    `asset_orchard_outputs` for Asset-Orchard actions), and every asset's
    `(ingress_total, egress_total, live_total)` in
    `shielded.orchard.asset_orchard_balances` in `shielded.json`.
  - Complete unique opening coverage for every Asset-Orchard commitment in
    `shielded.orchard.asset_orchard_outputs` (as identified by accepted
    Asset-Orchard actions), independently authenticated ownership/nullifier
    evidence for every privately spent Asset-Orchard note and every unspent
    Asset-Orchard note (plus verified explicit joins for disclosed spends),
    exact spent-nullifier set equality against the Asset-Orchard spend
    nullifiers from verified history (with zero cross-family nullifier
    collisions), and exact per-asset unspent note sums equal to `live_total[A]`
    across the union of assets.
- **Independence from historical swap price compliance:**
  - An unavailable historical swap pricing record (such as pre-pricing archive
    swaps without `pricing_claim`) leaves Verdict 1 price compliance
    `inconclusive` when no Verdict 1 discrepancy is proven, and does **not**
    block a `solvent` Verdict 2 when a
    complete, independently authenticated note inventory matches every
    Asset-Orchard commitment, spend nullifier, and per-asset `live_total[A]` at
    `(H_audit, state_root)`.
  - Conversely, a proven historical swap price discrepancy establishes a
    **Verdict 1 `discrepancy`**, not insolvency by itself; Verdict 2 reports
    `insolvent / discrepancy` only on a verified accounting, ownership,
    conflicting-opening, commitment/nullifier, anchor-ordering, or unspent-sum
    violation affecting `(H_audit, state_root)`.
- **Outcomes (discrepancy takes precedence over gaps):**
  - **`insolvent / discrepancy`:** Mandatory whenever **any** verified
    accounting, conflicting-opening, ownership, commitment/nullifier,
    anchor-ordering, or per-asset unspent-sum contradiction affects
    `1..=H_audit` or `(H_audit, state_root)`—**even when other blocks or notes
    are missing** (record both every verified discrepancy and every remaining
    coverage gap).
  - **`solvent`:** Only when zero solvency/accounting discrepancies exist,
    missing blocks in `1..=H_audit` = 0, unexplained Asset-Orchard outputs = 0,
    unexplained Asset-Orchard spends = 0, notes lacking required
    ownership/nullifier authentication = 0, and every asset `A` in `Assets`
    balances `sum(unspent_notes[A]) == live_total[A]` at
    `(H_audit, block_tip_hash, state_root)`.
  - **`inconclusive`:** Whenever no solvency discrepancy is proven, yet any
    block in `1..=H_audit`, any on-chain Asset-Orchard output commitment's
    opening, or any required ownership/nullifier evidence for a privately spent
    or unspent Asset-Orchard note is missing. An individual wallet's notes
    establish only that wallet's own coverage unless the combined verified note
    set satisfies the full gate above.

## What public chain data can and cannot establish

### Checkable without wallet notes (from a verified full canonical export)

Complete authenticated history (`genesis.json`, `blocks.json`,
`batch_archive.json`, `receipts.json`, `shielded.json`, and `ledger.json` from
`postfiat-node snapshot-export`, or an equivalent complete `NodeStore` reader)
is enough to verify:

- Every accepted shielded action conserves public pool accounting per asset `A`:
  - `asset_orchard_ingress_v1` (replay-only historical ingress) and
    `asset_orchard_ingress_v2`: `+amount` to `ingress_total[A]` and
    `live_total[A]`; appends 1 unique `output_commitment`.
  - `asset_orchard_egress_v1` (disclosed egress) and
    `asset_orchard_private_egress_v1`: `+amount` to `egress_total[A]` and
    `-amount` from `live_total[A]` (never below zero); records 1 unique
    `nullifier`.
  - `shielded_swap_v1`: zero change to every asset's `ingress_total`,
    `egress_total`, and `live_total`; records 2 unique `nullifiers` and appends
    2 unique `output_commitments`.
  - `asset_orchard_private_primary_issue_v1`: debits `settlement_asset_id` by
    `settlement_value_atoms` (`+settlement_value_atoms` to `egress_total`,
    `-settlement_value_atoms` from `live_total`, never below zero) and credits
    `native_nav_asset_id` by `mint_amount_atoms` (`+mint_amount_atoms` to
    `ingress_total` and `+mint_amount_atoms` to `live_total`); records 1 unique
    `nullifier` and appends 1 unique `output_commitment`.
  - `asset_orchard_private_primary_redeem_v1`: debits `native_nav_asset_id` by
    `mint_amount_atoms` (`+mint_amount_atoms` to `egress_total`,
    `-mint_amount_atoms` from `live_total`, never below zero) and **credits
    `settlement_asset_id` by `settlement_value_atoms`**
    (`+settlement_value_atoms` to `ingress_total` and `+settlement_value_atoms`
    to `live_total`); records 1 unique `nullifier` and appends 1 unique
    `output_commitment`.
- Rejected shielded actions emit zero nullifiers, zero output commitments, and
  zero balance changes.
- Replaying all blocks `1..=H_audit` across both Orchard action families
  (Asset-Orchard actions and any value-only `orchard_action_v1`,
  `orchard_withdraw_v1`, or `orchard_deposit_v1` actions sharing
  `shielded.orchard`) reproduces the exact ordered `output_commitments`, exact
  `nullifiers` set, exact `encrypted_outputs` / `asset_orchard_outputs`
  partition, shared `root_history`, and exact per-asset
  `asset_orchard_balances` in `shielded.json` at `(H_audit, state_root)`.

### Only settleable with verified wallet notes

Public chain data alone cannot settle pre-cutover internal note authenticity or
pool-wide solvency:

1. **Pre-`orchard_ingress_binding_v1` deposits without an opening
   (`asset_orchard_ingress_v2` with `commitment_opening == null`).** Public
   data records the burned `(asset_id, amount)` and an opaque
   `output_commitment`; it does not prove that the note opens to that same
   asset and amount (unless that individual commitment is later spent by an
   accepted disclosed egress `asset_orchard_egress_v1`, which opens only that
   specific note without settling other notes). By contrast, any accepted
   `asset_orchard_ingress_v2` carrying a verified five-field
   `commitment_opening` (whether accepted during the scheduled pre-activation
   window or at/after `orchard_ingress_binding_v1_activation_height`) publicly
   establishes its deposit `(asset_id, amount)` on chain, though it omits
   `nk`, `rivk`, `spend_auth_signing_key`, and `rseed` and still requires Step
   3 ownership/nullifier evidence (or a disclosed egress join) to match a
   private spend or classify the note as unspent.
2. **Pre-`asset_orchard_sound_circuits_v1` proofs (`v4`/`v3` swaps and `v2`/`v1`
   private egress or `v2` private primary actions) and archive-allowlisted
   batches.** Before `v5`/`v3` activation (block 2264 on
   `postfiat-wan-devnet-2`), historical circuit proofs (and on
   `postfiat-wan-devnet-2`, the 31 pre-pricing archive swaps at heights 17–596
   and 28 pre-repin private egresses at heights 82–597 replayed without proof
   verification) do not by themselves establish per-asset conservation or exact
   input/output values.
3. **Full pool solvency.** Without verifying a unique opening and ownership
   check for every on-chain Asset-Orchard output commitment
   (`shielded.orchard.asset_orchard_outputs`) at `H_audit`, an observer cannot
   confirm that unspent Asset-Orchard note values sum to `live_total[A]` for
   every asset. (Value-only Orchard PFT turnstile note-level solvency is outside
   this Asset-Orchard runbook and is governed separately by
   `verify_orchard_turnstile_accounting` and `orchard-scan`.)

> **Key model and confidentiality note:** `postfiat-node orchard-scan
> --view-key-file` applies only to the legacy value-only Orchard pool.
> Asset-Orchard encrypts each `PFAOENC1` output to a per-note incoming viewing
> key derived from that note's seed, and wallets store `AssetOrchardWalletNote`
> JSON files locally. Full pool settlement requires verified coverage of every
> relevant output commitment from the participating holders. Participants do
> **not** need to hand spend-capable secrets to a central auditor: each holder
> can run Step 3 locally against the same verified snapshot and share status
> reports and attested ownership checks only with the intended auditor over a
> confidential channel. Although `AssetOrchardNoteStatusReport` omits signing
> material, it still discloses `asset_id`, `amount`, the commitment-to-nullifier
> link, spent state, and `note_file` (the local file path); treat those reports
> as **confidential audit evidence** and never commit or paste them publicly.

## Prerequisites

- An isolated, single-user offline machine for any step that reads wallet note
  files.
- An immutable copy of a complete, unpruned read-replica or archive data
  directory covering block 1 through at least `H_PRE_CUTOVER` (`2263` on
  `postfiat-wan-devnet-2`) and through `H_audit`, never a live validator's
  directory.
- An **independent trusted reference** for `EXPECTED_CHAIN_ID` and
  `EXPECTED_GENESIS_HASH` (for example, the committed network genesis record,
  release notes, or a verified out-of-band operator anchor)—because
  `snapshot-manifest.json`, `verify-state.json`, and `history-status.json` all
  derive `chain_id` and `genesis_hash` from the supplied store itself.
- A **preselected Verdict 2 audit target** recorded before Step 1: set
  `REQUESTED_H_AUDIT` to the commissioned integer height (`>= H_PRE_CUTOVER`),
  together with `EXPECTED_AUDIT_TIP_HASH` and `EXPECTED_AUDIT_STATE_ROOT`
  whenever independently known (empty string `""` if not independently known in
  advance). Set `REQUESTED_H_AUDIT="ARCHIVE_TIP"` **only** when the audit is
  expressly commissioned at whatever verified tip the supplied archive reaches.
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

Freeze the original evidence first, record baseline hashes, require **fresh
non-existent destinations** for `$AUDIT_WORK_DIR`, `$AUDIT_EXPORT_DIR`, and
`$AUDIT_META_DIR` (on a retry into an existing `$AUDIT_WORK_DIR`, `cp -a
"$AUDIT_ORIG_DIR" "$AUDIT_WORK_DIR"` would nest the original *inside*
`$AUDIT_WORK_DIR`, leaving the previous store at its root, and reusing
`$AUDIT_META_DIR` mixes verification outputs across runs; isolating each attempt
under a fresh `mktemp -d` run directory prevents same-second retry collisions),
fail fast on every copy, verifier, or `jq` gate (`set -euo pipefail`), verify
`chain_id` and `genesis_hash` against your independent trusted source, check
every JSON `verified` field explicitly (the CLI prints JSON and exits 0 even if
a report sets `"verified": false`), and compare the verified archive tip against
your preselected Verdict 2 audit target before declaring coverage complete:

```bash
set -euo pipefail

export AUDIT_ORIG_DIR="/path/to/immutable-evidence-original"
export AUDIT_RUN_DIR
AUDIT_RUN_DIR="$(mktemp -d "/path/to/offline-audit-run-$(date -u +%Y%m%dT%H%M%SZ)-XXXXXX")"
chmod 700 "$AUDIT_RUN_DIR"
export AUDIT_WORK_DIR="$AUDIT_RUN_DIR/work"
export AUDIT_EXPORT_DIR="$AUDIT_RUN_DIR/export"
export AUDIT_META_DIR="$AUDIT_RUN_DIR/reports"

# Network parameters: set from an independent trusted source (not from the store under audit).
# On postfiat-wan-devnet-2, H_PRE_CUTOVER=2263 (blocks 2263/2264 activated #482/#497).
export H_PRE_CUTOVER=2263
export EXPECTED_CHAIN_ID="postfiat-wan-devnet-2"
export EXPECTED_GENESIS_HASH="<trusted-96-hex-genesis-hash-from-external-source>"

# Commissioned Verdict 2 audit target: set BEFORE running Step 1.
# - For an audit requested at a specific height, set REQUESTED_H_AUDIT to that
#   integer height (>= H_PRE_CUTOVER), and set EXPECTED_AUDIT_TIP_HASH and/or
#   EXPECTED_AUDIT_STATE_ROOT if independently known (leave "" if unknown).
# - ONLY when the audit is expressly commissioned at whatever verified tip the
#   supplied archive reaches, set REQUESTED_H_AUDIT="ARCHIVE_TIP".
export REQUESTED_H_AUDIT="<commissioned-height-or-ARCHIVE_TIP>"
export EXPECTED_AUDIT_TIP_HASH=""
export EXPECTED_AUDIT_STATE_ROOT=""

case "$H_PRE_CUTOVER" in
  ''|*[!0-9]*)
    echo "ERROR: H_PRE_CUTOVER must be a non-negative integer" >&2
    exit 1
    ;;
esac
if [ "$REQUESTED_H_AUDIT" != "ARCHIVE_TIP" ]; then
  case "$REQUESTED_H_AUDIT" in
    ''|*[!0-9]*)
      echo "ERROR: REQUESTED_H_AUDIT must be a non-negative integer (>= H_PRE_CUTOVER) or ARCHIVE_TIP" >&2
      exit 1
      ;;
  esac
  if [ "$REQUESTED_H_AUDIT" -lt "$H_PRE_CUTOVER" ]; then
    echo "ERROR: REQUESTED_H_AUDIT ($REQUESTED_H_AUDIT) must be >= H_PRE_CUTOVER ($H_PRE_CUTOVER)" >&2
    exit 1
  fi
fi

if [ -e "$AUDIT_WORK_DIR" ] || [ -e "$AUDIT_EXPORT_DIR" ] || [ -e "$AUDIT_META_DIR" ]; then
  echo "ERROR: AUDIT_WORK_DIR, AUDIT_EXPORT_DIR, and AUDIT_META_DIR must be fresh non-existent paths" >&2
  exit 1
fi
mkdir -p "$AUDIT_META_DIR"

# 1. Freeze the original evidence directory and record baseline SHA-256 hashes.
chmod -R a-w "$AUDIT_ORIG_DIR"
(cd "$AUDIT_ORIG_DIR" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) \
  > "$AUDIT_META_DIR/original-evidence.sha256"

# 2. Copy to a fresh working directory for journal recovery and verification.
cp -a "$AUDIT_ORIG_DIR" "$AUDIT_WORK_DIR"
chmod -R u+w "$AUDIT_WORK_DIR"

# 3. Verify full state, shielded state, and local block range on the working copy.
postfiat-node verify-state --data-dir "$AUDIT_WORK_DIR" \
  > "$AUDIT_META_DIR/verify-state.json"
postfiat-node verify-shielded --data-dir "$AUDIT_WORK_DIR" \
  > "$AUDIT_META_DIR/verify-shielded.json"
postfiat-node history-status --data-dir "$AUDIT_WORK_DIR" \
  > "$AUDIT_META_DIR/history-status.json"

# 4. Require verified == true, trusted chain/genesis identity, and gap-free
#    local block coverage from genesis (0-block genesis or contiguous 1..=tip).
jq -e \
  --arg chain "$EXPECTED_CHAIN_ID" \
  --arg genesis "$EXPECTED_GENESIS_HASH" \
  '.verified == true and .block_log.verified == true and .shielded.verified == true
   and .chain_id == $chain and .genesis_hash == $genesis' \
  "$AUDIT_META_DIR/verify-state.json"
jq -e '.verified == true' "$AUDIT_META_DIR/verify-shielded.json"
jq -e \
  --arg chain "$EXPECTED_CHAIN_ID" \
  --arg genesis "$EXPECTED_GENESIS_HASH" \
  '.block_log_verified == true and .chain_id == $chain and .genesis_hash == $genesis
   and ((.current_height == 0 and .local_block_range.first_height == null and .local_block_range.last_height == null and .local_block_range.count == 0)
        or (.current_height > 0 and .local_block_range.first_height == 1 and .local_block_range.last_height == .current_height and .local_block_range.count == .current_height))' \
  "$AUDIT_META_DIR/history-status.json"

# 5. Export complete canonical JSON (merges any *.jsonl append logs and redb
#    transactional storage into portable JSON files with snapshot_manifest.json).
postfiat-node snapshot-export \
  --data-dir "$AUDIT_WORK_DIR" \
  --snapshot-dir "$AUDIT_EXPORT_DIR" \
  > "$AUDIT_META_DIR/snapshot-manifest.json"
chmod -R a-w "$AUDIT_EXPORT_DIR"

# 6. Confirm manifest identity matches the trusted source, verify-state.json,
#    history-status.json, and the exported snapshot_manifest.json.
jq -e -n \
  --arg chain "$EXPECTED_CHAIN_ID" \
  --arg genesis "$EXPECTED_GENESIS_HASH" \
  --slurpfile m "$AUDIT_META_DIR/snapshot-manifest.json" \
  --slurpfile e "$AUDIT_EXPORT_DIR/snapshot_manifest.json" \
  --slurpfile v "$AUDIT_META_DIR/verify-state.json" \
  --slurpfile h "$AUDIT_META_DIR/history-status.json" \
  '$m[0].chain_id == $chain and $m[0].genesis_hash == $genesis
   and $m[0].block_height == $v[0].block_log.block_count
   and $m[0].block_tip_hash == $v[0].block_log.tip_hash
   and $m[0].state_root == $v[0].block_log.state_root
   and $e[0].chain_id == $chain and $e[0].genesis_hash == $genesis
   and $e[0].block_height == $v[0].block_log.block_count
   and $e[0].block_tip_hash == $v[0].block_log.tip_hash
   and $e[0].state_root == $v[0].block_log.state_root
   and $h[0].current_height == $v[0].block_log.block_count
   and $h[0].block_tip_hash == $v[0].block_log.tip_hash'

# 7. Confirm the frozen original evidence directory is unchanged.
(cd "$AUDIT_ORIG_DIR" && sha256sum -c "$AUDIT_META_DIR/original-evidence.sha256")

# 8. Compare the verified manifest against the preselected Verdict 2 audit target
#    and pre-cutover boundary before declaring Step 1 archive coverage complete.
MANIFEST_HEIGHT="$(jq -r '.block_height' "$AUDIT_META_DIR/snapshot-manifest.json")"
if [ "$REQUESTED_H_AUDIT" = "ARCHIVE_TIP" ]; then
  if ! jq -e \
    --arg tip "${EXPECTED_AUDIT_TIP_HASH:-}" \
    --arg root "${EXPECTED_AUDIT_STATE_ROOT:-}" \
    '($tip == "" or .block_tip_hash == $tip)
     and ($root == "" or .state_root == $root)' \
    "$AUDIT_META_DIR/snapshot-manifest.json" >/dev/null; then
    echo "ERROR: archive tip/state_root disagrees with EXPECTED_AUDIT_TIP_HASH or EXPECTED_AUDIT_STATE_ROOT; reject this archive as a wrong target tip." >&2
    exit 1
  fi
  if [ "$MANIFEST_HEIGHT" -lt "$H_PRE_CUTOVER" ]; then
    echo "ERROR: archive verified only through H_prefix=$MANIFEST_HEIGHT (< H_PRE_CUTOVER=$H_PRE_CUTOVER); blocks $((MANIFEST_HEIGHT + 1))..=$H_PRE_CUTOVER lack coverage for Verdict 1 and heights above $MANIFEST_HEIGHT lack coverage for Verdict 2. Do not declare complete coverage or relabel H_prefix as H_audit; route this verified shorter archive through the Partial block coverage prefix rules below." >&2
    exit 1
  fi
elif [ "$MANIFEST_HEIGHT" -gt "$REQUESTED_H_AUDIT" ]; then
  echo "ERROR: archive height ($MANIFEST_HEIGHT) exceeds REQUESTED_H_AUDIT ($REQUESTED_H_AUDIT); shielded.json reflects height $MANIFEST_HEIGHT rather than $REQUESTED_H_AUDIT. Supply an archive frozen at $REQUESTED_H_AUDIT or explicitly recommission the audit at $MANIFEST_HEIGHT." >&2
  exit 1
elif [ "$MANIFEST_HEIGHT" -lt "$REQUESTED_H_AUDIT" ]; then
  if [ "$MANIFEST_HEIGHT" -lt "$H_PRE_CUTOVER" ]; then
    echo "ERROR: archive verified only through H_prefix=$MANIFEST_HEIGHT (< H_PRE_CUTOVER=$H_PRE_CUTOVER and < REQUESTED_H_AUDIT=$REQUESTED_H_AUDIT); blocks $((MANIFEST_HEIGHT + 1))..=$H_PRE_CUTOVER lack coverage for Verdict 1 and blocks $((MANIFEST_HEIGHT + 1))..=$REQUESTED_H_AUDIT lack coverage for Verdict 2. Do not declare complete coverage or relabel H_prefix as H_audit; route this verified shorter archive through the Partial block coverage prefix rules below." >&2
  else
    echo "ERROR: archive verified only through H_prefix=$MANIFEST_HEIGHT (< REQUESTED_H_AUDIT=$REQUESTED_H_AUDIT); blocks $((MANIFEST_HEIGHT + 1))..=$REQUESTED_H_AUDIT lack coverage for Verdict 2. Do not declare complete coverage or relabel H_prefix as H_audit; route this verified shorter archive through the Partial block coverage prefix rules below." >&2
  fi
  exit 1
else
  if ! jq -e \
    --argjson req_h "$REQUESTED_H_AUDIT" \
    --arg tip "${EXPECTED_AUDIT_TIP_HASH:-}" \
    --arg root "${EXPECTED_AUDIT_STATE_ROOT:-}" \
    '.block_height == $req_h
     and ($tip == "" or .block_tip_hash == $tip)
     and ($root == "" or .state_root == $root)' \
    "$AUDIT_META_DIR/snapshot-manifest.json" >/dev/null; then
    echo "ERROR: archive at height $MANIFEST_HEIGHT disagrees with EXPECTED_AUDIT_TIP_HASH or EXPECTED_AUDIT_STATE_ROOT; reject this archive as a wrong target tip." >&2
    exit 1
  fi
fi
```

Record `chain_id`, `genesis_hash` (together with the independent trusted source
used to verify them), and—**only after Step 1.8 succeeds**—declare archive
coverage complete for `H_audit`, recording `block_height` (`H_audit`),
`block_tip_hash`, and `state_root` from `$AUDIT_META_DIR/snapshot-manifest.json`
(taking the target from the manifest only when `REQUESTED_H_AUDIT="ARCHIVE_TIP"`
was expressly commissioned at the supplied archive's tip). If Step 1.8 fails
because the verified archive ends before a preselected `REQUESTED_H_AUDIT` or
`H_PRE_CUTOVER` (`H_prefix < REQUESTED_H_AUDIT` or `H_prefix < H_PRE_CUTOVER`),
or if you recover via a separately authenticated prefix below, keep the
originally requested audit tip (`H_audit`, and its requested tip hash and state
root if known) in separate fields from the verified prefix's `block_height`
(`H_prefix`), `prefix_block_tip_hash`, and `prefix_state_root` rather than
relabeling the prefix manifest's height as `H_audit`. If Step 1.8 fails because
a known `EXPECTED_AUDIT_TIP_HASH` or `EXPECTED_AUDIT_STATE_ROOT` disagrees with
the manifest (whether `REQUESTED_H_AUDIT` is numeric or `"ARCHIVE_TIP"`), or
because `block_height > REQUESTED_H_AUDIT`, reject that archive as a wrong
target tip rather than treating it as a valid prefix.

### Partial block coverage (verified shorter archive or separately authenticated prefix vs. failed store)

Keep the fail-fast verification gate above: if the candidate store fails
`verify-state`, `verify-shielded`, `history-status`, or `snapshot-export` (for
example, a missing interior block fails `verify_blocks` inside both
`verify-state` and `snapshot-export`), **never read or promote surviving files
from that failed store to verified evidence**:

- **If an ordinary Step 1 archive passed Steps 1.1–1.7 (verified contiguous
  history from genesis through `H_prefix` with `original-evidence.sha256`
  intact) and stopped only at Step 1.8 because `H_prefix < REQUESTED_H_AUDIT`
  or `H_prefix < H_PRE_CUTOVER`:** the working copy `$AUDIT_WORK_DIR`, frozen
  canonical export `$AUDIT_EXPORT_DIR`, and reports in `$AUDIT_META_DIR` are
  already authenticated for `1..=H_prefix` (or `0` blocks when `H_prefix == 0`,
  so `H_covered = H_prefix`). Do **not** declare complete coverage or relabel
  `H_prefix` as `H_audit`; route this verified shorter archive directly through
  the prefix rules below (recording `(H_prefix + 1)..=H_PRE_CUTOVER` as an
  uncovered Verdict 1 gap if `H_prefix < H_PRE_CUTOVER`, and
  `(H_prefix + 1)..=H_audit`—or heights above `H_prefix` under
  `ARCHIVE_TIP`—as an uncovered Verdict 2 tail gap).
- **If a separately authenticated native prefix or replacement store
  (`$PREFIX_ORIG_DIR`, containing keyed state files and `.integrity.key`, for
  example when the primary store failed Steps 1.1–1.7 or was rejected at Step
  1.8 for a wrong target tip) is available:** run Step 1's Steps 1.1–1.7
  (freeze, SHA-256 baseline, copy to a fresh `$AUDIT_WORK_DIR`, `verify-state`,
  `verify-shielded`, trusted `chain_id`/`genesis_hash` check, gap-free
  `history-status` from genesis, `snapshot-export` to a fresh
  `$AUDIT_EXPORT_DIR`, Step 1.6 cross-check, and `sha256sum -c`) into a fresh
  `$AUDIT_META_DIR`, and enforce the same target-tip bounds and known target
  pins as Step 4 of the portable recovery block below: reject taller archives
  (`block_height > REQUESTED_H_AUDIT`), reject any archive whose manifest
  disagrees with a non-empty `EXPECTED_AUDIT_TIP_HASH` or
  `EXPECTED_AUDIT_STATE_ROOT` when `REQUESTED_H_AUDIT="ARCHIVE_TIP"` or
  `block_height == REQUESTED_H_AUDIT`, and treat `block_height <
  REQUESTED_H_AUDIT` (or `< H_PRE_CUTOVER`) only as a verified earlier prefix.
- **If a separately authenticated portable canonical prefix or replacement
  export (`$PREFIX_EXPORT`, written by `snapshot-export` with
  `snapshot_manifest.json` and portable untagged JSON) is available:** do
  **not** copy portable JSON files directly into a working `--data-dir` for
  `verify-state` (normal `NodeStore` opening in `verify-state` / `read_genesis`
  requires keyed `pftmac1:` integrity trailers and refuses untagged JSON).
  Instead, freeze and hash `$PREFIX_EXPORT`, import it into a fresh non-existent
  store with full-history `postfiat-node snapshot-import`, and apply Step 1's
  verification, identity, and target-tip gates to the imported store and frozen
  export:

    ```bash
    set -euo pipefail

    # Requires EXPECTED_CHAIN_ID, EXPECTED_GENESIS_HASH, H_PRE_CUTOVER,
    # REQUESTED_H_AUDIT (commissioned integer >= H_PRE_CUTOVER, or "ARCHIVE_TIP"
    # only if no fixed target height was commissioned before primary Step 1 failed),
    # and optional EXPECTED_AUDIT_TIP_HASH / EXPECTED_AUDIT_STATE_ROOT ("" if unknown).
    export PREFIX_EXPORT="/path/to/immutable-prefix-export"
    export PREFIX_RUN_DIR
    PREFIX_RUN_DIR="$(mktemp -d "/path/to/offline-prefix-run-$(date -u +%Y%m%dT%H%M%SZ)-XXXXXX")"
    chmod 700 "$PREFIX_RUN_DIR"
    export FRESH_PREFIX_STORE="$PREFIX_RUN_DIR/store"
    export AUDIT_WORK_DIR="$FRESH_PREFIX_STORE"
    export AUDIT_EXPORT_DIR="$PREFIX_EXPORT"
    export AUDIT_META_DIR="$PREFIX_RUN_DIR/reports"

    case "$H_PRE_CUTOVER" in
      ''|*[!0-9]*)
        echo "ERROR: H_PRE_CUTOVER must be a non-negative integer" >&2
        exit 1
        ;;
    esac
    if [ "$REQUESTED_H_AUDIT" != "ARCHIVE_TIP" ]; then
      case "$REQUESTED_H_AUDIT" in
        ''|*[!0-9]*)
          echo "ERROR: REQUESTED_H_AUDIT must be a non-negative integer (>= H_PRE_CUTOVER) or ARCHIVE_TIP" >&2
          exit 1
          ;;
      esac
      if [ "$REQUESTED_H_AUDIT" -lt "$H_PRE_CUTOVER" ]; then
        echo "ERROR: REQUESTED_H_AUDIT ($REQUESTED_H_AUDIT) must be >= H_PRE_CUTOVER ($H_PRE_CUTOVER)" >&2
        exit 1
      fi
    fi

    if [ -e "$FRESH_PREFIX_STORE" ] || [ -e "$AUDIT_META_DIR" ]; then
      echo "ERROR: FRESH_PREFIX_STORE and AUDIT_META_DIR must be fresh non-existent paths" >&2
      exit 1
    fi
    mkdir -p "$AUDIT_META_DIR"

    # 1. Freeze the portable prefix export and record baseline SHA-256 hashes.
    chmod -R a-w "$PREFIX_EXPORT"
    (cd "$PREFIX_EXPORT" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) \
      > "$AUDIT_META_DIR/prefix-export.sha256"

    # 2. Import the portable prefix into a fresh keyed store (validates manifest
    #    file hashes/lengths, keys state, and runs full-history verification).
    postfiat-node snapshot-import \
      --snapshot-dir "$PREFIX_EXPORT" \
      --data-dir "$FRESH_PREFIX_STORE" \
      > "$AUDIT_META_DIR/snapshot-import-status.json"

    # 3. Apply Step 1's verification and identity gates to the imported store.
    postfiat-node verify-state --data-dir "$AUDIT_WORK_DIR" \
      > "$AUDIT_META_DIR/verify-state.json"
    postfiat-node verify-shielded --data-dir "$AUDIT_WORK_DIR" \
      > "$AUDIT_META_DIR/verify-shielded.json"
    postfiat-node history-status --data-dir "$AUDIT_WORK_DIR" \
      > "$AUDIT_META_DIR/history-status.json"

    jq -e \
      --arg chain "$EXPECTED_CHAIN_ID" \
      --arg genesis "$EXPECTED_GENESIS_HASH" \
      '.verified == true and .block_log.verified == true and .shielded.verified == true
       and .chain_id == $chain and .genesis_hash == $genesis' \
      "$AUDIT_META_DIR/verify-state.json"
    jq -e '.verified == true' "$AUDIT_META_DIR/verify-shielded.json"
    jq -e \
      --arg chain "$EXPECTED_CHAIN_ID" \
      --arg genesis "$EXPECTED_GENESIS_HASH" \
      '.block_log_verified == true and .chain_id == $chain and .genesis_hash == $genesis
       and ((.current_height == 0 and .local_block_range.first_height == null and .local_block_range.last_height == null and .local_block_range.count == 0)
            or (.current_height > 0 and .local_block_range.first_height == 1 and .local_block_range.last_height == .current_height and .local_block_range.count == .current_height))' \
      "$AUDIT_META_DIR/history-status.json"
    jq -e -n \
      --arg chain "$EXPECTED_CHAIN_ID" \
      --arg genesis "$EXPECTED_GENESIS_HASH" \
      --slurpfile m "$PREFIX_EXPORT/snapshot_manifest.json" \
      --slurpfile v "$AUDIT_META_DIR/verify-state.json" \
      --slurpfile h "$AUDIT_META_DIR/history-status.json" \
      '$m[0].chain_id == $chain and $m[0].genesis_hash == $genesis
       and $m[0].block_height == $v[0].block_log.block_count
       and $m[0].block_tip_hash == $v[0].block_log.tip_hash
       and $m[0].state_root == $v[0].block_log.state_root
       and $h[0].current_height == $v[0].block_log.block_count
       and $h[0].block_tip_hash == $v[0].block_log.tip_hash'

    # 4. Enforce target-tip bounds and known target pins (including in ARCHIVE_TIP mode).
    PREFIX_HEIGHT="$(jq -r '.block_height' "$PREFIX_EXPORT/snapshot_manifest.json")"
    if [ "$REQUESTED_H_AUDIT" = "ARCHIVE_TIP" ]; then
      if ! jq -e \
        --arg tip "${EXPECTED_AUDIT_TIP_HASH:-}" \
        --arg root "${EXPECTED_AUDIT_STATE_ROOT:-}" \
        '($tip == "" or .block_tip_hash == $tip)
         and ($root == "" or .state_root == $root)' \
        "$PREFIX_EXPORT/snapshot_manifest.json" >/dev/null; then
        echo "ERROR: recovery archive tip/state_root disagrees with EXPECTED_AUDIT_TIP_HASH or EXPECTED_AUDIT_STATE_ROOT under REQUESTED_H_AUDIT=ARCHIVE_TIP; reject as a wrong target tip (if auditing an authenticated earlier prefix, set numeric REQUESTED_H_AUDIT whenever the target height is known)." >&2
        exit 1
      fi
    elif [ "$PREFIX_HEIGHT" -gt "$REQUESTED_H_AUDIT" ]; then
      echo "ERROR: prefix height ($PREFIX_HEIGHT) exceeds REQUESTED_H_AUDIT ($REQUESTED_H_AUDIT); shielded.json reflects height $PREFIX_HEIGHT rather than $REQUESTED_H_AUDIT" >&2
      exit 1
    elif [ "$PREFIX_HEIGHT" -eq "$REQUESTED_H_AUDIT" ]; then
      if ! jq -e \
        --argjson req_h "$REQUESTED_H_AUDIT" \
        --arg tip "${EXPECTED_AUDIT_TIP_HASH:-}" \
        --arg root "${EXPECTED_AUDIT_STATE_ROOT:-}" \
        '.block_height == $req_h
         and ($tip == "" or .block_tip_hash == $tip)
         and ($root == "" or .state_root == $root)' \
        "$PREFIX_EXPORT/snapshot_manifest.json" >/dev/null; then
        echo "ERROR: recovery archive at height $PREFIX_HEIGHT disagrees with EXPECTED_AUDIT_TIP_HASH or EXPECTED_AUDIT_STATE_ROOT; reject as a wrong target tip." >&2
        exit 1
      fi
    fi

    # 5. Confirm the frozen portable prefix export is unchanged.
    (cd "$PREFIX_EXPORT" && sha256sum -c "$AUDIT_META_DIR/prefix-export.sha256")
    ```

- **Require a matching known identity before a replacement establishes full
  coverage, and keep any verified prefix (`1..=H_prefix`, or `0` blocks when
  `H_prefix == 0`) separate from `H_audit`:**
  - A recovered native or portable replacement establishes **full coverage** of
    the commissioned target **only** when it passes all verification gates,
    reaches `block_height >= H_PRE_CUTOVER`, and matches the commissioned target
    identity (`block_height == REQUESTED_H_AUDIT` with all known pins matching,
    or `REQUESTED_H_AUDIT="ARCHIVE_TIP"` with all known target pins matching and
    confirmed to be the commissioned target rather than an earlier fallback).
    Any replacement whose tip hash or state root disagrees with a known
    `EXPECTED_AUDIT_TIP_HASH` or `EXPECTED_AUDIT_STATE_ROOT` (including a
    same-height replacement under `ARCHIVE_TIP`) fails the gate and **must not**
    be admitted as full coverage or as a valid replacement.
  - Whenever the commissioned target height is known, set numeric
    `REQUESTED_H_AUDIT` rather than `"ARCHIVE_TIP"` so the gate automatically
    distinguishes an authenticated earlier prefix (`H_prefix <
    REQUESTED_H_AUDIT`) from a same-height or taller mismatch. For any verified
    shorter archive or authenticated earlier prefix—including a fallback from a
    failed primary archive under `REQUESTED_H_AUDIT="ARCHIVE_TIP"` without
    matching target pins, or an independently confirmed earlier prefix whose
    commissioned target height is unknown (where the commissioned target pins
    are preserved separately as unreached while auditing `1..=H_prefix` against
    the prefix's own identity)—record `H_prefix`, `prefix_block_tip_hash`, and
    `prefix_state_root` in separate fields from the originally requested audit
    tip (`H_audit` and any known target pins), never relabel `H_prefix` as
    `H_audit`, record every uncovered tail range as a block-coverage gap
    (`(H_prefix + 1)..=H_PRE_CUTOVER` for Verdict 1 if
    `H_prefix < H_PRE_CUTOVER`; `(H_prefix + 1)..=H_audit`, or target tail above
    `H_prefix` marked unknown, for Verdict 2), continue Steps 2–4 against
    `1..=H_prefix` (`H_covered = H_prefix`), and apply each verdict's single
    precedence rule once (a verified discrepancy inside the authenticated prefix
    still takes precedence over the uncovered tail; without a discrepancy,
    uncovered or unknown heights inside a verdict's window leave that verdict
    `inconclusive`).
- **If neither a verified ordinary shorter archive (passing Steps 1.1–1.7 and
  stopping only at Step 1.8 with `H_prefix < REQUESTED_H_AUDIT` or
  `H_prefix < H_PRE_CUTOVER`) nor a separately authenticated prefix or
  replacement archive is available:** stop archive extraction at the Step 1
  failure, record the verification or target-mismatch failure and unavailable
  block range as an archive-coverage gap, do not run Step 2 or Step 3 against
  the failed or rejected store, and record any verdict whose window lacks
  independently verified block coverage as `inconclusive`.

> **Why canonical export is required:** Reading raw `blocks.json`,
> `batch_archive.json`, `receipts.json`, or `shielded.json` directly from a
> synced store can miss data stored in `*.jsonl` append logs or the
> transactional `redb` backend. Always read from the verified
> `snapshot-export` directory (`$AUDIT_EXPORT_DIR`) or an equivalent `NodeStore`
> reader that merges append logs and transactional storage.

## Step 2: Run the public conservation and history-binding check (no keys)

Read `$AUDIT_EXPORT_DIR/genesis.json`, `$AUDIT_EXPORT_DIR/blocks.json`,
`$AUDIT_EXPORT_DIR/batch_archive.json`, `$AUDIT_EXPORT_DIR/receipts.json`,
`$AUDIT_EXPORT_DIR/shielded.json`, and `$AUDIT_EXPORT_DIR/ledger.json`
(canonical snapshot JSON has no `pftmac1:` integrity trailer):

1. **Authenticate block continuity from genesis through the verified tip (`H_audit`, or `H_prefix` for a verified shorter archive or separately authenticated prefix from Step 1).**
   - Read the zero-based `blocks` array from `blocks.json` (`BlockLog`). If
     `H_covered == 0` (valid for a genesis-only chain when `H_PRE_CUTOVER == 0`
     or for a 0-block prefix), verify `len(blocks) == 0` and manifest
     `block_tip_hash == "genesis"`. Otherwise (`H_covered >= 1`), verify
     `len(blocks) == H_covered` and that blocks cover every integer height
     `1..=H_covered` with no interior gaps and exact parent-hash linkage:
     `blocks[0]` is height 1 (`blocks[0].header.height == 1` and
     `blocks[0].header.parent_hash == "genesis"`), for every
     `1 <= i < len(blocks)`, `blocks[i].header.height == i + 1` and
     `blocks[i].header.parent_hash == blocks[i-1].header.block_hash` (both
     `parent_hash` and `block_hash` are fields under `header`), and
     `blocks[H_covered - 1].header.block_hash` and `header.state_root` match
     the verified manifest's `block_tip_hash` and `state_root`. If any interior
     block is missing or any parent-hash link fails, reject that export as
     unverified and stop—never promote surviving files from a failed store to
     verified evidence (fall back to a separately authenticated prefix if
     available, or record unavailable coverage per Step 1). When auditing a
     verified shorter archive or separately authenticated prefix
     `1..=H_prefix`, record the uncovered tail heights as a coverage gap for
     each verdict whose window includes them
     (`(H_prefix + 1)..=H_PRE_CUTOVER` for Verdict 1 if
     `H_prefix < H_PRE_CUTOVER`; `(H_prefix + 1)..=H_audit` for Verdict 2 if
     `H_prefix < H_audit`), continue auditing `1..=H_prefix` against that prefix
     export's `shielded.json`, and apply each verdict's single precedence rule
     once (a verified discrepancy in the authenticated prefix still takes
     precedence over the uncovered tail; without a discrepancy, any gap in a
     verdict's window leaves that verdict `inconclusive`).
   - Record explicitly whether any shielded block exists in any audited empty
     sub-range (for example, `2260..=2263` on `postfiat-wan-devnet-2`) and in
     `(H_PRE_CUTOVER + 1)..=H_covered` if `H_covered > H_PRE_CUTOVER` (while
     recording `(H_prefix + 1)..=H_audit` as an uncovered tail whenever auditing
     a verified shorter archive or separately authenticated prefix with
     `H_prefix < H_audit`).
2. **Bind every shielded block to its exact archived batch (both canonical
   formats) and ordered receipts.**
   - `batch_archive.json` (`SnapshotBatchArchive`, written via
     `SnapshotBatchArchive::from_archive`) stores `batches` (each entry is
     `{ batch_kind, batch_id, payload_hash, payload_json }`, with no direct
     `actions` member) plus an optional `pq_bodies_v1` map (omitted when empty).
   - Valid `batch_kind == "shielded"` entries in a canonical export use **two
     formats**:
     - **Plain JSON:** shielded batches with no `pq_payment_v1` action store a
       serialized `ShieldedActionBatch` JSON string directly in `payload_json`.
     - **Compacted PQ-reference format (`pf-pq-refs-v1\n`):** any shielded
       batch containing one or more `pq_payment_v1` actions (whether PQ-only or
       mixed with Orchard actions) starts `payload_json` with the literal prefix
       `pf-pq-refs-v1\n` followed by a JSON 2-element array `[atomic, refs]`,
       where each `pq_payment_v1` action is replaced by
       `{"pq_body_v1": "<96-hex-digest>"}` pointing into `pq_bodies_v1` while
       non-PQ actions remain inline. Do **not** parse every shielded entry's
       `payload_json` directly as `ShieldedActionBatch`—a valid post-cutover PQ
       block will fail JSON parsing and stop the audit.
   - Obtain each shielded block's hydrated `ShieldedActionBatch` using either:
     - The hydrated archive reader (`NodeStore::read_batch_archive()` on the
       verified `$AUDIT_WORK_DIR`, which expands every `pf-pq-refs-v1\n` entry
       back into canonical `ShieldedActionBatch` JSON), **or**
     - Direct decoding of `$AUDIT_EXPORT_DIR/batch_archive.json`: locate the
       exact entry matching `entry.batch_kind == "shielded"` and
       `entry.batch_id == block.header.batch_id`. If `entry.payload_json` does
       not start with `pf-pq-refs-v1\n`, let `expanded_payload_json =
       entry.payload_json` and JSON-parse it as `ShieldedActionBatch`. If it
       starts with `pf-pq-refs-v1\n`, expand it against `pq_bodies_v1`
       following `BatchArchiveEntry::expand_pq` and
       `SnapshotBatchArchive::stage`: strip the prefix, decode `[atomic, refs]`,
       verify each `{"pq_body_v1": id}` reference is 96 lowercase hex, look up
       `body = pq_bodies_v1[id]`, check `body.digest() == id`, decode non-PQ
       items as non-`pq_payment_v1` `ShieldedAction`s (rejecting inline PQ
       bodies), verify canonical round-trip compaction and that every
       `pq_bodies_v1` entry is referenced across the archive, and reconstruct
       `batch = ShieldedActionBatch { batch_id: entry.batch_id, atomic,
       actions }` with compact canonical JSON string `expanded_payload_json =
       serde_json::to_string(&batch)`. For either representation, verify
       `entry.payload_hash` using the chain-bound
       `batch_archive_payload_hash(genesis, entry.batch_kind, entry.batch_id,
       expanded_payload_json)` construction (hashing `expanded_payload_json`
       alone produces the wrong digest): compact-JSON-serialize the six-element
       tuple `[genesis.chain_id, genesis_hash, genesis.protocol_version,
       entry.batch_kind, entry.batch_id, expanded_payload_json]` with
       `expanded_payload_json` encoded **as a JSON string**, compute lowercase
       hex `SHA3-384("postfiat.batch_archive_payload.v1" || 0x00 || encoded)`,
       and confirm equality with `entry.payload_hash` (Step 1's `verify-state`
       / `verify-blocks` already checks this on the hydrated store).
   - In both cases, confirm `batch.batch_id == block.header.batch_id`, keep
     original action positions `i` across all actions in `batch.actions` (both
     PQ and Orchard), join each `batch.actions[i]` with `block.receipt_ids[i]`
     against `receipts.json` (a JSON array `Vec<Receipt>`, consuming matching
     `receipt.tx_id == block.receipt_ids[i]` records in persisted order; note
     that `verify-blocks` already checks exact receipt-ID sequence and any
     consensus-allowlisted legacy receipt-ID drift), and retain every accepted
     Orchard-family action classified by **accepted action family** (do **not**
     infer Asset-Orchard vs. value-only activity from `pool_id` alone):
     - **Asset-Orchard family** (all require `pool_id == "asset-orchard-v1"`):
       `asset_orchard_ingress_v1`, `asset_orchard_ingress_v2`,
       `asset_orchard_egress_v1`, `asset_orchard_private_egress_v1`,
       `shielded_swap_v1` (where `payload.swap_json` parses as
       `AssetOrchardSwapAction` or an allowlisted
       `ArchivedAssetOrchardSwapReplayAction`),
       `asset_orchard_private_primary_issue_v1`, and
       `asset_orchard_private_primary_redeem_v1`.
     - **Value-only Orchard family** (`orchard_action_v1`,
       `orchard_withdraw_v1`, `orchard_deposit_v1`): each parses
       `OrchardShieldedAction` from `payload.action_json` and carries its own
       `action.pool_id` (any valid identifier except `"pq-payment-v1"`, so a
       valid value-only action may use `"orchard-v1"`, another identifier, or
       `"asset-orchard-v1"`). Note that legacy `ShieldedSwapAction` under
       `shielded_swap_v1` is unconditionally rejected on `d5aaa8317`
       (`verify_serialized_shielded_swap_action`) and cannot produce accepted
       actions.
3. **Replay every accepted Orchard-family action (both value-only Orchard and
   Asset-Orchard) from genesis (`0` balances) through `H_covered` (`H_audit`, or
   `H_prefix` on a verified shorter archive or separately authenticated prefix)
   in block/batch/action order:**
   - Maintain **shared pool state** across both families: `pool_id` (initialized
     by the first accepted Orchard-family action and required to match every
     subsequent accepted Orchard-family action), ordered
     `all_output_commitments` (all unique), unique `all_nullifiers`, and the
     shared Merkle tree `root_history` over `all_output_commitments`. In
     parallel, maintain **family-partitioned** lists:
     `value_only_output_commitments` / `value_only_nullifiers` (from accepted
     value-only Orchard actions) and `asset_orchard_output_commitments` /
     `asset_orchard_nullifiers` / `asset_orchard_balances` (from accepted
     Asset-Orchard actions).
   - **Rejected actions (`receipt.accepted == false`):** zero nullifiers, zero
     commitments, zero balance changes.
   - **Value-only Orchard actions (`orchard_action_v1`, `orchard_withdraw_v1`,
     `orchard_deposit_v1`):** parse `OrchardShieldedAction` from
     `payload.action_json`, confirm `action.pool_id` matches the shared
     `pool_id` (or initializes it if first), append `action.output_commitments`
     (which match `action.encrypted_outputs[k].cmx` in order) to both
     `all_output_commitments` and `value_only_output_commitments` (each must be
     unique), record `action.nullifiers` in both `all_nullifiers` and
     `value_only_nullifiers` (each must be unique), advance the shared
     `root_history`, and make **zero** change to
     `asset_orchard_output_commitments` or `asset_orchard_balances`. (Value-only
     PFT turnstile totals are checked by `verify-shielded` via
     `verify_orchard_turnstile_accounting`.)
   - **`asset_orchard_ingress_v1` (replay-only historical ingress) and
     `asset_orchard_ingress_v2`:** `+amount` to `ingress_total[asset_id]` and
     `live_total[asset_id]`; append `output_commitment` (must be unique) to both
     `all_output_commitments` and `asset_orchard_output_commitments` and advance
     the shared `root_history`. For
     `asset_orchard_ingress_v1`, also check that its embedded `note`
     (`AssetOrchardIngressNote`) recomputes `output_commitment` under
     `pool_domain` and matches `(asset_id, amount)`. For
     `asset_orchard_ingress_v2` whenever `commitment_opening` is present (in
     the scheduled pre-activation window or at/after
     `orchard_ingress_binding_v1_activation_height`), check canonical opening
     fields (`g_d`, `pk_d`, `rho`, `psi`, `rcm`) and confirm that recomputing
     the Sinsemilla note commitment under `pool_domain`, `AssetTag(asset_id)`,
     and `amount` matches `output_commitment`.
   - **`asset_orchard_egress_v1` (disclosed egress) and
     `asset_orchard_private_egress_v1`:** `+amount` to `egress_total[asset_id]`
     and `-amount` from `live_total[asset_id]` (must not underflow below 0);
     record `nullifier` (must be unique) in both `all_nullifiers` and
     `asset_orchard_nullifiers`.
   - **`shielded_swap_v1` (Asset-Orchard):** parse `payload.swap_json` (note
     that on `postfiat-wan-devnet-2`, the 31 allowlisted pre-pricing archive
     swaps at heights 17–596 use `ArchivedAssetOrchardSwapReplayAction` without
     `pricing_claim`). Zero change to every asset's `ingress_total`,
     `egress_total`, and `live_total`; record both `nullifiers` (must be unique)
     in both `all_nullifiers` and `asset_orchard_nullifiers`, append both
     `output_commitments` (must be unique) to both `all_output_commitments` and
     `asset_orchard_output_commitments`, and advance the shared `root_history`.
   - **`asset_orchard_private_primary_issue_v1`:** resolve `settlement_asset_id`
     and `native_nav_asset_id` for `route_id`; debit `settlement_asset_id` by
     `settlement_value_atoms` (**`+settlement_value_atoms` to
     `egress_total[settlement_asset_id]`**, **`-settlement_value_atoms` from
     `live_total[settlement_asset_id]`**, must not underflow) and credit
     `native_nav_asset_id` by `mint_amount_atoms` (**`+mint_amount_atoms` to
     `ingress_total[native_nav_asset_id]`** and **`+mint_amount_atoms` to
     `live_total[native_nav_asset_id]`**); record the outer `nullifier` (must
     be unique) in both `all_nullifiers` and `asset_orchard_nullifiers`, append
     `output_commitment` (must be unique) to both `all_output_commitments` and
     `asset_orchard_output_commitments`, and advance the shared `root_history`.
     Do **not** add the inner `output_validity_action.nullifier` to the spent
     nullifier set at creation.
   - **`asset_orchard_private_primary_redeem_v1`:** resolve
     `settlement_asset_id` and `native_nav_asset_id` for `route_id`; debit
     `native_nav_asset_id` by `mint_amount_atoms` (**`+mint_amount_atoms` to
     `egress_total[native_nav_asset_id]`**, **`-mint_amount_atoms` from
     `live_total[native_nav_asset_id]`**, must not underflow) and credit
     `settlement_asset_id` by `settlement_value_atoms`
     (**`+settlement_value_atoms` to `ingress_total[settlement_asset_id]`** and
     **`+settlement_value_atoms` to `live_total[settlement_asset_id]`**);
     record the outer `nullifier` (must be unique) in both `all_nullifiers` and
     `asset_orchard_nullifiers`, append `output_commitment` (must be unique) to
     both `all_output_commitments` and `asset_orchard_output_commitments`, and
     advance the shared `root_history`. Again, do **not** add the inner
     `output_validity_action.nullifier` to the spent nullifier set at creation.
4. **Compare exact ordered outputs, exact sets, exact family partitions, and
   exact balance maps against `$AUDIT_EXPORT_DIR/shielded.json` at `H_covered`
   (`H_audit`, or `H_prefix` on a verified shorter archive or separately
   authenticated prefix)—not merely counts:**
   - **If zero accepted actions occurred across BOTH Orchard families in
     `1..=H_covered`:** `shielded.orchard` must be omitted/`null` (with
     `verify-shielded.json` reporting `verified == true`,
     `orchard_pool_id == ""`, `orchard_output_count == 0`, and
     `orchard_nullifier_count == 0`). Record explicitly that no Orchard pool or
     Asset-Orchard outputs exist at `H_covered`. Conversely, a present
     `shielded.orchard` despite zero accepted Orchard-family actions contradicts
     verified history and requires investigation.
   - **If one or more accepted actions occurred in EITHER Orchard family in
     `1..=H_covered`:** `shielded.orchard` must be present with
     `shielded.orchard.pool_id` equal to the accepted actions' `pool_id` (and
     must equal `"asset-orchard-v1"` if one or more accepted Asset-Orchard
     actions occurred). Because `OrchardPoolState` serializes
     `asset_orchard_outputs` and `asset_orchard_balances` with
     `skip_serializing_if = "Vec::is_empty"`, canonical `shielded.json` **omits**
     either field when empty; treat an absent `asset_orchard_outputs` or
     `asset_orchard_balances` field as `[]` throughout all manual checks
     (matching Step 3a's `// []` handling: let
     `ao_outputs = shielded.orchard.asset_orchard_outputs // []` and
     `ao_balances = shielded.orchard.asset_orchard_balances // []`). Confirm all
     common and family-partition checks:
     - **Shared common lists (both families combined):** exact ordered list
       equality `all_output_commitments == shielded.orchard.output_commitments`
       and exact set equality `all_nullifiers == set(shielded.orchard.nullifiers)`.
     - **Exact output-record partition:**
       `len(shielded.orchard.encrypted_outputs) + len(ao_outputs) ==
       len(shielded.orchard.output_commitments)`, exact ordered list equality
       `[o.cmx for o in shielded.orchard.encrypted_outputs] ==
       value_only_output_commitments`, and exact ordered list equality
       `[r.output_commitment for r in ao_outputs] ==
       asset_orchard_output_commitments`.
     - **If zero accepted Asset-Orchard actions occurred in `1..=H_covered`**
       (whether `shielded.orchard.pool_id` is `"orchard-v1"`, another
       identifier, or `"asset-orchard-v1"` populated solely by value-only
       Orchard actions): `shielded.orchard.asset_orchard_outputs` and
       `shielded.orchard.asset_orchard_balances` must each be **omitted or
       empty** (`ao_outputs == []` and `ao_balances == []`, treating absent
       fields as `[]`), and `asset_orchard_output_commitments` and
       `asset_orchard_nullifiers` are empty. Do **not** classify value-only
       commitments or nullifiers under `"asset-orchard-v1"` as an Asset-Orchard
       discrepancy; record explicitly that Asset-Orchard has zero outputs,
       spends, and balances at `H_covered`, and record the value-only Orchard
       activity (`pool_id`, output count, nullifier count). Conversely, any
       non-empty `asset_orchard_outputs` or `asset_orchard_balances` when zero
       accepted Asset-Orchard actions occurred contradicts verified history and
       requires investigation.
     - **If one or more accepted Asset-Orchard actions occurred in
       `1..=H_covered`:** `shielded.orchard.pool_id` must be
       `"asset-orchard-v1"`, `[r.output_commitment for r in ao_outputs]` must
       equal `asset_orchard_output_commitments` in exact order, and
       `ao_balances` must match the replayed per-asset
       `(asset_id, ingress_total, egress_total, live_total)` map exactly.

Save the complete ordered list of accepted Orchard-family actions (both
value-only and Asset-Orchard), their heights, batch IDs, anchors, common and
family-partitioned output commitments (`asset_orchard_output_commitments`,
`value_only_output_commitments`), and family-partitioned nullifiers
(`asset_orchard_nullifiers`, `value_only_nullifiers`) for Step 4.

## Step 3: Verify saved wallet notes offline (no seeds on command arguments)

Create a private workspace with strict permissions:

```bash
export NOTES_DIR="/path/to/private-audit-notes"
mkdir -p "$NOTES_DIR"
chmod 700 "$NOTES_DIR"
```

Place copies of the participating wallets' saved `AssetOrchardWalletNote` JSON
files directly in `$NOTES_DIR` (mode `0600`) with unique `*.json` filenames
(for example, `<holder>-<index>.json`; subdirectories are not scanned and
duplicate filenames would overwrite one another). Never paste keys or seeds into
a terminal, never print them to stdout or logs, and never pass a seed on a
command line.

> **CLI seed limitation (no argv secrets):** On `public/main` (`d5aaa8317`),
> `postfiat-node asset-orchard-scan` only accepts `--note-seed-hex HEX` as a
> command-line argument, which exposes the seed via process inspection (`ps`,
> `/proc/<pid>/cmdline`, or audit tracing). Do **not** run `asset-orchard-scan`
> with an expanded seed on argv. Use saved `AssetOrchardWalletNote` files
> exclusively. If a participant holds only a raw seed without a saved note file
> and cannot recover it via an offline library/stdin helper that reads the seed
> from a `0600` file, record that note as an **unrecovered-note evidence gap**
> for each verdict whose window depends on it, and apply that verdict's single
> precedence rule once (a verified discrepancy still resolves to `discrepancy`
> / `insolvent / discrepancy`; otherwise an affected verdict resolves to
> `inconclusive`).

### 3a. Run `asset-orchard-note-status` on every saved wallet note file

```bash
set -euo pipefail
umask 077

# Requires EXPECTED_CHAIN_ID, EXPECTED_GENESIS_HASH, REQUESTED_H_AUDIT,
# AUDIT_WORK_DIR, AUDIT_EXPORT_DIR, AUDIT_META_DIR, optional
# EXPECTED_AUDIT_TIP_HASH / EXPECTED_AUDIT_STATE_ROOT ("" if unknown), and
# NOTES_DIR (when Asset-Orchard typed outputs exist).
# Keep archive verification failures separate from individual note failures:
# run Step 3a only against a store (or verified shorter archive / prefix) that
# passed Step 1 verification, and confirm AUDIT_WORK_DIR, AUDIT_EXPORT_DIR,
# and AUDIT_META_DIR agree on the same verified snapshot, trusted chain/genesis
# identity, and commissioned target bounds/pins. Pipe status over stdin (never
# via --argjson) so large active_nav_profiles payloads never hit OS argv limits.
postfiat-node status --data-dir "$AUDIT_WORK_DIR" | jq -e -s \
  --arg chain "$EXPECTED_CHAIN_ID" \
  --arg genesis "$EXPECTED_GENESIS_HASH" \
  --arg req_h "$REQUESTED_H_AUDIT" \
  --arg tip "${EXPECTED_AUDIT_TIP_HASH:-}" \
  --arg root "${EXPECTED_AUDIT_STATE_ROOT:-}" \
  --slurpfile m "$AUDIT_EXPORT_DIR/snapshot_manifest.json" \
  --slurpfile v "$AUDIT_META_DIR/verify-state.json" \
  --slurpfile vs "$AUDIT_META_DIR/verify-shielded.json" \
  --slurpfile h "$AUDIT_META_DIR/history-status.json" \
  'length == 1
   and .[0].chain_id == $chain and .[0].genesis_hash == $genesis
   and .[0].block_height == $v[0].block_log.block_count
   and .[0].block_tip_hash == $v[0].block_log.tip_hash
   and .[0].state_root == $v[0].block_log.state_root
   and $v[0].verified == true and $v[0].block_log.verified == true and $v[0].shielded.verified == true
   and $v[0].chain_id == $chain and $v[0].genesis_hash == $genesis
   and $vs[0].verified == true
   and $h[0].block_log_verified == true and $h[0].chain_id == $chain and $h[0].genesis_hash == $genesis
   and (($h[0].current_height == 0 and $h[0].local_block_range.first_height == null and $h[0].local_block_range.last_height == null and $h[0].local_block_range.count == 0)
        or ($h[0].current_height > 0 and $h[0].local_block_range.first_height == 1 and $h[0].local_block_range.last_height == $h[0].current_height and $h[0].local_block_range.count == $h[0].current_height))
   and $m[0].chain_id == $chain and $m[0].genesis_hash == $genesis
   and $m[0].block_height == $v[0].block_log.block_count
   and $m[0].block_tip_hash == $v[0].block_log.tip_hash
   and $m[0].state_root == $v[0].block_log.state_root
   and $h[0].current_height == $v[0].block_log.block_count
   and $h[0].block_tip_hash == $v[0].block_log.tip_hash
   and (
     if $req_h == "ARCHIVE_TIP" then
       ($tip == "" or $m[0].block_tip_hash == $tip)
       and ($root == "" or $m[0].state_root == $root)
     else
       ($req_h | test("^[0-9]+$"))
       and ($m[0].block_height <= ($req_h | tonumber))
       and ($m[0].block_height < ($req_h | tonumber)
            or (($tip == "" or $m[0].block_tip_hash == $tip)
                and ($root == "" or $m[0].state_root == $root)))
     end
   )' >/dev/null

# Confirm verify-shielded.json agrees with the verified export's shielded.json
# on Orchard pool identity and common output/nullifier counts before deciding
# whether Asset-Orchard note lookups apply.
ORCHARD_POOL_ID="$(jq -r '.orchard_pool_id // ""' "$AUDIT_META_DIR/verify-shielded.json")"
VS_OUTPUT_COUNT="$(jq -r '.orchard_output_count' "$AUDIT_META_DIR/verify-shielded.json")"
VS_NULLIFIER_COUNT="$(jq -r '.orchard_nullifier_count' "$AUDIT_META_DIR/verify-shielded.json")"
EXPORT_POOL_ID="$(jq -r '.orchard.pool_id // ""' "$AUDIT_EXPORT_DIR/shielded.json")"
EXPORT_TOTAL_OUTPUTS="$(jq -r '(.orchard.output_commitments // []) | length' "$AUDIT_EXPORT_DIR/shielded.json")"
EXPORT_TOTAL_NULLIFIERS="$(jq -r '(.orchard.nullifiers // []) | length' "$AUDIT_EXPORT_DIR/shielded.json")"
EXPORT_VALUE_OUTPUTS="$(jq -r '(.orchard.encrypted_outputs // []) | length' "$AUDIT_EXPORT_DIR/shielded.json")"
EXPORT_AO_OUTPUTS="$(jq -r '(.orchard.asset_orchard_outputs // []) | length' "$AUDIT_EXPORT_DIR/shielded.json")"
EXPORT_AO_BALANCES="$(jq -r '(.orchard.asset_orchard_balances // []) | length' "$AUDIT_EXPORT_DIR/shielded.json")"

if [ "$ORCHARD_POOL_ID" != "$EXPORT_POOL_ID" ] \
  || [ "$VS_OUTPUT_COUNT" != "$EXPORT_TOTAL_OUTPUTS" ] \
  || [ "$VS_NULLIFIER_COUNT" != "$EXPORT_TOTAL_NULLIFIERS" ] \
  || [ $((EXPORT_VALUE_OUTPUTS + EXPORT_AO_OUTPUTS)) -ne "$EXPORT_TOTAL_OUTPUTS" ]; then
  echo "ERROR: verify-shielded.json disagrees with export shielded.json on Orchard pool identity or commitment/nullifier counts; investigate" >&2
  exit 1
fi
if [ "$ORCHARD_POOL_ID" != "asset-orchard-v1" ] && { [ "$EXPORT_AO_BALANCES" != "0" ] || [ "$EXPORT_AO_OUTPUTS" != "0" ]; }; then
  echo "ERROR: non-Asset-Orchard pool ('$ORCHARD_POOL_ID') has Asset-Orchard balances or outputs; investigate" >&2
  exit 1
fi
if [ "$EXPORT_AO_OUTPUTS" = "0" ] && [ "$EXPORT_AO_BALANCES" != "0" ]; then
  echo "ERROR: shielded.json has Asset-Orchard balances ($EXPORT_AO_BALANCES) with zero asset_orchard_outputs; investigate" >&2
  exit 1
fi

# When Asset-Orchard typed outputs exist, validate NOTES_DIR before creating
# NOTE_STATUS_DIR so a missing path or nested subdirectory fails cleanly.
if [ "$ORCHARD_POOL_ID" = "asset-orchard-v1" ] && [ "$EXPORT_AO_OUTPUTS" != "0" ]; then
  if [ ! -d "$NOTES_DIR" ]; then
    echo "ERROR: NOTES_DIR ('$NOTES_DIR') does not exist or is not a directory" >&2
    exit 1
  fi
  if [ -n "$(find "$NOTES_DIR" -mindepth 2 -name '*.json' -print -quit)" ]; then
    echo "ERROR: found *.json files in subdirectories under NOTES_DIR ('$NOTES_DIR'); place all saved wallet note files directly in NOTES_DIR with unique *.json filenames" >&2
    exit 1
  fi
fi

# Isolate every invocation in a fresh 0700 result directory bound to the verified
# snapshot identity (AssetOrchardNoteStatusReport carries snapshot-dependent
# pool_output/spent/spendable fields with no height, tip hash, or state root).
export NOTE_STATUS_DIR
NOTE_STATUS_DIR="$(mktemp -d "$AUDIT_META_DIR/note-status-$(date -u +%Y%m%dT%H%M%SZ)-XXXXXX")"
chmod 700 "$NOTE_STATUS_DIR"
jq '{chain_id, genesis_hash, block_height: .block_log.block_count, block_tip_hash: .block_log.tip_hash, state_root: .block_log.state_root}' \
  "$AUDIT_META_DIR/verify-state.json" > "$NOTE_STATUS_DIR/snapshot-identity.json"
: > "$NOTE_STATUS_DIR/succeeded-notes.tsv"
: > "$NOTE_STATUS_DIR/failed-notes.tsv"

# Skip note lookup whenever zero Asset-Orchard typed outputs exist at the covered
# height: (a) no Orchard pool yet (orchard_pool_id == ""), (b) another Orchard
# pool ID (e.g. "orchard-v1"), or (c) value-only Orchard activity under
# "asset-orchard-v1" with omitted/empty asset_orchard_outputs and
# asset_orchard_balances. Confirm Step 2 accepted Asset-Orchard actions == 0 in
# all three cases.
if [ "$ORCHARD_POOL_ID" != "asset-orchard-v1" ] || [ "$EXPORT_AO_OUTPUTS" = "0" ]; then
  jq -n \
    --arg pool_id "$ORCHARD_POOL_ID" \
    --argjson ao_outputs "$EXPORT_AO_OUTPUTS" \
    --argjson val_outputs "$EXPORT_VALUE_OUTPUTS" \
    '{orchard_pool_id: $pool_id, asset_orchard_outputs_present: false, asset_orchard_output_count: $ao_outputs, value_only_output_count: $val_outputs, note_lookup_skipped: true}' \
    > "$NOTE_STATUS_DIR/pool-status.json"
  echo "INFO: zero Asset-Orchard typed outputs at covered height (orchard_pool_id='${ORCHARD_POOL_ID}', value_only_outputs=${EXPORT_VALUE_OUTPUTS}); confirm Step 2 accepted Asset-Orchard actions == 0, record zero Asset-Orchard outputs, and skip note lookup." >&2
else
  jq -n \
    --arg pool_id "$ORCHARD_POOL_ID" \
    --argjson ao_outputs "$EXPORT_AO_OUTPUTS" \
    --argjson val_outputs "$EXPORT_VALUE_OUTPUTS" \
    '{orchard_pool_id: $pool_id, asset_orchard_outputs_present: true, asset_orchard_output_count: $ao_outputs, value_only_output_count: $val_outputs, note_lookup_skipped: false}' \
    > "$NOTE_STATUS_DIR/pool-status.json"

  shopt -s nullglob
  note_count=0
  for note_file in "$NOTES_DIR"/*.json; do
    note_count=$((note_count + 1))
    label="$(basename -- "$note_file" .json)"
    tmp_out="$NOTE_STATUS_DIR/${label}.status.json.tmp"
    err_out="$NOTE_STATUS_DIR/${label}.err"
    rm -f -- "$tmp_out" "$err_out"

    if postfiat-node asset-orchard-note-status \
        --data-dir "$AUDIT_WORK_DIR" \
        --note-file "$note_file" \
        > "$tmp_out" 2> "$err_out" \
      && jq -e '.schema == "postfiat-asset-orchard-note-status-report-v1"' \
        "$tmp_out" >/dev/null 2>> "$err_out"; then
      mv -- "$tmp_out" "$NOTE_STATUS_DIR/${label}.status.json"
      printf '%s\t%s\n' "$label" "$NOTE_STATUS_DIR/${label}.status.json" >> "$NOTE_STATUS_DIR/succeeded-notes.tsv"
      rm -f -- "$err_out"
    else
      rc=$?
      rm -f -- "$tmp_out" "$NOTE_STATUS_DIR/${label}.status.json"
      printf '%s\t%s\n' "$label" "$rc" >> "$NOTE_STATUS_DIR/failed-notes.tsv"
    fi
  done
  if [ "$note_count" -eq 0 ]; then
    echo "WARNING: no *.json files found in NOTES_DIR ('$NOTES_DIR') while asset_orchard_outputs=${EXPORT_AO_OUTPUTS}; zero saved note status reports were produced—in Step 4, count only the opening or ownership/nullifier gaps that remain after verifying on-chain public deposit openings and disclosed egress joins." >&2
  fi
fi
```

Consume only the current invocation's `$NOTE_STATUS_DIR`—specifically the valid
`${label}.status.json` files listed in `$NOTE_STATUS_DIR/succeeded-notes.tsv`,
verified against `$NOTE_STATUS_DIR/snapshot-identity.json`—into Step 3b and Step
4. Never reuse a shared `note-status` directory across retries or snapshots:
`AssetOrchardNoteStatusReport` carries snapshot-dependent `pool_output`,
`spent`, and `spendable` fields without height, tip hash, or state root, so
leftover reports from an earlier run cannot be distinguished from current-run
results.

Inspect `$NOTE_STATUS_DIR/failed-notes.tsv` and each `${label}.err` offline
(keeping all outputs inside the `0700` confidential directory): treat individual
unreadable, malformed, or invalid note files as **confidential note-evidence
gaps** without halting reconciliation of the remaining valid notes (and apply
each verdict's single precedence rule once so verified discrepancies still take
precedence over gaps). Keep valid pre-deposit histories distinct from archive
and store failures:

- **Valid history with zero Asset-Orchard outputs:** a verified store or prefix
  with zero accepted Asset-Orchard actions in `1..=H_covered` can appear in
  three valid forms: (a) no Orchard pool yet (`shielded.orchard` omitted, so
  `verify-shielded.json` reports `verified == true` with `orchard_pool_id == ""`,
  `orchard_output_count == 0`, and `orchard_nullifier_count == 0`), (b) an
  Orchard pool with a different ID (`orchard_pool_id != "asset-orchard-v1"`,
  such as legacy `orchard-v1`), or (c) `orchard_pool_id == "asset-orchard-v1"`
  populated solely by value-only Orchard actions (`encrypted_outputs` non-empty,
  and `asset_orchard_outputs` and `asset_orchard_balances` omitted or
  empty—treating absent fields as `[]`). In cases (a) and (b),
  `asset-orchard-note-status` refuses before opening `--note-file`
  (`AssetOrchard pool is empty; ...`). In all three cases, when the verified
  export and Step 2's accepted actions agree Asset-Orchard has zero outputs at
  `H_covered`, record `$NOTE_STATUS_DIR/pool-status.json` confirming zero
  Asset-Orchard outputs and skip note lookup rather than flagging an archive
  failure or an Asset-Orchard discrepancy.
- **Unreadable store, mismatched retry artifacts, or contradicting pool:** if
  Step 1's verification gate failed, if `$AUDIT_WORK_DIR`, `$AUDIT_EXPORT_DIR`,
  and `$AUDIT_META_DIR` disagree on snapshot identity, trusted chain/genesis, or
  the commissioned target bounds/pins (`REQUESTED_H_AUDIT`,
  `EXPECTED_AUDIT_TIP_HASH`, `EXPECTED_AUDIT_STATE_ROOT`), if `$AUDIT_WORK_DIR`
  fails to read `genesis` or `shielded` state, or if the pool state contradicts
  verified history (for example, `verify-shielded.json` and `shielded.json`
  disagree on pool ID or counts, `asset_orchard_balances` is non-empty despite
  zero `asset_orchard_outputs`, accepted Asset-Orchard actions exist in
  `1..=H_covered` while the pool is absent or has a different `pool_id`, or
  `asset-orchard-note-status` returns a pool-absent error despite
  `verify-shielded.json` reporting `asset-orchard-v1`), stop and investigate as
  an archive-verification or state-consistency failure rather than a note gap.

`asset-orchard-note-status` omits signing and viewing secrets (`nk`, `rivk`,
`spend_auth_signing_key`, `rseed`), but its `AssetOrchardNoteStatusReport` JSON
still discloses **confidential audit evidence**: `asset_id`, `amount`, the
commitment-to-nullifier link (`output_commitment` and `nullifier`), `spent` /
`spendable` state, and `note_file` (the local file path). Store status reports
with `0700`/`0600` permissions, limit sharing strictly to the intended auditor
(redacting `note_file` if not required), and **never commit or paste linked
note status reports into public channels**.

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

1. **Require `pool_output == true` and Asset-Orchard typed-output membership.**
   Reject any report with `pool_output != true` (for example, notes created
   after `H_prefix`, rejected deposits, or notes from another chain—do not count
   non-pool notes). Because `asset-orchard-note-status` checks `pool_output`
   against the common `pool.output_commitments` list, also require
   `report.output_commitment` to appear in `asset_orchard_output_commitments`
   (`shielded.orchard.asset_orchard_outputs // []` from Step 2.4); if an
   Asset-Orchard note report ever matches a value-only `encrypted_outputs`
   commitment instead of `asset_orchard_outputs`, flag a cross-family commitment
   collision discrepancy.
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
   If ownership consistency cannot be verified for a note (or if the offline
   ownership equation fails), do not admit its unverified nullifier into
   private-spend or unspent matching; record an **ownership/nullifier evidence
   gap** for each verdict whose window depends on that note, and apply that
   verdict's single precedence rule once (a verified discrepancy elsewhere still
   resolves to `discrepancy` / `insolvent / discrepancy`; otherwise an affected
   verdict resolves to `inconclusive`).

## Step 4: Reconcile notes against every action and establish solvency (non-circular)

Maintain two explicitly distinct evidence levels per `output_commitment`:

1. **Authenticated note record** (from Step 3a + Step 3b ownership consistency):
   supplies `asset_id`, `amount`, `output_commitment`, authenticated
   `nullifier`, `pool_output == true`, `spent`, and `spendable`. Required for
   matching any **private spend** (swap, private egress, private primary) and
   for classifying any note as **unspent** at `H_covered` (`H_audit`, or
   `H_prefix` on a verified shorter archive or separately authenticated
   prefix).
2. **Public amount opening only** (from an on-chain `asset_orchard_ingress_v1`
   payload's `note` [`AssetOrchardIngressNote`], **or** from an on-chain
   `asset_orchard_ingress_v2` payload carrying a verified five-field
   `commitment_opening` [`AssetOrchardIngressCommitmentOpening`: `g_d`, `pk_d`,
   `rho`, `psi`, `rcm`], accepted either during the scheduled pre-activation
   window or at/after `orchard_ingress_binding_v1_activation_height`): both
   recompute `output_commitment` from `pool_domain`, `AssetTag(asset_id)`, and
   `amount`, establishing `(output_commitment, asset_id, amount)` at deposit
   creation (which can establish the deposit amount for Verdict 1 even if a
   holder supplies no saved wallet note file). Neither carries `nk`, `rivk`, or
   `spend_auth_signing_key`, so neither supplies an
   `AssetOrchardNoteStatusReport`, a derived `nullifier`, or ownership/unspent
   classification. A later accepted **disclosed egress**
   (`asset_orchard_egress_v1`) supplies `(output_commitment, nullifier, note,
   nk, rivk, spend_auth_verification_key [ak], spend_auth_randomizer [alpha],
   randomized_verification_key [rk], spend_authorization_signature)`, which
   verifies R6 ownership and the explicit commitment-to-nullifier spend join on
   chain without requiring a saved wallet file.

Deduplicate all admitted records and public openings by `output_commitment`. If
two records or openings claim the same `output_commitment` with any differing
`asset_id`, `amount`, or `nullifier`, record a **discrepancy** for every verdict
whose window covers that commitment (Verdict 1 if created or spent in
`1..=H_PRE_CUTOVER`; Verdict 2 for `1..=H_audit`), while still recording any
remaining coverage gaps so each verdict's single precedence rule applies
consistently.

### 4a. Check complete output coverage and evidence sufficiency

Compare the unique set of commitments having verified Asset-Orchard openings
(Step 3 authenticated note records, plus any verified on-chain
`asset_orchard_ingress_v1` `note` openings, any verified on-chain
`asset_orchard_ingress_v2` `commitment_opening` payloads, and any verified
on-chain `asset_orchard_egress_v1` disclosed-egress openings) against
**`asset_orchard_output_commitments`** at `H_covered` (`H_audit`, or `H_prefix`
on a verified shorter archive or separately authenticated prefix)—verified in
Step 2.4 to equal `[r.output_commitment for r in
(shielded.orchard.asset_orchard_outputs // [])]` (treating an omitted field as
`[]`) and to partition `shielded.orchard.output_commitments` together with
`value_only_output_commitments` (empty `[]` whenever zero accepted
Asset-Orchard actions occurred in `1..=H_covered`, whether `shielded.orchard`
is absent, uses another `pool_id`, or holds only value-only Orchard outputs
under `"asset-orchard-v1"`):

- Every commitment in `asset_orchard_output_commitments` at `H_covered` must
  appear in the unique opened set, and no verified record may refer to an absent
  commitment or to a value-only `encrypted_outputs` commitment (exact set
  equality against `asset_orchard_output_commitments`; zero unexplained
  Asset-Orchard outputs). When auditing a verified shorter archive or separately
  authenticated prefix with `H_prefix < H_audit`, also retain the uncovered tail
  block-coverage gaps (`(H_prefix + 1)..=H_PRE_CUTOVER` for Verdict 1 if
  `H_prefix < H_PRE_CUTOVER`; `(H_prefix + 1)..=H_audit` for Verdict 2).
- Both `asset_orchard_ingress_v1` and `asset_orchard_ingress_v2`
  `commitment_opening` count **only as public amount openings**: they establish
  deposit `(asset_id, amount)` binding (including for Verdict 1), but unless
  the commitment is matched to a verified explicit disclosed egress
  (`asset_orchard_egress_v1`), you still require independently authenticated
  nullifier and ownership evidence (a Step 3 record) to match a private spend
  or classify it as unspent (`spendable == true`) for Verdict 2.
- If any on-chain **Asset-Orchard** `output_commitment` lacks an opening—or
  lacks required ownership/nullifier evidence for a private spend or unspent
  classification—record that missing item as an **evidence gap** (tagged with
  the affected verdict window: `1..=H_PRE_CUTOVER` for Verdict 1, `1..=H_audit`
  for Verdict 2), continue checking every covered action, and apply each
  verdict's **single precedence rule** once at Step 5:
  - A proven discrepancy within a verdict's window yields **`discrepancy /
    incident`** (Verdict 1) or **`insolvent / discrepancy`** (Verdict 2), even
    with gaps present (record every gap alongside the discrepancy).
  - Only when **zero** discrepancies are proven in a verdict's window does an
    evidence gap in that verdict's window yield **`inconclusive`**.
  - A gap strictly after `H_PRE_CUTOVER` (`(H_PRE_CUTOVER + 1)..=H_audit`) does
    not change an already established Verdict 1 result for `1..=H_PRE_CUTOVER`.

### 4b. Reconcile every accepted action in exact transaction order

Walk all accepted Orchard-family actions from block 1 through `H_covered`
(`H_audit`, or `H_prefix` on a verified shorter archive or separately
authenticated prefix) in exact block/batch/action order. Advance the shared
Merkle tree (`all_output_commitments` and retained `root_history`) on every
output-appending action across **both** families—for value-only Orchard actions
(`orchard_action_v1`, `orchard_withdraw_v1`, `orchard_deposit_v1`), append
their `output_commitments` to the shared tree and retain their `nullifiers` in
`value_only_nullifiers` without admitting them into the Asset-Orchard unspent
set or `asset_orchard_balances`—while maintaining the set of created-so-far
unspent **Asset-Orchard** commitments and reconciling every accepted
Asset-Orchard action below. Track discrepancies and gaps separately for
`1..=H_PRE_CUTOVER` (Verdict 1) and `1..=H_audit` (Verdict 2):

1. **Deposits (`asset_orchard_ingress_v1` and `asset_orchard_ingress_v2`).**
   Locate the verified public amount opening or authenticated note record
   matching `payload.output_commitment` and confirm
   `asset_id == payload.asset_id` and `amount == payload.amount`. Both
   `asset_orchard_ingress_v1` (`payload.note`) and `asset_orchard_ingress_v2`
   with `payload.commitment_opening` (in the scheduled pre-activation window or
   at/after activation) supply verified public amount openings directly
   (confirming commitment recomputation and exact agreement with any Step 3
   record if one is also present); an `asset_orchard_ingress_v2` without
   `commitment_opening` requires a Step 3 record or a matching disclosed egress
   opening (otherwise record an opening evidence gap for the affected verdict
   window(s)). Mark the commitment created and unspent at this position.
2. **Disclosed egress (`asset_orchard_egress_v1`).**
   Verify the explicit on-chain `(payload.output_commitment, payload.nullifier)`
   join directly: confirm `payload.output_commitment` was created earlier and is
   currently unspent, `payload.note.value == payload.amount`, its tag matches
   `AssetTag(payload.asset_id)`, its R6 ownership equation holds
   (`pk_d == [CommitIvk(ak, nk, rivk)] * g_d`), and `payload.nullifier` matches
   the derived nullifier from `(pool_domain, payload.nk, payload.note.rho,
   payload.note.psi, payload.output_commitment)`. If a Step 3 authenticated note
   report is also present, confirm exact agreement. Mark the commitment spent
   under `payload.nullifier`.
3. **Private egress (`asset_orchard_private_egress_v1`, including allowlisted
   `postfiat-wan-devnet-2` pre-repin archive egresses at heights 82–597).**
   Locate the unique earlier unspent **Step 3 authenticated note record** whose
   `report.nullifier == payload.nullifier` and whose commitment existed under
   `payload.anchor` (a retained root at or before this action). Confirm
   `report.asset_id == payload.asset_id` and `report.amount == payload.amount`.
   Mark that commitment spent under `payload.nullifier`. (A public amount
   opening from `asset_orchard_ingress_v1` or `asset_orchard_ingress_v2`
   `commitment_opening` without Step 3 nullifier/ownership evidence cannot
   satisfy this match; record an ownership/nullifier evidence gap for the
   affected verdict window(s) and apply each verdict's single precedence rule
   once.)
4. **Swaps (`shielded_swap_v1`, both `AssetOrchardSwapAction` and allowlisted
   `postfiat-wan-devnet-2` pre-pricing archive swaps at heights 17–596).**
   Parse `payload.swap_json`. Locate the two earlier unspent **Step 3
   authenticated input note records** `in0` and `in1` matching `nullifiers[0]`
   and `nullifiers[1]` (both created before and included under `anchor`), and
   locate the two verified output records `out0` and `out1` matching
   `output_commitments[0]` and `output_commitments[1]`:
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
     applicable consensus price/band or FX-fix record at that block height. A
     verified violation of this pricing check in `1..=H_PRE_CUTOVER` triggers a
     **Verdict 1 discrepancy** (and any post-cutover violation is an immediate
     consensus incident); by itself (if pair conservation and unspent sums
     hold), a historical price discrepancy does not establish Verdict 2
     insolvency.
   - **Pre-pricing archive swaps (no `pricing_claim` in `swap_json`):** The
     two-note pair permutation check still applies; record swap price
     compliance for those historical batches as a **historical price-evidence
     gap** (unavailable on chain unless independent price evidence exists).
     Apply Verdict 1's single precedence rule once: if zero discrepancies are
     proven in `1..=H_PRE_CUTOVER`, Verdict 1 historical price compliance is
     `inconclusive` (while value and pair conservation may be recorded as
     reconciled if fully covered); if any discrepancy is proven in
     `1..=H_PRE_CUTOVER`, Verdict 1 is `discrepancy / incident` with this gap
     listed alongside it. This price-record gap does **not** block a `solvent`
     Verdict 2 when the complete independently authenticated note inventory
     reconciles every commitment, nullifier, and per-asset `live_total` at
     `(H_audit, state_root)`.
   Mark `in0` and `in1` spent under `nullifiers[0..2]` and mark `out0` and
   `out1` created and unspent at this position.
5. **Private primary issue and redeem (`asset_orchard_private_primary_issue_v1`
   and `asset_orchard_private_primary_redeem_v1`).**
   Locate the unique earlier unspent **Step 3 authenticated input note record**
   matching the outer `payload.nullifier` (under `payload.anchor`) and the
   verified output record matching `payload.output_commitment`:
   - For **issue**: confirm input note is `(settlement_asset_id,
     settlement_value_atoms)` and output note is `(native_nav_asset_id,
     mint_amount_atoms)`.
   - For **redeem**: confirm input note is `(native_nav_asset_id,
     mint_amount_atoms)` and output note is `(settlement_asset_id,
     settlement_value_atoms)`.
   - Parse `payload.output_validity_action_json` and confirm the output note's
     Step 3 derived `report.nullifier` (or a verified disclosed egress's
     `payload.nullifier` for that commitment) equals
     `output_validity_action.nullifier`. (Remember: this published output
     nullifier is **not** a spent nullifier at creation; it only enters
     `shielded.orchard.nullifiers` if that output note is later spent.)
   Mark the input commitment spent under the outer `payload.nullifier` and mark
   `payload.output_commitment` created and unspent at this position.

### 4c. Complete nullifier reconciliation and non-circular solvency check (Verdict 2)

1. **Exact Asset-Orchard nullifier match:** Confirm the set of all
   Asset-Orchard spent nullifiers matched in Step 4b equals
   **`asset_orchard_nullifiers`** at `H_covered`—verified in Step 2.4 to
   partition `shielded.orchard.nullifiers` together with
   `value_only_nullifiers` (empty `{}` whenever zero accepted Asset-Orchard
   actions occurred in `1..=H_covered`, even if value-only Orchard actions
   emitted nullifiers under `pool_id == "asset-orchard-v1"`; zero unexplained
   Asset-Orchard spends, zero unmatched Asset-Orchard nullifiers).
2. **Unspent authentication, cross-family isolation, and union-of-assets sum:**
   Let `U` be the set of unique Asset-Orchard commitments
   (`asset_orchard_output_commitments`) created in `1..=H_covered` that were
   never matched to any Asset-Orchard spend in Step 4b. Every commitment in `U`
   **must** have a Step 3 authenticated note record with ownership consistency
   verified and `report.spendable == true` (confirming `report.nullifier` is in
   neither `asset_orchard_nullifiers` nor `value_only_nullifiers`; if an
   unspent Asset-Orchard note's authenticated nullifier appears in
   `value_only_nullifiers`, record a cross-family nullifier discrepancy; a
   public amount opening from `asset_orchard_ingress_v1` or
   `asset_orchard_ingress_v2` `commitment_opening` without Step 3
   ownership/nullifier evidence cannot be classified as unspent—record a
   Verdict 2 ownership/nullifier evidence gap and apply Verdict 2's single
   precedence rule once: `insolvent / discrepancy` if any solvency discrepancy
   is proven in `1..=H_audit`, otherwise `inconclusive`). Let `Assets` be the
   union of all `asset_id` values present in `U` and all `asset_id` values
   present in `shielded.orchard.asset_orchard_balances // []` at `H_covered`
   (empty when zero accepted Asset-Orchard actions occurred and
   `asset_orchard_balances` is omitted or empty; treating any asset absent from
   `asset_orchard_balances` as `live_total = 0`).
3. **Per-asset solvency equality:** For every asset `A` in `Assets`, confirm:
   `sum(report.amount for report in U where report.asset_id == A) == live_total[A]`.
4. **Verdict 2 gate:** Report **`solvent`** at
   `(H_audit, block_tip_hash, state_root)` **only** when zero
   solvency/accounting discrepancies exist, unexplained Asset-Orchard outputs =
   0, unexplained Asset-Orchard spends = 0, missing blocks in `1..=H_audit` = 0
   (including zero uncovered tail heights when auditing a verified shorter
   archive or prefix), notes lacking required ownership/nullifier
   authentication = 0, and every asset in `Assets` balances exactly (which
   holds vacuously with zero commitments, nullifiers, and balances when fully
   authenticated `1..=H_audit` contains zero accepted Asset-Orchard actions).
   Report **`insolvent / discrepancy`** whenever any verified
   solvency/accounting contradiction occurs (even alongside coverage gaps);
   otherwise report **`inconclusive`** when any required evidence in
   `1..=H_audit` is missing.

## Step 5: Record separate outcomes and clean up

Record a public-safe aggregate audit summary containing **no** keys, seeds, raw
wallet note files, private openings, or confidential per-note
`AssetOrchardNoteStatusReport` JSON objects:

- **Chain and archive identity:** `chain_id`, `genesis_hash`, the independent
  trusted source used to verify them, baseline SHA-256 manifest hash of
  `$AUDIT_ORIG_DIR`, pre-cutover window checked (`1..=H_PRE_CUTOVER` inclusive;
  `1..=2263` on `postfiat-wan-devnet-2`), and whether any shielded actions
  occurred in any audited empty sub-range (e.g., `2260..=2263` on
  `postfiat-wan-devnet-2`).
- **Requested audit tip (Verdict 2 target):** target selection mode
  (preselected `REQUESTED_H_AUDIT` with any independently known tip hash / state
  root, or expressly commissioned `ARCHIVE_TIP`), `H_audit`, `block_tip_hash`,
  `state_root` (when known for the requested tip), and intervening action
  coverage (`(H_PRE_CUTOVER + 1)..=H_covered` if `H_covered > H_PRE_CUTOVER`).
- **Verified prefix identity (when auditing a verified shorter archive or
  separately authenticated prefix with `H_prefix < H_audit`, or a fallback under
  `REQUESTED_H_AUDIT="ARCHIVE_TIP"` without matching known target pins):**
  `H_prefix`, `prefix_block_tip_hash`, `prefix_state_root`, and the uncovered
  tail ranges (`(H_prefix + 1)..=H_PRE_CUTOVER` for Verdict 1 if
  `H_prefix < H_PRE_CUTOVER`; `(H_prefix + 1)..=H_audit`—or target tail above
  `H_prefix` marked unknown—for Verdict 2).
- **Orchard pool and action-family summary at `H_covered`:** whether
  `shielded.orchard` existed, its `pool_id`, accepted Asset-Orchard action /
  output / nullifier counts, and whether any accepted value-only Orchard actions
  (`orchard_action_v1`, `orchard_withdraw_v1`, `orchard_deposit_v1`) occurred
  (with their `pool_id`, output count, and nullifier count, noting that
  value-only PFT turnstile note-level solvency is governed separately from this
  Asset-Orchard audit).
- **Verdict 1 — Observed economic misuse (`1..=H_PRE_CUTOVER`):** `reconciled`
  ("no unexplained economic discrepancy in the covered pre-cutover history"),
  `inconclusive` (naming every missing block, unopened Asset-Orchard output
  commitment, unauthenticated Asset-Orchard private spend, or unavailable price
  record in `1..=H_PRE_CUTOVER`, distinguishing value/pair conservation from
  price compliance when pre-pricing archive swaps lack `pricing_claim`), or
  `discrepancy` (naming the exact height, batch ID, and invariant violated,
  alongside any remaining coverage gaps).
- **Verdict 2 — Pool solvency at `(H_audit, state_root)`:** `solvent` (with
  unique Asset-Orchard commitment count, spent nullifier count, unspent note
  count, and per-asset `live_total` totals, zero unexplained outputs/spends and
  zero unauthenticated unspent/privately spent notes), `inconclusive` (naming
  every missing block, unopened Asset-Orchard commitment, or unauthenticated
  Asset-Orchard note in `1..=H_audit`), or `insolvent / discrepancy` (naming
  the exact height, batch ID, or asset mismatch, alongside any remaining
  coverage gaps).

If any check reports a **discrepancy**, stop, preserve `$AUDIT_ORIG_DIR` and
`$AUDIT_EXPORT_DIR` (and keep confidential note-status reports offline under
restricted `0700`/`0600` custody), follow
[incident-response.md](incident-response.md), and do not publish keys, seeds,
linked note reports, or exploit details in public channels.

Remove temporary working copies (`$AUDIT_WORK_DIR` / `$FRESH_PREFIX_STORE`),
temporary note copies from `$NOTES_DIR`, and temporary confidential status
reports from `$NOTE_STATUS_DIR` (and any earlier `$AUDIT_META_DIR/note-status-*`
directories) when finished (retaining only what is required under restricted
offline custody if an incident investigation is opened).
