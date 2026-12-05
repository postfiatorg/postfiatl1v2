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
    inclusive against your own verified archive—including verified absence of
    relevant shielded actions in any empty sub-range (for example, blocks
    2260–2263 on `postfiat-wan-devnet-2` must be verified in your own archive
    rather than assumed from an earlier handoff or report), with `chain_id` and
    `genesis_hash` matched against an independent trusted source.
  - Verified opening evidence for every commitment created in
    `1..=H_PRE_CUTOVER`, independently authenticated ownership/nullifier
    evidence for every privately matched spend in `1..=H_PRE_CUTOVER`, and a
    verified explicit join for every disclosed egress in `1..=H_PRE_CUTOVER`.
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
    every commitment and spend in `1..=H_PRE_CUTOVER` is uniquely matched with
    the required opening/ownership/nullifier evidence, and every swap's pair
    conservation and price compliance are verified. When zero discrepancies
    exist in `1..=H_PRE_CUTOVER`, if pre-pricing archive swaps omit
    `pricing_claim` and lack independent price evidence, record **historical
    price compliance** as `inconclusive` even when value and two-note pair
    conservation across `1..=H_PRE_CUTOVER` are reconciled. Even
    complete economic reconciliation establishes only "no unexplained economic
    discrepancy in the covered history": a historical zero-knowledge proof
    transcript does not reveal which private witness an old prover actually
    used.
  - **`inconclusive`:** Whenever no discrepancy is found in
    `1..=H_PRE_CUTOVER`, yet any block in `1..=H_PRE_CUTOVER` is missing, any
    required opening or ownership/nullifier evidence for an action in
    `1..=H_PRE_CUTOVER` is missing, or any required historical swap pricing
    record is unavailable.

### Verdict 2 — Pool solvency at named tip `(H_audit, block_tip_hash, state_root)`

- **Height and scope:** Block 1 through `H_audit` inclusive
  (`H_audit >= H_PRE_CUTOVER`). Identify `H_audit`, `block_tip_hash`, and
  `state_root` separately from `H_PRE_CUTOVER`. If `H_audit > H_PRE_CUTOVER`,
  include every accepted Asset-Orchard action in
  `(H_PRE_CUTOVER + 1)..=H_audit` so cumulative commitments, nullifiers, and
  per-asset `ingress_total`, `egress_total`, and `live_total` match
  `shielded.json` at `(H_audit, state_root)`.
- **Required evidence:**
  - Authenticated, gap-free block coverage from block 1 through `H_audit`
    inclusive (with `chain_id` and `genesis_hash` matched against the
    independent trusted source).
  - Exact public accounting replay matching `shielded.orchard.output_commitments`,
    `shielded.orchard.nullifiers`, and every asset's `(ingress_total,
    egress_total, live_total)` in `shielded.json`.
  - Complete unique opening coverage for every commitment in
    `shielded.orchard.output_commitments`, independently authenticated
    ownership/nullifier evidence for every privately spent note and every
    unspent note (plus verified explicit joins for disclosed spends), exact
    spent-nullifier set equality against `shielded.orchard.nullifiers`, and
    exact per-asset unspent note sums equal to `live_total[A]` across the union
    of assets.
- **Independence from historical swap price compliance:**
  - An unavailable historical swap pricing record (such as pre-pricing archive
    swaps without `pricing_claim`) leaves Verdict 1 price compliance
    `inconclusive` when no Verdict 1 discrepancy is proven, and does **not**
    block a `solvent` Verdict 2 when a
    complete, independently authenticated note inventory matches every
    commitment, nullifier, and per-asset `live_total[A]` at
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
    missing blocks in `1..=H_audit` = 0, unexplained outputs = 0, unexplained
    spends = 0, notes lacking required ownership/nullifier authentication = 0,
    and every asset `A` in `Assets` balances `sum(unspent_notes[A]) ==
    live_total[A]` at `(H_audit, block_tip_hash, state_root)`.
  - **`inconclusive`:** Whenever no solvency discrepancy is proven, yet any
    block in `1..=H_audit`, any on-chain output commitment's opening, or any
    required ownership/nullifier evidence for a privately spent or unspent note
    is missing. An individual wallet's notes establish only that wallet's own
    coverage unless the combined verified note set satisfies the full gate
    above.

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
- Replaying all blocks `1..=H_audit` reproduces the exact ordered
  `output_commitments`, exact `nullifiers` set, and exact per-asset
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
   check for every on-chain output commitment at `H_audit`, an observer cannot
   confirm that unspent note values sum to `live_total[A]` for every asset.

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
`$AUDIT_META_DIR` mixes verification outputs across runs), fail fast on every
copy, verifier, or `jq` gate (`set -euo pipefail`), verify `chain_id` and
`genesis_hash` against your independent trusted source, and check every JSON
`verified` field explicitly (the CLI prints JSON and exits 0 even if a report
sets `"verified": false`):

```bash
set -euo pipefail

