# Debug Shielded Pool Note Accounting: Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
**debug shielded pool only** (`mint_debug_note_with_creator_for_chain`,
`spend_debug_note_for_chain`, and `migrate_debug_note` in
`crates/privacy/src/lib.rs`, gated to local/test/devnet chain IDs at
`crates/proofs/src/lib.rs:186-199`). **No Orchard pool accounting
(`OrchardPoolState`, `crates/types/src/shielded_bridge_governance.rs:346`),
Orchard nullifier set, Orchard value balance, or Halo2/Orchard circuit
(`crates/privacy_orchard`) is modelled here.**

Run it with Lean 4.20.0:

```bash
cd formal/lean/debug-shielded-pool
lake build --wfail
lake exe debug_shielded_pool_check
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

**It is a model of the debug pool, not the code and not Orchard.** Every
definition was written by hand from `crates/privacy/src/lib.rs` (at
`superstructure/manifests` `bf29d01d7`). Nothing links the Lean model
mechanically to the Rust source: no code extraction, no generated code, and no
differential test.

**What this model omits / simplifies:**

- **All Orchard pool state and circuits:** `OrchardPoolState`
  (`crates/types/src/shielded_bridge_governance.rs:346`), Orchard nullifiers,
  Orchard value balance, Halo2 / Orchard zk-SNARK circuits
  (`crates/privacy_orchard/src/asset_orchard_circuit.rs`), Sinsemilla note
  commitments, Poseidon/Pallas curve arithmetic, note encryption, and
  zeroization.
- **Rust mint turnstile-event ordering:** Rust `mint_debug_note_with_creator_for_chain`
  records a bootstrap-deposit turnstile event (`record_turnstile_event`) after
  `state.notes.push(note.clone())` and can return an error after mutating
  `state.notes` (`crates/privacy/src/lib.rs:164-176`); the Lean model omits
  turnstile-event errors.
- **Migration semantics:** `migrate_debug_note` prevents duplicate migration
  because it nullifies the note (`state.nullifiers.push(nullifier)` at
  `crates/privacy/src/lib.rs:347`); migrating a note also drops `unspentBalance`
  by the migrated note's value (proved in
  `migrateNote_preserves_wf_and_drops_value`).
- SHA3-384 `note_id`, `nullifier`, `mint_id`, and `spend_id` hashing (modeled
  by monotonically increasing `Nat` note IDs).
- Chain-domain debug-proof gates (`debug_proofs_enabled_for_chain` at
  `crates/proofs/src/lib.rs:186-199`), string validation (`validate_owner`,
  `validate_asset_id`), per-asset balance bucketing (`unspentBalance` sums
  values across all `assetId`s globally), and `u64` position overflow.

## Main proved theorems

### `DebugShieldedPool/Notes.lean`
- `empty_pool_wf`: the empty pool satisfies `PoolState.WellFormed`.
- `mintNote_preserves_wf_and_adds_value`: minting a positive-value debug note
  preserves `WellFormed` and increases `unspentBalance` by exactly `value`.
- `spendNote_preserves_wf_and_conserves_value`: spending an unspent debug note
  (with or without a change note) preserves `WellFormed`, nullifies the spent
  note ID, and strictly conserves `unspentBalance`.
- `migrateNote_preserves_wf_and_drops_value`: migrating an unspent debug note
  preserves `WellFormed`, nullifies the migrated note ID, and decreases
  `unspentBalance` by the migrated note's value.
- `step_preserves_wf` and `reachable_preserves_wf`: `WellFormed` is closed over
  all three transitions (`mint`, `spend`, `migrate`) and every `Reachable` state.
- `step_nullifiers_mono` and `reachable_nullifiers_mono`: `nullifiers` is
  monotonically growing across every `Step` and `Reachable` trace.
- `spendNote_rejects_reuse_reachable` and `migrateNote_rejects_reuse_reachable`:
  once a note is spent or migrated, **every reachable state** rejects any
  subsequent spend or migration of that note ID (because migration nullifies
  the note).

## Guard checks

- None (all public theorems are preservation, value-accounting, monotonicity, or
  reachability theorems).
