# Adversarial Review Process and Audit Records Specification v1

**Status:** Implemented on branch `ss/assurance-reviews-v1`, branched from `superstructure/manifests` at `9c1c48b00`. Not yet merged to `superstructure/manifests` or `main`. Sections 2–4 are normative; Section 5 snapshots the initial backfill (5 declared manifests, 5 historical records, 32 passing tests, 0 of 23 components assured).
**Version scope:** Base state is `postfiatl1v2` commit `9c1c48b00` (`superstructure/manifests`). All new checker functions, tests, `[assurance]` tables, and `audits/*.toml` files live on `ss/assurance-reviews-v1`; historical commits (`ebcb8e88d`, `8d0a9e304`, `4766076e8`, `d022ed67b`, `333360464`, `1d955f995`, `0bfbc15c5`, `5bcbf38ab`, `ab9092b53`, `26a358ce9`) are verified in repository history.
**Component:** Repository-wide assurance process across `superstructure/`. Tooling belongs to `release-and-ops` (`superstructure/release-and-ops/component.toml`).
**Code:** `scripts/check-superstructure`, `scripts/test-check-superstructure.py`, `.github/workflows/superstructure.yml`, `superstructure/README.md`, `superstructure/<component>/component.toml`, `superstructure/<component>/audits/*.toml`.
**Lean model:** none. This specification defines review nomenclature, audit-record validation, and git-derived staleness, not a protocol state machine.
**Related:** `superstructure/README.md`, `docs/specs/navcoin-vault-v1.md`, `docs/specs/signatures-multischeme-v1.md`, `docs/release-process.md`.

## 1. What this spec does, and its limits

A component can show a passing Lean check while its zero-knowledge proof circuits have never been reviewed. `superstructure/orchard/component.toml` links `formal/lean/debug-shielded-pool`, which models three debug-pool functions in `crates/privacy/src/lib.rs`, not the 17 custom Halo2 `create_gate` definitions in `crates/privacy_orchard/src/`. Calling both "passed review" hides what was checked.

This specification defines four things:

1. **Assurance methods.** Seven named kinds of review, each stating what it establishes, what it cannot establish, and its minimum evidence.
2. **Audit records and lifecycle.** One TOML file per review under `superstructure/<component>/audits/`, how reviews open, close, and stay current across normal pull requests, and what public records must never contain.
3. **Required methods, staleness, and "assured".** How manifests declare required methods, how git derives staleness per method, and when a component counts as assured.
4. **Checker enforcement.** Which defects fail CI (`ERROR`), which report assurance gaps (`GAP`, gated globally via `--strict` or per `--component`), and where human review remains necessary.

One principle drives every rule: **a review label must name what was checked, at which commit, and at what evidence tier.** The summary count `N assured` never replaces the per-method breakdown. Both the checker and the map always show each required method, its reviewed commit, its evidence tier (for circuits), and its state.

### 1.1 Known limits

Limits `L1`–`L7` are cited by id in Sections 2–6:

| # | Limit | Consequence |
| --- | --- | --- |
| L1 | **Each method proves only its own tier.** | `model-proof` checks a hand-written Lean model, never Rust or proof circuits. In `constraint-soundness`, only `extracted-constraint-proof` proves universal soundness over extracted constraints (Section 3.2). |
| L2 | **The checker validates structure and git diffs, not honesty.** | `scripts/check-superstructure` cannot inspect `report` depth, prove `independent = true` is truthful, or confirm cryptographically that a reviewer re-read `reviewed_commit`. |
| L3 | **Mechanical scope checks stop at declared paths and literal `create_gate("...")` calls.** | `discover_circuit_gates` catches omitted literal Halo2 gates, not lookup arguments, copy constraints, macro-generated gates, or non-Halo2 circuits. Branch protection is still needed to enforce review before merge (O6). |
| L4 | **Local checks read `HEAD` files and merge ancestry only.** | Deleting an audit file or squash-merging a `failed` commit bypasses local checks. Unmerged `failed` commits emit a warning; preventing record deletion or silent squash-merges requires `CODEOWNERS` on `superstructure/*/audits/`. |
| L5 | **Code staleness tracks `[code].paths`, not `[code].keywords`.** | Cross-component files matched only by `[code].keywords` (such as `crates/execution/src/market_policy.rs` for `navcoin`) trigger staleness only when named in `[scope].paths`. |
| L6 | **Mechanical policy floors cover `core = true` and Halo2 `create_gate(...)` only.** | `validate_assurance_table` rejects (`ERROR`) any `core = true` manifest omitting `spec-fact-check` and any Halo2 circuit manifest omitting `constraint-soundness`. Classifying consensus/funds `code-review` and non-Halo2 circuits requires second-reader review (O3). |
| L7 | **CI starts non-strict, and public text is not exploit-scanned.** | `.github/workflows/superstructure.yml` fetches full history (`fetch-depth: 0`) and runs all 32 tests, but runs `check-superstructure` without `--strict` until components are ratcheted in with `--strict --component <id>` (O6). Withheld open counts still expose unfixed defects; hold live-chain issues off this public repository until patched. |