export AUDIT_ORIG_DIR="/path/to/immutable-evidence-original"
export AUDIT_WORK_DIR="/path/to/offline-audit-work-$(date -u +%Y%m%dT%H%M%SZ)"
export AUDIT_EXPORT_DIR="/path/to/offline-audit-export-$(date -u +%Y%m%dT%H%M%SZ)"
export AUDIT_META_DIR="/path/to/offline-audit-reports-$(date -u +%Y%m%dT%H%M%SZ)"

# Network parameters: set from an independent trusted source (not from the store under audit).
# On postfiat-wan-devnet-2, H_PRE_CUTOVER=2263 (blocks 2263/2264 activated #482/#497).
export H_PRE_CUTOVER=2263
export EXPECTED_CHAIN_ID="postfiat-wan-devnet-2"
export EXPECTED_GENESIS_HASH="<trusted-96-hex-genesis-hash-from-external-source>"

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

# 4. Require verified == true, trusted chain/genesis identity, and gap-free coverage
#    from block 1 through at least H_PRE_CUTOVER (and up to H_audit == last_height).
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
  --argjson h_pre "$H_PRE_CUTOVER" \
  '.block_log_verified == true and .chain_id == $chain and .genesis_hash == $genesis
   and .local_block_range.first_height == 1
   and .local_block_range.last_height >= $h_pre
   and .local_block_range.count == .local_block_range.last_height' \
  "$AUDIT_META_DIR/history-status.json"

# 5. Export complete canonical JSON (merges any *.jsonl append logs and redb
#    transactional storage into portable JSON files with snapshot_manifest.json).
postfiat-node snapshot-export \
  --data-dir "$AUDIT_WORK_DIR" \
  --snapshot-dir "$AUDIT_EXPORT_DIR" \
  > "$AUDIT_META_DIR/snapshot-manifest.json"
chmod -R a-w "$AUDIT_EXPORT_DIR"

# 6. Confirm manifest identity matches both the trusted source and verify-state.json.
jq -e -n \
  --arg chain "$EXPECTED_CHAIN_ID" \
  --arg genesis "$EXPECTED_GENESIS_HASH" \
  --slurpfile m "$AUDIT_META_DIR/snapshot-manifest.json" \
  --slurpfile v "$AUDIT_META_DIR/verify-state.json" \
  '$m[0].chain_id == $chain and $m[0].genesis_hash == $genesis
   and $m[0].block_height == $v[0].block_log.block_count
   and $m[0].block_tip_hash == $v[0].block_log.tip_hash
   and $m[0].state_root == $v[0].block_log.state_root'

