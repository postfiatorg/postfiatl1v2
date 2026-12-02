# Orchard / Debug Shielded Pool Note Accounting: Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of shielded
note minting, nullifier double-spend prevention, value conservation across
spends (with and without change notes), and turnstile migration uniqueness from
`crates/privacy/src/lib.rs`.

Run it with Lean 4.20.0:

```bash
cd formal/lean/orchard-pool
lake build --wfail
lake exe orchard_pool_check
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
`crates/privacy/src/lib.rs` (at `superstructure/manifests` `bf29d01d7`). Nothing
links the Lean model mechanically to the Rust source: no code extraction, no
generated code, and no differential test.

**What this model omits:**

- Halo2 / Orchard zk-SNARK circuits (`crates/privacy_orchard/src/asset_orchard_circuit.rs`),
  Sinsemilla note commitments, Poseidon/Pallas curve arithmetic, note
  encryption, and zeroization (`crates/privacy_orchard/`).
- SHA3-384 `note_id`, `nullifier`, `mint_id`, and `spend_id` hashing (modeled
  by monotonically increasing `Nat` note IDs).
- Chain-domain debug-proof gates (`debug_proofs_enabled_for_chain`), string
  validation (`validate_owner`, `validate_asset_id`), per-asset balance
  bucketing (`unspentBalance` sums values across all `assetId`s globally), and
  `u64` position overflow.

## Main proved theorems

### `OrchardPool/Notes.lean`
- `empty_pool_wf`: the empty pool satisfies `PoolState.WellFormed`.
- `mintNote_preserves_wf_and_adds_value`: minting a positive-value note
  preserves `WellFormed` and increases `unspentBalance` by exactly `value`.
- `spendNote_preserves_wf_and_conserves_value`: spending an unspent note
  (with or without a change note) preserves `WellFormed`, nullifies the spent
  note ID, and strictly conserves `unspentBalance`.
- `spendNote_rejects_double_spend`: once a note is spent, an immediate
  re-spend of the same note ID on the post-state `st'` is rejected.
- `migrateNote_rejects_duplicate`: once a note is migrated, its `noteId` is
  nullified so an immediate re-migration (to any `targetPool`) or spend of the
  same note ID on the post-state `st'` is rejected.
