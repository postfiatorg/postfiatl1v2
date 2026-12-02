# Validator Signer Guard: Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
persist-before-sign consensus round guard in
`crates/node/src/validator_signer_guard.rs`.

Run it with Lean 4.20.0:

```bash
cd formal/lean/validator-signer-guard
lake build --wfail
lake exe validator_signer_guard_check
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
`crates/node/src/validator_signer_guard.rs` (at `superstructure/manifests`
`bf29d01d7`). Nothing links the Lean model mechanically to the Rust source:
no code extraction, no generated code, and no differential test.

**What this model omits:**

- Cross-phase regression checks (`refuse_cross_phase_regression`), `lanes.wal`
  (FastPay and FastSwap lane guards), and `--import-consensus-marks` /
  `--lower-marks`.
- Unix socket IPC, file/directory ownership and `0700` permission checks
  (`checked_directory`, `owned_private`), atomic file write/fsync, and file locks.
- `GuardState.top` approximates Rust's `(floor - 1, u64::MAX)` floor with
  `(floor - 1, 0)` (heights at or above `floor` are unaffected).
- Check order when both fail simultaneously: Rust `SignerGuard::reserve` checks
  `validator_signer_domain_refused` before `validator_signer_state_unavailable`
  (poisoned state), whereas `checkConsensus` checks `st.poisoned` first; both
  refuse the request without mutating state.
- ML-DSA-65 signing, `decode_slot` payload decoding, `family_id` hashing,
  systemd units, and the 2-of-3 release manifest verifier.

## Main proved theorems

### `ValidatorSignerGuard/Guard.lean`
- `guard_rejects_when_poisoned`: once persistence fails (`poisoned = true`),
  every subsequent consensus request is refused.
- `guard_rejects_wrong_domain`: requests for any other `(chainId, genesisHash)`
  are refused.
- `guard_rejects_below_min_height`: requests below the operator `minHeight`
  floor are refused.
- `guard_rejects_regression`: requests strictly below a family's recorded
  `(height, view)` round are refused.
- `guard_no_double_sign`: once `(family, height, view, digest1)` is recorded,
  any request at the same `(family, height, view)` with `digest2 ≠ digest1` is
  refused with `"validator_signer_double_sign"`.
- `guard_idempotent_same_message`: re-signing the exact same `(family, height,
  view, digest)` succeeds without mutating state.
- `allowance_at_bounded`: refilling the allowance never exceeds
  `ALLOWANCE_CAP * 1000`.
- `guard_allowed_preserves_valid_and_bounds_advance`: every allowed step
  preserves unique family keys, `families.length ≤ 512` (no history eviction),
  bounded allowance, records the new mark, and bounds the round advance cost
  by `ALLOWANCE_CAP` (`28,800` steps).