### 1.2 Out of scope

- Running Lean (`scripts/check-lean-formal-proofs`), live replay (`scripts/release-replay-check`), or spec prose scoring.
- Private security trackers and embargoed reports held outside this public repository.
- GitHub branch-protection rules, `CODEOWNERS` configuration, and merge queues.

## 2. Normative rules

Operational details for methods, staleness scopes, and record lifecycle live in Sections 3 and 4.

| # | Rule | Automated gate | Human check |
| --- | --- | --- | --- |
| R1 | **Seven named methods.** Every audit record and `[assurance].required` entry uses a v1 method id (Section 3.1) with no duplicates. | `ERROR` | none |
| R2 | **No substitution.** One method never satisfies another. `model-proof` never satisfies `constraint-soundness`, `code-review`, or `replay`. | `GAP` | none |
| R3 | **Method-specific fields.** Records carry the extra fields required for their method in Section 4.1. | `ERROR` | `report` substance and `model_boundary` (L2) |
| R4 | **Honest proof is not circuit soundness.** A `constraint-soundness` record must cover every circuit file in `[scope].paths`, list every gate definition in `[scope].gates` (qualifying shared names as `<rel_path>::<gate_name>`), name its `evidence_kind` tier, and link a per-gate `report` on `passed`. Passing output always prints `evidence_kind`. | `ERROR` / `GAP` | lookups, copy constraints, macros, non-Halo2 circuits (L1, L3) |
| R5 | **Record path and naming.** Each review is one file at `superstructure/<component>/audits/<YYYY-MM-DD>-<method>-<slug>.toml`, matching `date`, `method`, and folder name `component`. | `ERROR` | none |
| R6 | **Honest metadata.** Required keys must be valid; unknown hashes, timestamps, or backfilled reviewers are `"not recorded"`, never invented. `reviewer = "not recorded"` forces `reviewer_kind = "not recorded"` and `independent = false`. | `ERROR` | none |
| R7 | **Independence.** `independent = true` applies only when the reviewer did not author the artifact; same-model review in another session sets `independent = false`. Non-independent or unrecorded reviewers never satisfy `spec-fact-check`, `code-review`, `constraint-soundness`, or `external-audit`. | `ERROR` / `GAP` / `warning` | truthfulness of `independent = true` (L2) |
| R8 | **Severities and closing commits.** Finding counts are non-negative integers (booleans rejected) for `blocker`, `should-fix`, and `nit` under `[findings.open]` and `[findings.closed]`. Any closed count > 0 requires a hex commit id in `closed_by`. | `ERROR` | none |
| R9 | **Result consistency.** `result` is `passed`, `open`, or `failed`. `passed` requires zero open `blocker` and `should-fix`; `open` requires at least one open finding. A `passed` record whose `reviewed_commit` is absent from a non-empty `closed_by` emits a `warning` and stays anchored at `reviewed_commit`. | `ERROR` / `warning` | confirming re-read of `reviewed_commit` (L2) |
| R10 | **No exploit instructions; withheld records cannot pass.** Public records must never explain how to exploit an unfixed weakness. `detail = "withheld"` carries counts only, omits `report` and `notes`, and forbids `result = "passed"`. | `ERROR` | prose scan for exploit mechanics (L7) |
| R11 | **Per-method git staleness.** Staleness is never stored in TOML and always diffs `HEAD` against `reviewed_commit` over the method's scope (Section 3.3). Exit `0` is fresh, `1` is stale, and any other exit code fails closed as `unverified`. | `GAP` | keyword-matched files (L5) |
| R12 | **Required methods and policy floors.** Manifests declare `[assurance] required = [...]` (`core = true` needs `spec-fact-check`; circuits need `constraint-soundness`; consensus/funds logic needs `code-review`). Dropping `spec-fact-check` on a `core = true` manifest or `constraint-soundness` on a Halo2 manifest is an `ERROR`. Missing `[assurance]` uses those defaults and emits a `GAP` and `warning`. | `ERROR` / `GAP` / `warning` | consensus/funds `code-review` and non-Halo2 circuits (L6) |
| R13 | **Assured, incremental `code-review`, and non-masking.** A component is **assured** when `required` is non-empty and every required method has zero `open` records, no newer blocking `failed` record in `HEAD`, and fresh independent coverage: `[spec].path` for `spec-fact-check`, every gate and circuit file for `constraint-soundness`, and one full `[code].paths` baseline plus a fresh per-PR `code-review` for every file changed since that baseline (Section 3.3). | `GAP` / `warning` | squash-merge check and file retention (L4); pre-merge gate (L3) |
| R14 | **CLI contract and incremental strict mode.** `scripts/check-superstructure` exits `1` on any `ERROR` (always) or any `GAP` under `--strict`, and `0` otherwise. Repeatable `--component <id>` scopes `--strict` to those components while checking all manifests for `ERROR`s. Output prints one `assurance` summary line per component (with `evidence_kind` on passed `constraint-soundness`) and emits structured JSON under `--json` (`components`, `with_spec`, `with_proof`, `assured`, `proof_not_applicable`, `assurance`, `errors`, `gaps`, `warnings`, `unclaimed_source_folders`). | CLI contract | none |

