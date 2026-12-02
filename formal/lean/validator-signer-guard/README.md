# Validator Signer Guard: Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
consensus signing anti-equivocation, round-floor, bounded family table
(`MAX_FAMILIES = 512`), and refillable advance-allowance
(`ALLOWANCE_STEPS_PER_SECOND = 8`, `ALLOWANCE_CAP = 28800`) rules in
`crates/node/src/validator_signer_guard.rs` (`SignerGuard::reserve` consensus
path only).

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

**What this model omits / simplifies:**

- **Non-consensus early `Ok(())` contexts:** In Rust, `SignerGuard::reserve`
  returns `Ok(())` *before* any consensus guard or poison check for
  `TRANSPORT_AUTH_CONTEXT`, `TASKNODE_VALIDATOR_BINDING_CONTEXT`, and
  `BLOCK_ATTENDANCE_SIGNATURE_CONTEXT`
  (`crates/node/src/validator_signer_guard.rs:710-742`). Only the consensus
  signing path is modelled here.
- **Cross-phase regression & transferability of "succeeds" theorems:** Rust
  runs `refuse_cross_phase_regression` (`validator_signer_guard.rs:766`) before
  the same-slot idempotency branch (`:774-778`). Because the Lean model omits
  cross-phase regression, the model allows a superset of what Rust allows:
  **refusal, anti-equivocation, and advance-bound theorems carry over to Rust,
  whereas `guard_idempotent_same_message` (a "succeeds" theorem) does NOT carry
  over unconditionally to Rust.**
- **Restart, crash recovery, and poison reset:** Persistence restarts, crash
  recovery, and poison-flag resets (`validator_signer_guard.rs:591`), as well
  as `lanes.wal` (FastPay and FastSwap lane guards) and
  `--import-consensus-marks` / `--lower-marks`, are not modelled.
- **Allowance field representation:** In Rust, `allowance` is an `Option<Allowance>`
  initialized on first consensus use; in Lean it is a non-optional `Allowance`.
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
- `allowance_at_bounded`: refilling the allowance never exceeds
  `ALLOWANCE_CAP * 1000`.
- `guard_allowed_preserves_valid_and_bounds_advance`: every allowed step
  preserves unique family keys, `families.length ≤ 512` (and preserves every
  other family's mark unchanged — no history eviction), bounded allowance,
  records the new mark, and bounds the round advance cost by `ALLOWANCE_CAP`
  (`28,800` steps).
- `guardStep_mark_mono` and `guardReachable_mark_mono`: across any single
  allowed step and any `GuardReachable` sequence of allowed steps, every
  recorded family mark either advances strictly in `(height, view)` or remains
  at the exact same `(height, view, messageDigest)`.
- `guard_no_double_sign_reachable`: trace-level anti-equivocation — once
  `(family, height, view, d1)` is allowed, over **any reachable sequence** of
  allowed requests, no request for `(family, height, view)` with `d2 ≠ d1` can
  ever be allowed.

## Guard checks

One-step unfoldings of guard checks in `ValidatorSignerGuard/Guard.lean`:
- `guard_rejects_when_poisoned`, `guard_rejects_wrong_domain`,
  `guard_rejects_below_min_height`, `guard_rejects_regression`,
  `guard_no_double_sign` (single-step refusal with `"validator_signer_double_sign"`).
- `guard_idempotent_same_message`: model-only same-slot idempotency (does NOT
  carry over to Rust where `refuse_cross_phase_regression` runs first).