# 7. Confirm the frozen original evidence directory is unchanged.
(cd "$AUDIT_ORIG_DIR" && sha256sum -c "$AUDIT_META_DIR/original-evidence.sha256")
```

Record `chain_id`, `genesis_hash` (together with the independent trusted source
used to verify them), and—for a complete Step 1 archive—the verified audit tip
`block_height` (`H_audit`), `block_tip_hash`, and `state_root` from
`$AUDIT_META_DIR/snapshot-manifest.json`. If you recover via a separately
authenticated prefix below (`H_prefix < H_audit`), keep the originally requested
audit tip (`H_audit`, and its requested tip hash and state root if known) in
separate fields from the verified prefix's `block_height` (`H_prefix`),
`prefix_block_tip_hash`, and `prefix_state_root` rather than relabeling the
prefix manifest's height as `H_audit`.

### Partial block coverage (separately authenticated prefix vs. failed store)

Keep the fail-fast verification gate above: if the candidate store fails
`verify-state`, `verify-shielded`, `history-status`, or `snapshot-export` (for
example, a missing interior block fails `verify_blocks` inside both
`verify-state` and `snapshot-export`), **never read or promote surviving files
from that failed store to verified evidence**:

- **If a separately authenticated native prefix store (`$PREFIX_ORIG_DIR`,
  containing keyed state files and `.integrity.key`) is available:** run Step
  1's freeze, SHA-256 baseline, copy to a fresh `$AUDIT_WORK_DIR`,
  `verify-state`, `verify-shielded`, trusted `chain_id`/`genesis_hash` check,
  `history-status` (requiring `block_log_verified == true`, `first_height == 1`,
  and `count == last_height`, relaxing only `.local_block_range.last_height >=
  $h_pre` when `H_prefix < H_PRE_CUTOVER`), `snapshot-export` to a fresh
  `$AUDIT_EXPORT_DIR`, and manifest-vs-`verify-state` check into a fresh
  `$AUDIT_META_DIR`.
- **If a separately authenticated portable canonical prefix export
  (`$PREFIX_EXPORT`, written by `snapshot-export` with `snapshot_manifest.json`
  and portable untagged JSON) is available:** do **not** copy portable JSON
  files directly into a working `--data-dir` for `verify-state` (normal
  `NodeStore` opening in `verify-state` / `read_genesis` requires keyed
  `pftmac1:` integrity trailers and refuses untagged JSON). Instead, freeze and
  hash `$PREFIX_EXPORT`, import it into a fresh non-existent store with
  full-history `postfiat-node snapshot-import`, and apply Step 1's verification
  and identity gates to the imported store and frozen export:

    ```bash
    set -euo pipefail

    # Requires EXPECTED_CHAIN_ID and EXPECTED_GENESIS_HASH from an independent trusted source.
    export PREFIX_EXPORT="/path/to/immutable-prefix-export"
    export FRESH_PREFIX_STORE="/path/to/offline-prefix-store-$(date -u +%Y%m%dT%H%M%SZ)"
    export AUDIT_META_DIR="/path/to/offline-prefix-reports-$(date -u +%Y%m%dT%H%M%SZ)"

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

    # 3. Apply Step 1's verification and identity gates to the imported store
    #    (relaxing only last_height >= $h_pre when H_prefix < H_PRE_CUTOVER).
    export AUDIT_WORK_DIR="$FRESH_PREFIX_STORE"
    export AUDIT_EXPORT_DIR="$PREFIX_EXPORT"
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
       and .local_block_range.first_height == 1
       and .local_block_range.count == .local_block_range.last_height' \
      "$AUDIT_META_DIR/history-status.json"
    jq -e -n \
      --arg chain "$EXPECTED_CHAIN_ID" \
      --arg genesis "$EXPECTED_GENESIS_HASH" \
      --slurpfile m "$PREFIX_EXPORT/snapshot_manifest.json" \
      --slurpfile v "$AUDIT_META_DIR/verify-state.json" \
      '$m[0].chain_id == $chain and $m[0].genesis_hash == $genesis
       and $m[0].block_height == $v[0].block_log.block_count
       and $m[0].block_tip_hash == $v[0].block_log.tip_hash
       and $m[0].state_root == $v[0].block_log.state_root'

    # 4. Confirm the frozen portable prefix export is unchanged.
    (cd "$PREFIX_EXPORT" && sha256sum -c "$AUDIT_META_DIR/prefix-export.sha256")
    ```

- **For either verified prefix (`1..=H_prefix`), keep the originally requested
  audit tip (`H_audit`) separate from the verified prefix identity:** record the
  verified prefix's `block_height` (`H_prefix`), `block_tip_hash`
  (`prefix_block_tip_hash`), and `state_root` (`prefix_state_root`) in separate
  fields from the originally requested audit tip (`H_audit`). Record the
  uncovered tail heights as a block-coverage gap for each affected verdict
  (`(H_prefix + 1)..=H_PRE_CUTOVER` for Verdict 1 if `H_prefix < H_PRE_CUTOVER`;
  `(H_prefix + 1)..=H_audit` for Verdict 2 if `H_prefix < H_audit`), continue
  Steps 2–4 against that verified prefix (`1..=H_prefix` and its `shielded.json`
  at `H_prefix`, so `H_covered = H_prefix`), and apply each verdict's single
  precedence rule once (a verified discrepancy inside the independently
  authenticated prefix still takes precedence over the uncovered tail; without a
  discrepancy, uncovered heights inside a verdict's window leave that verdict
  `inconclusive`).
- **If no separately authenticated prefix archive is available:** stop archive
  extraction at the Step 1 failure, record the verification failure and
  unavailable block range as an archive-coverage gap, do not run Step 2 or Step
  3 against the failed store, and record any verdict whose window lacks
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

1. **Authenticate block continuity from genesis through the verified tip (`H_audit`, or `H_prefix` for a separately authenticated prefix from Step 1).**
   - Read the zero-based `blocks` array from `blocks.json` (`BlockLog`). Verify
     blocks cover every integer height `1..=H_covered` (where `H_covered ==
     H_audit` for a complete export, or `H_covered == H_prefix` for a separately
     authenticated prefix from Step 1) with no interior gaps and exact
     parent-hash linkage: `blocks[0]` is height 1 (`blocks[0].header.height == 1`
     and `blocks[0].header.parent_hash == "genesis"`), and for every
     `1 <= i < len(blocks)`, `blocks[i].header.height == i + 1` and
     `blocks[i].header.parent_hash == blocks[i-1].header.block_hash` (both
     `parent_hash` and `block_hash` are fields under `header`). If any interior
     block is missing or any parent-hash link fails, reject that export as
     unverified and stop—never promote surviving files from a failed store to
     verified evidence (fall back to a separately authenticated prefix if
     available, or record unavailable coverage per Step 1). When auditing a
     separately authenticated prefix `1..=H_prefix`, record the uncovered tail
     heights as a coverage gap for each verdict whose window includes them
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
     a separately authenticated prefix with `H_prefix < H_audit`).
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
     consensus-allowlisted legacy receipt-ID drift), and then filter to
     Asset-Orchard actions for Step 2.3.
3. **Replay every accepted Asset-Orchard action from genesis (`0` balances)
   through `H_covered` (`H_audit`, or `H_prefix` on a separately authenticated
   prefix) in block/action order:**
   - **Rejected actions (`receipt.accepted == false`):** zero nullifiers, zero
     commitments, zero balance changes.
   - **`asset_orchard_ingress_v1` (replay-only historical ingress) and
     `asset_orchard_ingress_v2`:** `+amount` to `ingress_total[asset_id]` and
     `live_total[asset_id]`; append `output_commitment` (must be unique). For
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
     record `nullifier` (must be unique).
   - **`shielded_swap_v1`:** parse `payload.swap_json` (note that on
     `postfiat-wan-devnet-2`, the 31 allowlisted pre-pricing archive swaps at
     heights 17–596 use `ArchivedAssetOrchardSwapReplayAction` without
     `pricing_claim`). Zero change to every asset's `ingress_total`,
     `egress_total`, and `live_total`; record both `nullifiers` (must be
     unique) and append both `output_commitments` (must be unique).
   - **`asset_orchard_private_primary_issue_v1`:** resolve `settlement_asset_id`
     and `native_nav_asset_id` for `route_id`; debit `settlement_asset_id` by
     `settlement_value_atoms` (**`+settlement_value_atoms` to
     `egress_total[settlement_asset_id]`**, **`-settlement_value_atoms` from
     `live_total[settlement_asset_id]`**, must not underflow) and credit
     `native_nav_asset_id` by `mint_amount_atoms` (**`+mint_amount_atoms` to
     `ingress_total[native_nav_asset_id]`** and **`+mint_amount_atoms` to
     `live_total[native_nav_asset_id]`**); record the outer `nullifier` (must
     be unique) and append `output_commitment` (must be unique). Do **not** add
     the inner `output_validity_action.nullifier` to the spent nullifier set at
     creation.
   - **`asset_orchard_private_primary_redeem_v1`:** resolve
     `settlement_asset_id` and `native_nav_asset_id` for `route_id`; debit
     `native_nav_asset_id` by `mint_amount_atoms` (**`+mint_amount_atoms` to
     `egress_total[native_nav_asset_id]`**, **`-mint_amount_atoms` from
     `live_total[native_nav_asset_id]`**, must not underflow) and credit
     `settlement_asset_id` by `settlement_value_atoms`
     (**`+settlement_value_atoms` to `ingress_total[settlement_asset_id]`** and
     **`+settlement_value_atoms` to `live_total[settlement_asset_id]`**);
     record the outer `nullifier` (must be unique) and append
     `output_commitment` (must be unique). Again, do **not** add the inner
     `output_validity_action.nullifier` to the spent nullifier set at creation.
4. **Compare exact ordered outputs, exact sets, and exact balance maps against
   `$AUDIT_EXPORT_DIR/shielded.json` at `H_covered` (`H_audit`, or `H_prefix` on
   a separately authenticated prefix)—not merely counts:**
   - **If zero accepted Asset-Orchard actions occurred in `1..=H_covered`:** an
     absent Orchard pool (`shielded.orchard` omitted/`null`, with
     `verify-shielded.json` reporting `verified == true`, `orchard_pool_id == ""`,
     `orchard_output_count == 0`, and `orchard_nullifier_count == 0`) or an
     existing Orchard pool of a different kind (`shielded.orchard.pool_id !=
     "asset-orchard-v1"`, with empty `asset_orchard_balances` and
     `asset_orchard_outputs`) is a valid state—record explicitly that
     Asset-Orchard has no pool/outputs at `H_covered`. Conversely, if
     `shielded.orchard` has `pool_id == "asset-orchard-v1"` with any
     commitments, nullifiers, or `asset_orchard_balances`, or if a
     non-Asset-Orchard pool carries non-empty `asset_orchard_balances` or
     `asset_orchard_outputs`, that contradicts verified history and requires
     investigation.
   - **If one or more accepted Asset-Orchard actions occurred in
     `1..=H_covered`:** `shielded.orchard` must be present with
     `pool_id == "asset-orchard-v1"` (an absent pool or different `pool_id`
     contradicts verified history and requires investigation), and must match:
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
> from a `0600` file, record that note as an **unrecovered-note evidence gap**
> for each verdict whose window depends on it, and apply that verdict's single
> precedence rule once (a verified discrepancy still resolves to `discrepancy`
> / `insolvent / discrepancy`; otherwise an affected verdict resolves to
> `inconclusive`).

### 3a. Run `asset-orchard-note-status` on every saved wallet note file

```bash
set -euo pipefail
umask 077