### 2.1 Rule-to-evidence table

All checker functions live in `scripts/check-superstructure`. All 32 automated tests live in `scripts/test-check-superstructure.py` (under 3s wall time in isolated temporary git repos) and run on every PR in `.github/workflows/superstructure.yml`.

| Rule | Checker function(s) | Automated test(s) |
| --- | --- | --- |
| R1 | `validate_assurance_table`, `validate_audit_record` (`ASSURANCE_METHODS`) | `test_unknown_method_in_assurance_required_is_error`, `test_rejects_bad_filename_bad_commit_bad_counts_and_inconsistent_result` |
| R2 | `evaluate_component_assurance` | `test_model_proof_does_not_satisfy_constraint_soundness` |
| R3 | `validate_audit_record` (method branches) | `test_constraint_soundness_and_model_proof_extra_fields`, `test_replay_and_external_audit_required_fields`, `test_model_proof_does_not_satisfy_constraint_soundness` |
| R4 | `validate_audit_record`, `discover_circuit_gates`, `missing_circuit_gates`, `evaluate_component_assurance` | `test_constraint_soundness_and_model_proof_extra_fields`, `test_halo2_create_gate_requires_constraint_soundness_and_full_gate_coverage`, `test_withheld_record_cannot_pass` |
| R5 | `validate_audit_record` (`AUDIT_FILE_RE`, `is_valid_date`) | `test_rejects_bad_filename_bad_commit_bad_counts_and_inconsistent_result` |
| R6 | `validate_audit_record` (`HEX_COMMIT_RE`, `SHA256_RE`, `is_valid_utc_ts`) | `test_rejects_bad_filename_bad_commit_bad_counts_and_inconsistent_result`, `test_unrecorded_reviewer_cannot_be_independent` |
| R7 | `validate_audit_record`, `evaluate_component_assurance` (`INDEPENDENT_REQUIRED_METHODS`) | `test_unrecorded_reviewer_cannot_be_independent`, `test_non_independent_pass_does_not_satisfy_required_method`, `test_constraint_soundness_requires_independent_reviewer` |
| R8 | `validate_audit_record` (`is_nonneg_int`, `SEVERITIES`, `closed_by`) | `test_rejects_bad_filename_bad_commit_bad_counts_and_inconsistent_result`, `test_closed_record_passes_fresh_when_reviewed_commit_matches_closing_commit` |
| R9 | `validate_audit_record` (`result`, `closed_by`) | `test_result_count_consistency_rules`, `test_valid_passed_record_marks_component_assured`, `test_closed_record_passes_fresh_when_reviewed_commit_matches_closing_commit`, `test_closed_by_never_advances_staleness_past_reviewed_commit` |
| R10 | `validate_audit_record` (`detail == "withheld"`) | `test_withheld_record_forbids_report_and_notes`, `test_withheld_record_cannot_pass` |
| R11 | `check_record_stale`, `git_changed_files`, `git_path_unchanged`, `evaluate_component_assurance` | `test_stale_record_detected_after_scope_file_changes`, `test_closed_record_passes_fresh_when_reviewed_commit_matches_closing_commit`, `test_closed_by_never_advances_staleness_past_reviewed_commit`, `test_code_change_makes_spec_fact_check_and_code_review_stale`, `test_new_circuit_file_makes_constraint_soundness_stale`, `test_unrelated_ui_edit_does_not_stale_halo2_constraint_soundness`, `test_unverified_staleness_fails_closed_and_spec_scope_mismatch_is_gap` |
| R12 | `discover_circuit_gates`, `default_required_methods`, `validate_assurance_table`, `evaluate_component_assurance` | `test_missing_assurance_table_uses_default_rule_and_warns`, `test_non_core_missing_assurance_table_is_gap_not_silent`, `test_unknown_method_in_assurance_required_is_error`, `test_core_component_cannot_drop_spec_fact_check_in_assurance_required`, `test_halo2_create_gate_requires_constraint_soundness_and_full_gate_coverage` |
| R13 | `evaluate_component_assurance`, `scope_covers_path`, `is_commit_in_head`, `record_sort_key` | `test_valid_passed_record_marks_component_assured`, `test_newer_pass_cannot_mask_older_open_record`, `test_failed_abandoned_pr_does_not_revoke_fresh_pass`, `test_failed_review_on_merged_commit_blocks_assurance`, `test_non_independent_pass_does_not_satisfy_required_method`, `test_constraint_soundness_requires_independent_reviewer`, `test_narrow_code_review_cannot_mark_component_assured`, `test_baseline_plus_incremental_pr_code_review_keeps_component_assured`, `test_halo2_create_gate_requires_constraint_soundness_and_full_gate_coverage`, `test_same_day_finished_timestamp_ordering`, `test_open_record_closed_later_sorts_by_finished_date`, `test_unverified_staleness_fails_closed_and_spec_scope_mismatch_is_gap` |
| R14 | `main`, `parse_component_filters` | `test_cli_exit_codes_summary_line_and_json_shape`, `test_strict_component_filter_gates_single_component_incrementally` |

