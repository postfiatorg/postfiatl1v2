# Identity Flag Pipeline Policy: Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
identity flag decision rule, two-owner byte-convergent replay admissibility,
`SHADOW_ONLY` invariant, and incumbent protection specified in
`docs/specs/identity-flag-pipeline-spec-20261023.md`.

Run it with Lean 4.20.0:

```bash
cd formal/lean/identity-flags
lake build --wfail
lake exe identity_flags_check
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

**It is a model of the specification, not verification of pipeline code.**
Every definition was written by hand from
`docs/specs/identity-flag-pipeline-spec-20261023.md` (at
`superstructure/manifests` `bf29d01d7`). Nothing links the Lean model
mechanically to Python/Rust code: no code extraction, no generated code, and no
differential test.

**What this model omits / simplifies:**

- Collapses the spec's 4-run replay (2 distinct owners × 2 runs each plus
  request SHA-256 equality, §5) into two `Option String` fields
  (`primaryBytes`, `secondaryBytes`) and models round-/batch-voiding failures
  (<4 runs outage, stale/changed pins, or a padding-slot divergence in this
  operator's batch) as a single `roundVoided : Bool` (whereas the spec's
  reporting flag `replay_unreliable` is set round-wide even when a single
  scoring-slot divergence invalidates only that operator).
- Omits per-slot admissibility checks (`finish_reason == "stop"`,
  `validator_id`/`packet_sha256` echo, `cited_fields`, `reason_codes`), the 8
  admissibility classes (§7), batch-level padding grouping (§5), stale-pin
  detection (§9), and the binding-mode promotion-record gate (§8).
- Model inference, prompt text/hashes, packet extraction, SHA-256 manifest
  hashing, JSON schema formatting (`flags.json`), and `subscorer_v3.py`
  `score_identity` / four-consecutive-clean-round computation.

## Main proved theorems

### `IdentityFlags/Policy.lean`
- `flag_requires_admissible_model_and_strict_profile_failure`: publishing
  `identity_flag = flag` requires a present packet, non-voided round/batch,
  non-empty byte-identical primary/secondary owner outputs, `M = flag`, and
  `D = true`.
- `missing_packet_never_flags`, `voided_round_never_flags`,
  `divergent_replay_never_flags`: fail-closed guarantee that any missing,
  voided, or divergent evidence yields `clear`.
- `strict_profile_met_never_flags` and `verified_domain_interim_never_flags`:
  any operator meeting the strict profile (including verified domain with
  interim v3 identity sub-score 80) always receives `clear`.
- `shadow_only_never_holds`: in `SHADOW_ONLY` mode, no candidate is ever held.
- `incumbent_never_held`: incumbents are never held even if flagged in binding
  mode.