# Keep archive verification failures separate from individual note failures:
# run Step 3a only against a store (or separately authenticated prefix) that
# already passed Step 1 verification.
jq -e '.verified == true and .block_log.verified == true and .shielded.verified == true' \
  "$AUDIT_META_DIR/verify-state.json" >/dev/null
jq -e '.verified == true' "$AUDIT_META_DIR/verify-shielded.json" >/dev/null

# Confirm verify-shielded.json agrees with the verified export's shielded.json
# on Orchard pool identity before running note lookups.
ORCHARD_POOL_ID="$(jq -r '.orchard_pool_id // ""' "$AUDIT_META_DIR/verify-shielded.json")"
EXPORT_POOL_ID="$(jq -r '.orchard.pool_id // ""' "$AUDIT_EXPORT_DIR/shielded.json")"
EXPORT_AO_BALANCES="$(jq -r '(.orchard.asset_orchard_balances // []) | length' "$AUDIT_EXPORT_DIR/shielded.json")"
EXPORT_AO_OUTPUTS="$(jq -r '(.orchard.asset_orchard_outputs // []) | length' "$AUDIT_EXPORT_DIR/shielded.json")"
if [ "$ORCHARD_POOL_ID" != "$EXPORT_POOL_ID" ]; then
  echo "ERROR: verify-shielded orchard_pool_id ('$ORCHARD_POOL_ID') disagrees with export shielded.json ('$EXPORT_POOL_ID')" >&2
  exit 1