## 3. Vocabulary

### 3.1 Assurance methods

| Method id | Map label | What it establishes | What it cannot establish | Minimum evidence (Section 4.1) |
| --- | --- | --- | --- | --- |
| `spec-fact-check` | Spec checked against the code | Every checkable claim in the spec matches the source at `reviewed_commit`, checked by an independent reader. | That the code is bug-free, that omitted edge cases are safe, or that proof circuits are sound. | Independent recorded reviewer, `[scope].paths` covering `[spec].path`, finding counts, `closed_by` when closed. |
| `code-review` | Change reviewed by a second reader | Code in `[scope].paths` was read adversarially against stated questions by an independent reader. | Exhaustive proof over all inputs, consensus replay equivalence, or circuit soundness. | Independent recorded reviewer, `[scope].paths`, finding counts, `closed_by` when closed. |
| `model-proof` | Proof about a model | A machine-checked Lean 4 package proves stated theorems about a hand-written model with zero `sorry` and standard axioms only. | That Rust, Solidity, or JavaScript code matches the model, or that any proof circuit is sound. | `[scope].functions`, `model_boundary`, and `lean_package` containing `lean-check.toml`. |
| `constraint-soundness` | Circuit constraints checked | Targets the property that every satisfying witness implies the intended statement; actual strength is bounded by `evidence_kind` (Section 3.2), always shown beside `passed`. | An honest proof passing proves nothing. None of the three tiers covers host code, trusted setup, or hardness assumptions (L1). | Independent recorded reviewer, `[scope].gates` covering all gate definitions, `[scope].paths` covering all circuit files, `evidence_kind`, and per-gate `report` on `passed`. |
| `dishonest-input-test` | Hostile inputs tested | Negative, boundary, and fuzz tests exercise malformed or adversarial inputs on a consensus or admission path and confirm refusal without panic or corruption. | Safety outside tested input classes or soundness of proof circuits. | `[scope].paths` of tested paths/harnesses and `report` naming tests or commands on `passed`. |
| `replay` | Live chain replayed | A candidate build re-executes the live chain from block height 1 against a signed snapshot and matches every state root and receipt list. | Safety of code paths never hit in archived blocks, future activation-gated rules, or circuit soundness. | `[replay]` table (`chain`, `from_height = 1`, `blocks > 0`, `snapshot_exported`, `tool`) and `[scope].paths`. |
| `external-audit` | Outside audit | A named external party reviewed the declared scope and published a report. | Properties outside the report's scope or code changed after `reviewed_commit`. | Independent `reviewer_kind = "person"`, `[scope].paths`, finding counts, `closed_by` when closed, and published `report` on `passed`. |

### 3.2 Why `model-proof` never substitutes for `constraint-soundness` (Orchard)

A Lean `model-proof` checks a hand-written state machine; it never inspects a Halo2 polynomial constraint system. A circuit can pass every honest proof test while still accepting a forged witness if an advice cell is unconstrained. Orchard shows the gap directly:

