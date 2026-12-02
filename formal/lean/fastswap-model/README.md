# FastSwapV1 Packet-P0: Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
FastSwapV1 Packet-P0 safety invariants from `crates/fastswap_model/src/lib.rs`
and `docs/specs/fastswap-v1-p0-model.md`.

Whereas `crates/fastswap_model` runs bounded explicit-state BFS for `n ∈ 4..=6`
up to `max_depth`, this Lean 4 package proves the core quorum arithmetic, BFT
quorum intersection, honest validator state invariants, and decision-QC
exclusivity for **arbitrary** committee size `n ≥ 4`.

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
`crates/fastswap_model/src/lib.rs` and `docs/specs/fastswap-v1-p0-model.md` (at
`superstructure/manifests` `bf29d01d7`). Nothing links the Lean model
mechanically to the Rust source: no code extraction, no generated code, and no
differential test.

**What this model omits:**

- Explicit-state BFS symmetry normalization (`normalize`), expiry timers,
  `CancelPrecommit` round numbers (`highest_precommit_round`, `decision_lock_round`),
  the `enforce_stale_qc_guard = false` counterexample mode, crash/restart,
  fencing, and committee-rotation drain checks.
- ML-DSA-65 signature verification, RPC/storage persistence, and
  `crates/execution/src/fastswap*.rs`.
- In `fastswap_no_conflicting_decision_qcs` and
  `fastswap_no_simultaneous_active_prepare_qcs`, vote authenticity (that an
  honest validator's vote in a QC came from its local state) is an explicit
  theorem hypothesis rather than derived from cryptographic signatures.

## Main proved theorems

### `FastSwapModel/Safety.lean`
- `fastswap_quorum_arithmetic`: for all `n ≥ 4`, `q > 2f`, `2q > n + f`, and
  `q ≤ n`.
- `fastswap_quorum_intersection_honest`: for any `n ≥ 4` and any Byzantine set
  of size `≤ f`, any two quorums of size `≥ q` intersect in at least one honest
  validator.
- `honestEmpty_safe`, `honestPrepare_preserves_safe`,
  `honestCommit_preserves_safe`, `honestApply_preserves_safe`: all honest
  validator transitions preserve tombstone irreversibility, cancel-implies-tombstone,
  active reservation binding, single-decision commit votes, and decision-lock
  consistency.
- `fastswap_no_conflicting_decision_qcs`: no swap can obtain both a `Confirm`
  decision QC and a `Cancel` decision QC under up to `f` Byzantine validators.
- `fastswap_no_simultaneous_active_prepare_qcs`: no two distinct conflicting
  swaps can simultaneously hold active (non-terminal, non-tombstoned) prepare
  quorums under up to `f` Byzantine validators.