fi
if [ "$ORCHARD_POOL_ID" != "asset-orchard-v1" ] && { [ "$EXPORT_AO_BALANCES" != "0" ] || [ "$EXPORT_AO_OUTPUTS" != "0" ]; }; then
  echo "ERROR: non-Asset-Orchard pool ('$ORCHARD_POOL_ID') has Asset-Orchard balances or outputs; investigate" >&2
  exit 1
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

# Before the first Asset-Orchard deposit (orchard_pool_id == "") or when only a
# different Orchard pool kind exists (orchard_pool_id != "asset-orchard-v1"),
# asset-orchard-note-status refuses before opening any note file. If the
# verified export and Step 2's accepted actions agree Asset-Orchard has zero
# outputs at the covered height, record that state and skip note lookup.
if [ "$ORCHARD_POOL_ID" != "asset-orchard-v1" ]; then
  jq -n --arg pool_id "$ORCHARD_POOL_ID" \
    '{orchard_pool_id: $pool_id, asset_orchard_pool_present: false, note_lookup_skipped: true}' \
    > "$NOTE_STATUS_DIR/pool-status.json"
  echo "INFO: no asset-orchard-v1 pool at covered height (orchard_pool_id='${ORCHARD_POOL_ID}'); confirm Step 2 accepted Asset-Orchard actions == 0, record zero Asset-Orchard outputs, and skip note lookup." >&2