| Property | Orchard's `model-proof` (`formal/lean/debug-shielded-pool`) | Orchard's `constraint-soundness` (`crates/privacy_orchard/src/`) |
| --- | --- | --- |
| Code covered | 3 functions in `crates/privacy/src/lib.rs` (`mint_debug_note_with_creator_for_chain`, `spend_debug_note_for_chain`, `migrate_debug_note`), gated to local/test/devnet chain ids at `crates/proofs/src/lib.rs:186-199`. | 17 `create_gate` definitions across 3 files: 6 in `asset_orchard_circuit.rs`, 1 in `asset_orchard_sinsemilla.rs:106` (`asset-orchard message piece from assigned subpieces`), and 10 in `asset_orchard_legacy_circuits.rs` (the 6 shared names plus 4 Poseidon gates). |
| Per-file gate rule | none (no Halo2 gates are modelled). | Because 6 names appear in both `asset_orchard_circuit.rs` and `asset_orchard_legacy_circuits.rs`, `missing_circuit_gates` rejects bare names for those 6 and requires all 12 definitions qualified as `<rel_path>::<gate_name>`, plus the 5 unique names (17 definitions total). |
| Status at `9c1c48b00` | Lean kernel check passes in CI (debug pool only). | **Never reviewed.** No `constraint-soundness` record exists. |

Every `constraint-soundness` record declares at least one `evidence_kind` tier, and passing output always prints it (`passed@<commit> [<tier>]` in the checker; `passed on <date> at <commit> (<tier>)` on the map):

- `dishonest-witness-test`: mutation tests altering witness cells and verifying refusal by `MockProver` or the verifier. Finite coverage; cannot rule out untested multi-cell witnesses.
- `under-constraint-analyzer`: an automated static or symbolic under-constraint analyzer run. Covers only the analyzer's supported constraint model.
- `extracted-constraint-proof`: a machine-checked soundness proof over a constraint system extracted directly from the circuit code. The only tier proving universal soundness for the extracted constraints.

### 3.3 Per-method staleness, incremental `code-review`, and severities

Staleness diffs `HEAD` against `reviewed_commit` over the files that can actually invalidate that method:

| Method | Paths diffed against `HEAD` | How assurance survives a normal code PR |
| --- | --- | --- |
| `code-review` | Baseline `[code].paths` plus per-PR `[scope].paths` | Requires one independent full-scope baseline covering `[code].paths`. For every file changed since that baseline (`git diff --name-only <baseline> HEAD -- <code.paths>`), an independent per-PR `code-review` fresh at `HEAD` keeps `code-review` passing without re-reviewing unchanged files. |
| `constraint-soundness` | `[scope].paths` + Halo2 circuit directories (or `[code].paths` if no literal `create_gate`) | Edits outside the circuit directories (for example UI or proxy JS) do not stale the circuit proof. Editing or adding any file in a circuit directory immediately stales it. |
| `spec-fact-check` | `[scope].paths` + `[code].paths` | Any change to the spec or component code stales `spec-fact-check` until an independent reader confirms the spec still matches `HEAD`. |
| `model-proof` | `[scope].paths` + `lean_package` | Only edits to the Lean package or declared scope stale the model proof. |
| `dishonest-input-test`, `replay`, `external-audit` | `[scope].paths` | Only edits to the reviewed scope paths stale the record. |

For example, when a PR adds `crates/demo/fix.rs` after a full-scope baseline at `c1`, `code-review` reports `stale since c1 (1 unreviewed file)` until an independent per-PR record covers `crates/demo/fix.rs` at `HEAD`, restoring `passed@c2 (baseline c1)` (`test_baseline_plus_incremental_pr_code_review_keeps_component_assured`); editing an unrelated UI file leaves Halo2 `constraint-soundness` fresh (`test_unrelated_ui_edit_does_not_stale_halo2_constraint_soundness`).

Ordering and blocking: records for a method sort newest-first by completion date (`finished[:10]` when recorded, else `date`), then `finished`, `date`, filename. Any `open` record blocks the method. A `failed` record newer than the latest pass blocks the method if `git merge-base --is-ancestor <reviewed_commit> HEAD` is true or unverifiable (`failed@<commit> (commit in HEAD)`), until superseded by a newer `passed` record that itself satisfies R7 independence, scope coverage, and R11 freshness; an unmerged `failed` record emits a warning (L4) without revoking an earlier fresh pass.

Finding severities: **`blocker`** (invalidates a safety, accounting, privacy, or factual guarantee; blocks `passed`), **`should-fix`** (real gap or defect; blocks `passed`), **`nit`** (minor wording or style; may remain open on `passed`). Reported unmet states: `never reviewed`, `open: N findings`, `not independent`, `scope omits <spec>`, `scope omits N code path(s)`, `scope.gates omits N discovered gate(s)`, `scope.paths omits N circuit file(s)`, `stale since <commit>`, `staleness unverified`, `failed@<commit>`.

## 4. Audit record format and lifecycle

Location: `superstructure/<component>/audits/<YYYY-MM-DD>-<method>-<slug>.toml` (v1 schema; breaking changes require a new spec version). Each component declares its required methods in `superstructure/<component>/component.toml`:

