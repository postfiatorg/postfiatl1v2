# FastSwapV1 Packet-P0: Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
FastSwapV1 Packet-P0 safety properties from `crates/fastswap_model/src/lib.rs`
(including the `honest_can_prepare` consumed-input guard from
`postfiatorg/postfiatl1v2#461`) and `docs/specs/fastswap-v1-p0-model.md`.

While `crates/fastswap_model` runs bounded explicit-state BFS for `n ∈ 4..=6`
(where `ConflictingObjectConsumed` takes 24 steps at `n = 4` and 36 steps at
`n = 6`), this Lean 4 package proves the quorum arithmetic, BFT quorum
intersection, honest-validator local safety invariants, `EffectsWithoutConfirm`,
`ConflictingDecisionCertificates`, and `ConflictingObjectConsumed` (no two
conflicting swaps can both gather an `effects_qc`) over arbitrary reachable
executions and **arbitrary** committee size `n ≥ 4`. It does **not** model
rotation drain, crash/restart, expiry timers, or `crates/execution` (see
omissions below).

Run it with Lean 4.20.0:

```bash
cd formal/lean/fastswap-model
lake build --wfail
lake exe fastswap_model_check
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
`crates/fastswap_model/src/lib.rs` (incorporating the `honest_can_prepare`
consumed-input guard from `postfiatorg/postfiatl1v2#461`) and
`docs/specs/fastswap-v1-p0-model.md` (at `superstructure/manifests`
`bf29d01d7`). Nothing links the Lean model mechanically to the Rust source: no
code extraction, no generated code, and no differential test.

**What this model omits:**

- `honestCommit` drops the Rust guards for `local.terminal[swap] == 0`,
  `!local.tombstone[swap]`, round numbers (`highest_precommit_round`,
  `decision_lock_round`), and `cancel_precommit_qc` presence
  (`crates/fastswap_model/src/lib.rs:454-466`); omitting preconditions strictly
  widens the honest transition relation (while `SystemStep.honestCommitConfirm`
  retains the `lockQc` precondition), so safety theorems proved over
  `HonestReachable` and `SystemReachable` still hold under the stricter Rust
  guards.
- `RotatedWithUndrainedState`, explicit-state BFS symmetry normalization
  (`normalize`), expiry timers, `CancelPrecommit` round numbers, the
  `enforce_stale_qc_guard = false` counterexample mode, crash/restart, fencing,
  and committee-rotation drain checks.
- ML-DSA-65 signature verification, RPC/storage persistence, and
  `crates/execution/src/fastswap*.rs`.
- In `fastswap_no_conflicting_decision_qcs` and
  `fastswap_no_simultaneous_active_prepare_qcs`, vote authenticity is an
  explicit hypothesis; in `SystemReachable` (`fastswap_effects_requires_confirm`,
  `fastswap_reachable_no_conflicting_decision_qcs`,
  `fastswap_no_conflicting_effects_qcs`), honest vote authenticity is derived
  inductively from `SystemStep` (with Byzantine validators permitted to cast
  arbitrary unguarded votes), abstracting away cryptographic signatures.

## Main proved theorems

### `FastSwapModel/Safety.lean`
- `fastswap_quorum_arithmetic`: for all `n ≥ 4`, `q > 2f`, `2q > n + f`, and
  `q ≤ n`.
- `fastswap_quorum_intersection_honest`: for any duplicate-free committee
  `univ` of size `n ≥ 4` and any Byzantine set of size `≤ f`, any two
  duplicate-free quorums `q1, q2 ⊆ univ` of size `≥ q` intersect in at least
  one honest validator.
- `honestEmpty_safe`, `honestPrepare_preserves_safe`,
  `honestCommit_preserves_safe`, `honestApply_preserves_safe`, and
  `honestReachable_safe`: every state reachable via `HonestReachable` preserves
  tombstone irreversibility, cancel-implies-tombstone, active reservation
  binding, single-decision commit votes, decision-lock consistency, and
  confirmed-swap tracking for the `#461` prepare guard.
- `systemReachable_inv`: inductive global invariant over `SystemReachable`
  (honest prepare with `#461` guard, honest commit/apply, arbitrary Byzantine
  votes, and lock/decision/effects QC formation).
- `fastswap_effects_requires_confirm` (`EffectsWithoutConfirm`): over all
  reachable system states (`n ≥ 4`, unbounded depth), no swap can gather an
  `effects_qc` without a `confirm_decision_qc`.
- `fastswap_reachable_no_conflicting_decision_qcs`
  (`ConflictingDecisionCertificates`): over all reachable system states
  (`n ≥ 4`, unbounded depth), no swap can obtain both a `confirm_decision_qc`
  and a `cancel_decision_qc`.
- `fastswap_no_conflicting_effects_qcs` (`ConflictingObjectConsumed`): with the
  `#461` consumed-input guard in `honestPrepare`, over all reachable system
  states (`n ≥ 4`, unbounded depth), no two distinct conflicting swaps
  `s1 ≠ s2` can both gather an `effects_qc`.
- `fastswap_no_conflicting_decision_qcs` and
  `fastswap_no_simultaneous_active_prepare_qcs`: direct quorum-level theorems
  over `HonestReachable` validator states.

## Guard checks

- None (all listed public theorems are arithmetic, quorum-intersection,
  inductive preservation/reachability, or system-level safety theorems).