else
  jq -n --arg pool_id "$ORCHARD_POOL_ID" \
    '{orchard_pool_id: $pool_id, asset_orchard_pool_present: true, note_lookup_skipped: false}' \
    > "$NOTE_STATUS_DIR/pool-status.json"

  shopt -s nullglob
  for note_file in "$NOTES_DIR"/*.json; do
    label="$(basename "$note_file" .json)"
    tmp_out="$NOTE_STATUS_DIR/${label}.status.json.tmp"
    err_out="$NOTE_STATUS_DIR/${label}.err"
    rm -f "$tmp_out" "$err_out"

    if postfiat-node asset-orchard-note-status \
        --data-dir "$AUDIT_WORK_DIR" \
        --note-file "$note_file" \
        > "$tmp_out" 2> "$err_out" \
      && jq -e '.schema == "postfiat-asset-orchard-note-status-report-v1"' \
        "$tmp_out" >/dev/null 2>> "$err_out"; then
      mv "$tmp_out" "$NOTE_STATUS_DIR/${label}.status.json"
      printf '%s\t%s\n' "$label" "$NOTE_STATUS_DIR/${label}.status.json" >> "$NOTE_STATUS_DIR/succeeded-notes.tsv"
      rm -f "$err_out"
    else
      rc=$?
      rm -f "$tmp_out" "$NOTE_STATUS_DIR/${label}.status.json"
      printf '%s\t%s\n' "$label" "$rc" >> "$NOTE_STATUS_DIR/failed-notes.tsv"
    fi
  done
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

- **Valid history with no Asset-Orchard pool:** a verified store or prefix that
  precedes the first Asset-Orchard deposit (`shielded.orchard` omitted, so
  `verify-shielded.json` reports `verified == true` with `orchard_pool_id == ""`,
  `orchard_output_count == 0`, and `orchard_nullifier_count == 0`) or carries
  only a different Orchard pool kind (`orchard_pool_id != "asset-orchard-v1"`,
  such as legacy `orchard-v1`) is valid when the verified export and Step 2's
  accepted actions agree that Asset-Orchard has zero outputs at `H_covered`. In
  both cases, `asset-orchard-note-status` refuses before opening `--note-file`
  (`AssetOrchard pool is empty; ...`); record `$NOTE_STATUS_DIR/pool-status.json`
  confirming zero Asset-Orchard outputs at `H_covered` and skip note lookup
  rather than flagging an archive failure.
- **Unreadable store or contradicting pool:** if Step 1's verification gate
  failed, if `$AUDIT_WORK_DIR` fails to read `genesis` or `shielded` state, or
  if the pool state contradicts verified history (for example, `verify-shielded.json`
  and `shielded.json` disagree, accepted Asset-Orchard actions exist in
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
   `H_prefix` on a separately authenticated prefix).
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

Compare the unique set of commitments having verified openings (Step 3
authenticated note records, plus any verified on-chain `asset_orchard_ingress_v1`
`note` openings, any verified on-chain `asset_orchard_ingress_v2`
`commitment_opening` payloads, and any verified on-chain
`asset_orchard_egress_v1` disclosed-egress openings) against
`shielded.orchard.output_commitments` at `H_covered` (`H_audit`, or `H_prefix`
on a separately authenticated prefix; treating a verified absent or
non-Asset-Orchard pool with zero accepted Asset-Orchard actions in
`1..=H_covered` as an empty commitment set `[]`):

- Every commitment in `shielded.orchard.output_commitments` at `H_covered` must
  appear in the unique opened set, and no verified record may refer to an absent
  commitment (exact set equality; zero unexplained outputs). When auditing a
  separately authenticated prefix with `H_prefix < H_audit`, also retain the
  uncovered tail block-coverage gaps (`(H_prefix + 1)..=H_PRE_CUTOVER` for
  Verdict 1 if `H_prefix < H_PRE_CUTOVER`; `(H_prefix + 1)..=H_audit` for
  Verdict 2).
- Both `asset_orchard_ingress_v1` and `asset_orchard_ingress_v2`
  `commitment_opening` count **only as public amount openings**: they establish
  deposit `(asset_id, amount)` binding (including for Verdict 1), but unless
  the commitment is matched to a verified explicit disclosed egress
  (`asset_orchard_egress_v1`), you still require independently authenticated
  nullifier and ownership evidence (a Step 3 record) to match a private spend
  or classify it as unspent (`spendable == true`) for Verdict 2.
- If any on-chain `output_commitment` lacks an opening—or lacks required
  ownership/nullifier evidence for a private spend or unspent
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

Walk all accepted Asset-Orchard actions from block 1 through `H_covered`
(`H_audit`, or `H_prefix` on a separately authenticated prefix) in exact
block/batch/action order, maintaining the set of created-so-far unspent
commitments and the retained Merkle root history (`root_history`). Track
discrepancies and gaps separately for `1..=H_PRE_CUTOVER` (Verdict 1) and
`1..=H_audit` (Verdict 2):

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

1. **Exact nullifier match:** Confirm the set of all spent nullifiers matched
   in Step 4b equals `shielded.orchard.nullifiers` at `H_covered` (treating a
   verified absent or non-Asset-Orchard pool with zero accepted Asset-Orchard
   actions in `1..=H_covered` as an empty set; zero unexplained spends, zero
   unmatched on-chain nullifiers).
2. **Unspent authentication and union-of-assets sum:** Let `U` be the set of
   unique commitments created in `1..=H_covered` that were never matched to any
   spend in Step 4b. Every commitment in `U` **must** have a Step 3
   authenticated note record with ownership consistency verified and
   `report.spendable == true` (a public amount opening from
   `asset_orchard_ingress_v1` or `asset_orchard_ingress_v2`
   `commitment_opening` without Step 3 ownership/nullifier evidence cannot be
   classified as unspent; record a Verdict 2 ownership/nullifier evidence gap
   and apply Verdict 2's single precedence rule once—`insolvent / discrepancy`
   if any solvency discrepancy is proven in `1..=H_audit`, otherwise
   `inconclusive`). Let `Assets` be the union of
   all `asset_id` values present in `U` and all `asset_id` values present in
   `shielded.orchard.asset_orchard_balances` at `H_covered` (empty when no
   Asset-Orchard pool exists at `H_covered`; treating any asset absent from
   `asset_orchard_balances` as `live_total = 0`).
3. **Per-asset solvency equality:** For every asset `A` in `Assets`, confirm:
   `sum(report.amount for report in U where report.asset_id == A) == live_total[A]`.
4. **Verdict 2 gate:** Report **`solvent`** at
   `(H_audit, block_tip_hash, state_root)` **only** when zero
   solvency/accounting discrepancies exist, unexplained outputs = 0,
   unexplained spends = 0, missing blocks in `1..=H_audit` = 0 (including zero
   uncovered tail heights when recovering from a prefix), notes lacking
   required ownership/nullifier authentication = 0, and every asset in `Assets`
   balances exactly. Report **`insolvent / discrepancy`** whenever any verified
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
- **Requested audit tip (Verdict 2 target):** `H_audit`, `block_tip_hash`,
  `state_root` (when known for the requested tip), and intervening action
  coverage (`(H_PRE_CUTOVER + 1)..=H_covered` if `H_covered > H_PRE_CUTOVER`).
- **Verified prefix identity (when auditing a separately authenticated prefix
  with `H_prefix < H_audit`):** `H_prefix`, `prefix_block_tip_hash`,
  `prefix_state_root`, whether an `asset-orchard-v1` pool existed at
  `H_prefix`, and the uncovered tail ranges (`(H_prefix + 1)..=H_PRE_CUTOVER`
  for Verdict 1 if `H_prefix < H_PRE_CUTOVER`; `(H_prefix + 1)..=H_audit` for
  Verdict 2).
- **Verdict 1 — Observed economic misuse (`1..=H_PRE_CUTOVER`):** `reconciled`
  ("no unexplained economic discrepancy in the covered pre-cutover history"),
  `inconclusive` (naming every missing block, unopened output commitment,
  unauthenticated private spend, or unavailable price record in
  `1..=H_PRE_CUTOVER`, distinguishing value/pair conservation from price
  compliance when pre-pricing archive swaps lack `pricing_claim`), or
  `discrepancy` (naming the exact height, batch ID, and invariant violated,
  alongside any remaining coverage gaps).
- **Verdict 2 — Pool solvency at `(H_audit, state_root)`:** `solvent` (with
  unique commitment count, spent nullifier count, unspent note count, and
  per-asset `live_total` totals, zero unexplained outputs/spends and zero
  unauthenticated unspent/privately spent notes), `inconclusive` (naming every
  missing block, unopened commitment, or unauthenticated note in
  `1..=H_audit`), or `insolvent / discrepancy` (naming the exact height, batch
  ID, or asset mismatch, alongside any remaining coverage gaps).

If any check reports a **discrepancy**, stop, preserve `$AUDIT_ORIG_DIR` and
`$AUDIT_EXPORT_DIR` (and keep confidential note-status reports offline under
restricted `0700`/`0600` custody), follow
[incident-response.md](incident-response.md), and do not publish keys, seeds,
linked note reports, or exploit details in public channels.

Remove temporary working copies (`$AUDIT_WORK_DIR`), temporary note copies from
`$NOTES_DIR`, and temporary confidential status reports from
`$NOTE_STATUS_DIR` (and any earlier `$AUDIT_META_DIR/note-status-*` directories)
when finished (retaining only what is required under restricted offline custody
if an incident investigation is opened).