```toml
[assurance]
required = ["spec-fact-check", "code-review", "constraint-soundness"]
```

### 4.1 Field reference

| Key | Required | Format and constraints |
| --- | --- | --- |
| `component`, `method`, `date` | always | Must match folder name, one of the 7 v1 methods, and filename `<YYYY-MM-DD>-<method>-<slug>.toml`. |
| `title` | always | Non-empty short description. |
| `reviewed_commit` | always | Lowercase hex commit id (`^[0-9a-f]{7,40}$`). Always the git staleness baseline. |
| `reviewer`, `reviewer_kind` | always | Handle or model id with `"person"` or `"model"`; or both `"not recorded"`. `external-audit` requires `"person"`. |
| `independent` | always | Boolean; `false` required if `reviewer == "not recorded"`. Optional `independence_note` explains why when `false`. |
| `brief_sha256` | always | 64 lowercase hex chars of LF-normalized UTF-8 reviewer instructions, or `"not recorded"`. |
| `started`, `finished` | always | UTC `YYYY-MM-DDTHH:MM:SSZ` (`finished >= started` when both set), or `"not recorded"`. |
| `result` | always | `"passed"`, `"open"`, or `"failed"`. |
| `closed_by` | always | List of hex commit ids; non-empty whenever closed findings > 0. Never advances staleness past `reviewed_commit`. |
| `report` | conditional | Existing repo path or `http(s)://` URL. Required on `passed` for `constraint-soundness`, `dishonest-input-test`, `external-audit`. Forbidden when `detail = "withheld"`. |
| `detail`, `notes` | optional | `detail` is `"public"` (default) or `"withheld"`. `"withheld"` forbids `result = "passed"`, `report`, and `notes`. |
| `model_boundary`, `lean_package` | `model-proof` | Non-empty boundary statement (code and circuits outside model); path to directory containing `lean-check.toml`. |
| `evidence_kind` | `constraint-soundness` | Non-empty unique subset of `dishonest-witness-test`, `under-constraint-analyzer`, `extracted-constraint-proof`. |
| `[replay]` | `replay` | `chain` (non-empty), `from_height = 1`, `blocks` (int > 0), `snapshot_exported` (UTC), `tool` (non-empty). |
| `[scope].paths` | always | Non-empty list of repo paths. Add `[scope].gates` for `constraint-soundness` and `[scope].functions` for `model-proof`. |
| `[findings.open]`, `[findings.closed]` | always | Exact keys `blocker`, `should-fix`, `nit` (non-negative integers). |

### 4.2 How to file a review and record lifecycle

**Quickstart (filing a new review):**
1. Pick the method id from Section 3.1 and create `superstructure/<component>/audits/<YYYY-MM-DD>-<method>-<slug>.toml`.
2. Fill in `reviewed_commit`, `[scope].paths`, your `reviewer` id, `independent`, UTC timestamps (or `"not recorded"`), and `[findings.open]` / `[findings.closed]`.
3. Set `result = "open"` if any finding is open (adding `detail = "withheld"` and omitting `report`/`notes` for undisclosed security issues), or `result = "passed"` if zero `blocker` and `should-fix` findings remain.
4. Run `python3 scripts/check-superstructure` before pushing.

**State transitions:** Audit files are edited in place only to close or retire an `open` review. Once `passed` or `failed`, a record is frozen; later reviews create new files.

- **Closing (`open` → `passed`).** After closing commit(s) land, the independent reviewer re-reads the full scope at the closing commit (and for a `withheld` security review, waits until the fix is merged and active on any affected live network). Update `reviewed_commit` to that verified closing commit, move counts to `[findings.closed]`, list closing commit(s) in `closed_by`, set `result = "passed"`, remove `detail = "withheld"`, attach `report` if needed, and set `finished`. Keep `date` and filename unchanged. On pre-process backfills where no post-fix re-read was logged, leave `reviewed_commit` at the pre-fix commit (R9 warns; R11 fails closed as stale).
- **Withdrawing or rejecting (`open` → `failed`).** Set `result = "failed"` and keep unresolved counts in `[findings.open]`. Merged `failed` commits block assurance until superseded; unmerged `failed` commits emit a warning (L4).
- **Resolving a non-independent `open` review.** Close or retire it in place with `independent = false` so it stops blocking R13 without satisfying R7; a separate independent reviewer then files a new `independent = true` record at the fixed commit.

### 4.3 Prohibited content

This repository is public. An audit record must **never** describe how an unfixed weakness can be used to take value, mint unbacked value, forge a proof, or break privacy. Keep unfixed security reviews `detail = "withheld"` and `result = "open"` with counts only — or hold them outside the public repository if open blocker counts would expose a live chain (L7).

### 4.4 Real examples from the repository

Historical backfill (`superstructure/signatures/audits/2026-12-02-spec-fact-check-pr-480.toml`). The review checked `333360464` and findings closed in `1d955f995` before post-fix re-reads were logged, so `reviewed_commit` stays at `333360464`; R9 warns and R11 fails closed as stale until re-verified (O5):

```toml
component = "signatures"
method = "spec-fact-check"
date = "2026-12-02"
title = "Fact-check of docs/specs/signatures-multischeme-v1.md (PR #480)"
reviewed_commit = "333360464"
reviewer = "claude-fable-5-2"
reviewer_kind = "model"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["1d955f995"]
report = "https://github.com/postfiatorg/postfiatl1v2/pull/480"

[scope]
paths = ["docs/specs/signatures-multischeme-v1.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 4
should-fix = 10
nit = 8
```

Withheld open record (`superstructure/orchard/audits/2026-12-02-spec-fact-check-pr-483.toml`, zero warnings):

```toml
component = "orchard"
method = "spec-fact-check"
date = "2026-12-02"
title = "Fact-check of docs/specs/orchard-private-payments-v1.md (PR #483)"
reviewed_commit = "26a358ce9"
reviewer = "gemini-4-neon (xhigh)"
reviewer_kind = "model"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "open"
closed_by = []
detail = "withheld"

[scope]
paths = ["docs/specs/orchard-private-payments-v1.md"]

[findings.open]
blocker = 5
should-fix = 5
nit = 8

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
```

## 5. Point-in-time backfill snapshot (base `9c1c48b00`)

This section is an informative snapshot of branch `ss/assurance-reviews-v1`, separate from the normative rules above. Running `python3 scripts/check-superstructure` exits `0` (zero `ERROR`s; `--strict` exits `1`) and prints these lines for the five declared manifests:

```text
23 components, 23 with a spec, 20 with a proof, 0 assured
assurance  dex: 0/1 required passed (code-review=never reviewed); records=0 open=0 closed=0
assurance  navcoin: 0/2 required passed (spec-fact-check=stale since ebcb8e88d, code-review=never reviewed); records=1 open=0 closed=9
assurance  orchard: 0/3 required passed (spec-fact-check=open: 18 findings, code-review=open: 7 findings, constraint-soundness=never reviewed); records=2 open=25 closed=0
assurance  signatures: 0/2 required passed (spec-fact-check=stale since 333360464, code-review=never reviewed); records=2 open=0 closed=22
assurance  wallet: 0/2 required passed (spec-fact-check=never reviewed, code-review=never reviewed); records=0 open=0 closed=0
```

The other 18 manifests omit `[assurance]` (15 `core = true` default to `["spec-fact-check"]`; 3 `core = false` — `identity`, `pft-token-bridge`, `shielded-funding` — default to `[]` with a missing-table `GAP`).

| Component | Required | Backfilled records | Reported state and why |
| --- | --- | --- | --- |
| `signatures` | `spec-fact-check`, `code-review` | `2026-12-02-spec-fact-check-pr-480.toml` (`passed`, `333360464`, 4 blockers, 10 should-fix, 8 nits closed by `1d955f995`); `2026-12-02-replay-pr-481.toml` (`passed`, `0bfbc15c5`, 2,259 blocks of `postfiat-wan-devnet-2` from height 1, snapshot `2026-12-02T20:20:33Z`, `reviewer = "not recorded"`) | `spec-fact-check` fails closed as `stale since 333360464` (no post-fix re-read logged); `replay` does not substitute for `code-review` (R2). |
| `navcoin` | `spec-fact-check`, `code-review` | `2026-12-02-spec-fact-check-pr-465.toml` (`passed`, `ebcb8e88d`, 1 blocker, 8 should-fix closed by `8d0a9e304`) | Fails closed as `stale since ebcb8e88d` (`8d0a9e304`, `4766076e8`, `d022ed67b` edited the spec); `code-review` is `never reviewed`. |
| `orchard` | `spec-fact-check`, `code-review`, `constraint-soundness` | `2026-12-02-code-review-pr-482.toml` (`open`, `ab9092b53`, `gemini-4-neon (xhigh)`, `independent = false`, 2 blockers, 4 should-fix, 1 nit open); `2026-12-02-spec-fact-check-pr-483.toml` (`open`, `26a358ce9`, `gemini-4-neon (xhigh)`, `independent = true`, `detail = "withheld"`, 5 blockers, 5 should-fix, 8 nits open) | Both PR reviews remain `open` (25 findings); PR #482 is non-independent (same model authored the change in another session); no `constraint-soundness` record exists and `formal/lean/debug-shielded-pool` cannot substitute (R2). |
| `dex`, `wallet` | `dex`: `code-review`; `wallet`: `spec-fact-check`, `code-review` | none | All required methods are `never reviewed`. |

## 6. Open items

Component `owner` fields are empty across all 23 manifests at `9c1c48b00`, so these items have no assigned owner yet.

| # | Item | Severity | Exit criterion |
| --- | --- | --- | --- |
| O1 | **Orchard proof circuits have never passed `constraint-soundness`.** None of the 17 `create_gate` definitions in `crates/privacy_orchard/src/` have a per-gate cell report or adversarial check. | high | An independent `constraint-soundness` record covering all 17 definitions (qualifying the 6 shared names across current and legacy files) and all 3 circuit files passes `scripts/check-superstructure`, with a second-reader-reviewed report. |
| O2 | **Orchard has 25 open findings across PR #482 and PR #483.** | high | Blockers and should-fix items close, PR #482 passes an independent `code-review`, and both records resolve per Section 4.2. |
| O3 | **18 of 23 manifests omit `[assurance] required`.** | medium | All 18 declare `[assurance] required = [...]` (zero missing-table warnings or `GAP`s), and an independent second reader confirms in PR review that every consensus, funds, and non-Halo2 circuit component includes `code-review` and `constraint-soundness`. |
| O4 | **The 23-manifest-PR reviews of 2 December 2026 are not backfilled.** PRs #435–#440 and #442–#458 (merged at `2026-12-02T12:00:52Z`–`53Z`) attribute reviews only to "a fresh read-only reviewer sub-agent", followed by `review-2` and `Addendum 4` commits, with no reviewer model/person id, independence record, or severity counts. Per R6, no record was fabricated. | medium | Attributable metadata is recovered or fresh independent `spec-fact-check` records replace them. |
| O5 | **Re-verify `signatures` (`1d955f995`) and `navcoin` (`d022ed67b`) specs.** Both pre-process backfills fail closed as stale. | low | An independent reader checks each current spec against the code and files a new passing `spec-fact-check` record, leaving the frozen backfill unchanged. |
| O6 | **Incremental strict CI gating, `CODEOWNERS`, and branch protection.** CI runs `check-superstructure` without `--strict` while 0 of 23 components are assured. Once a component clears its gaps and O3 check, CI can immediately gate it with `--strict --component <id>` (R14); under Section 3.3, later PRs stay green by adding an independent per-PR `code-review` record and re-confirming `spec-fact-check` whenever `[code].paths` or the spec changed, while `constraint-soundness` stays green unless a circuit directory changed. | medium | CI gates each assured component via `--strict --component <id>` (expanding to global `--strict` after all 23 clear O3), `CODEOWNERS` protects `superstructure/*/audits/` against silent deletion (L4), and branch protection requires independent PR review (L3). |
| O7 | **Backfill `model-proof` records for the 20 existing Lean packages.** | low | One passing `model-proof` record exists per active `[[proofs]]` package without substituting for `constraint-soundness`. |
| O8 | **`signatures` replay (`0bfbc15c5`) ran on `main` (PR #481, `5bcbf38ab`), not yet merged into `superstructure/manifests`.** | low | `superstructure/manifests` and `main` reconcile and replay freshness passes against the merged tip. |

## 7. How to check this spec

```bash
python3 scripts/check-superstructure                                                       # CI mode (exits 1 on ERROR)
python3 scripts/check-superstructure --strict                                              # strict mode (exits 1 on any GAP)
python3 scripts/check-superstructure --strict --component signatures --component navcoin   # incremental strict mode
python3 scripts/check-superstructure --json                                                # structured JSON output
python3 scripts/test-check-superstructure.py -v                                            # 32 unit tests (R1–R14)
```

## 8. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-12-01 | Component manifests (`superstructure/*/component.toml`) and `scripts/check-superstructure` introduced. | PR #429 |
| 2026-12-02 | Twenty-three manifest PRs (#435–#440, #442–#458), PR #465 (`navcoin`), and PR #480 (`signatures` spec) merged into `superstructure/manifests` (`9c1c48b00`). PR #481 (`signatures` replay, `5bcbf38ab`) merged into `main`. PR #482 and PR #483 (`orchard`) opened and reviewed. | `9c1c48b00`, `5bcbf38ab` |
| 2026-12-03 | This specification, audit-record schema and lifecycle, per-method git staleness, baseline-plus-PR `code-review` chain, per-file Halo2 `create_gate` coverage, `evidence_kind` tier display, `--strict --component`, 32 unit tests, five `[assurance]` declarations, and five backfilled records authored on `ss/assurance-reviews-v1`. | this document, v1 |
