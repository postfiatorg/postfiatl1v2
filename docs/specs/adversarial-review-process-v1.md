# Adversarial Review Process and Audit Records Specification v1

**Status:** Implemented on branch `ss/assurance-reviews-v1`, synced with `superstructure/manifests` at `558be763f`. Not yet merged to `superstructure/manifests` or `main`. Sections 2–4 are normative; Section 5 snapshots the initial backfill (5 declared manifests, 7 historical records, 43 passing tests, 0 of 23 components assured).
**Version scope:** Base state is `postfiatl1v2` commit `558be763f` (`superstructure/manifests`). All new checker code, tests, `[assurance]` tables, and `audits/*.toml` files live on `ss/assurance-reviews-v1`. Historical commits referenced in records and history are: `superstructure/manifests` ancestors `ebcb8e88d`, `8d0a9e304`, `4766076e8`, `d022ed67b`, `33c552d24`, `4585ca45c`, `c18af5593`, `333360464`, `1d955f995`, `9c1c48b00`, `558be763f`; `main` ancestors `5bcbf38ab`, `3ce49ad0a`, `39fcd3794`; and pre-squash PR heads on remote branches `0bfbc15c5` (`sig/scheme-registry`), `e4acbce5c` (`fix/orchard-ingress-binding`), and `8afc70903` (`fix/governance-amendment-replay`).
**Component:** Repository-wide assurance process across `superstructure/`. Tooling belongs to `release-and-ops` (`superstructure/release-and-ops/component.toml`).
**Code:** `scripts/check-superstructure`, `scripts/test-check-superstructure.py`, `.github/workflows/superstructure.yml`, `superstructure/README.md`, `superstructure/<component>/component.toml`, `superstructure/<component>/audits/*.toml`.
**Lean model:** none. This specification defines review nomenclature, audit-record validation, and git-derived staleness, not a protocol state machine.
**Related:** `superstructure/README.md`, `docs/specs/navcoin-vault-v1.md`, `docs/specs/signatures-multischeme-v1.md`, `docs/release-process.md`.

## 1. Purpose, key terms, and limits

A component can show a passing Lean model check while its zero-knowledge proof circuits require a separate check. A hand-written state-machine model does not inspect polynomial circuit constraints. Calling both "passed review" hides what was checked.

This specification defines four things:

1. **Assurance methods.** Seven named kinds of review, each stating what it establishes, what it cannot establish, and its minimum evidence.
2. **Audit records and lifecycle.** One TOML file per review under `superstructure/<component>/audits/`, how reviews open, close, and stay current across normal pull requests, and what public records must never contain.
3. **Required methods, staleness, and `assured`.** How manifests declare required methods, how git derives staleness per method, and when a component counts as assured.
4. **Checker enforcement.** Which defects fail CI, which report gaps, and where human review remains necessary.

One principle drives every rule: **a review label must name what was checked, at which commit, and at what evidence tier.** The summary count `N assured` never replaces the per-method breakdown. Whenever a record exists for a required method, the checker always prints its `reviewed_commit`, its `evidence_kind` tier (for passed circuits), and its state.

**Key terms (defined here before use):**

- **SuperStructure (the map):** the component map of Post Fiat inside Task Node that reads `superstructure/` manifests and audit records. UI rendering lives outside this repository (Section 1.2).
- **Assurance method:** one of the seven v1 review types (`spec-fact-check`, `code-review`, `model-proof`, `constraint-soundness`, `dishonest-input-test`, `replay`, `external-audit`), defined in Section 3.1.
- **`reviewed_commit`:** the git commit that was reviewed and serves as the git staleness baseline.
- **`independent`:** `true` only when the reviewer did not author the reviewed artifact. Review by another session of the same model family that authored or co-authored the artifact sets `independent = false`.
- **`evidence_kind`:** the verification tier(s) of a `constraint-soundness` record (`dishonest-witness-test`, `under-constraint-analyzer`, or `extracted-constraint-proof`, Section 3.2).
- **`detail = "withheld"`:** a non-passing counts-only record that omits `report` and `notes` to avoid disclosing unfixed security issues (Section 4.3).
- **`ERROR`, `GAP`, `warning`:** checker diagnostics. `ERROR` always exits `1`; `GAP` exits `1` only under `--strict`; `warning` never fails CI.
- **`assured`:** a component with an explicit non-empty `[assurance].required` list where every required method has a current valid pass and no open record carries blocking findings (R13).
- **Unmerged `failed` commit:** a `failed` record whose `reviewed_commit` is not an ancestor of `HEAD` (for example an abandoned PR).

### 1.1 Known limits

Limits `L1`–`L7` are cited by id in Sections 2–6:

| # | Limit | Consequence |
| --- | --- | --- |
| L1 | **Each method proves only its own tier.** | `model-proof` checks a hand-written Lean model, never Rust or proof circuits. In `constraint-soundness`, only `extracted-constraint-proof` proves universal soundness over extracted constraints (Section 3.2). Multi-package `[[proofs]]` components are checked per record, not aggregated across packages. |
| L2 | **The checker validates structure and git diffs, not honesty.** | `scripts/check-superstructure` cannot inspect `report` depth, prove `independent = true` is truthful, or confirm cryptographically that a reviewer re-read `reviewed_commit`. |
| L3 | **Mechanical scope checks stop at declared paths and literal `create_gate("...")` calls.** | `discover_circuit_gates` catches omitted literal Halo2 gates, not lookup arguments, copy constraints, macro-generated gates, or non-Halo2 circuits. Branch protection is still needed to enforce review before merge (Section 6). |
| L4 | **Local checks read `HEAD` files and merge ancestry only.** | The checker cannot detect in-place edits to previously `passed` or `failed` audit files (the Section 4.2 freeze rule is operational, not mechanically enforced), deletion of an audit file, or squash-merging a `failed` commit. Unmerged `failed` commits emit a `warning`; enforcing immutability and retention requires `CODEOWNERS` and PR diff review on `superstructure/*/audits/`. |
| L5 | **Code staleness tracks `[code].paths`, not `[code].keywords`.** | Cross-component files matched only by `[code].keywords` (such as `crates/execution/src/market_policy.rs` for `navcoin`) trigger staleness only when named in `[scope].paths`. |
| L6 | **Mechanical policy floors cover `core = true` and Halo2 `create_gate(...)` only.** | `validate_assurance_table` rejects (`ERROR`) any `core = true` manifest omitting `spec-fact-check` and any Halo2 circuit manifest omitting `constraint-soundness`. Classifying consensus/funds `code-review` and non-Halo2 circuits requires second-reader review (Section 6). |
| L7 | **CI starts non-strict, and public text is not exploit-scanned.** | `.github/workflows/superstructure.yml` runs on every PR with `fetch-depth: 0` and runs all 43 tests, but runs `check-superstructure` without `--strict` until components are ratcheted in with `--strict --component <id>` (Section 6). Withheld open counts still expose unfixed defects; hold live-chain issues off this public repository until patched. |

### 1.2 Out of scope

- Running Lean (`scripts/check-lean-formal-proofs`), live replay (`scripts/release-replay-check`), or spec prose scoring.
- SuperStructure UI rendering inside Task Node (lives outside this repository).
- Private security trackers and embargoed reports held outside this public repository.
- GitHub branch-protection rules, `CODEOWNERS` configuration, and merge queues.

## 2. Normative rules

Operational details for methods, staleness scopes, and record lifecycle live in Sections 3 and 4.

| # | Rule | Automated gate | Human check |
| --- | --- | --- | --- |
| R1 | **Seven named methods.** Every audit record and `[assurance].required` entry uses a v1 method id (Section 3.1) with no duplicates. Unknown keys in `[assurance]` are refused. | `ERROR` | none |
| R2 | **No substitution.** One method never satisfies another. `model-proof` never satisfies `constraint-soundness`, `code-review`, or `replay`. | `GAP` | none |
| R3 | **Method-specific fields.** Records carry the extra fields required for their method in Section 4.1. Unknown keys at top level or inside `[scope]`, `[findings]`, or `[replay]` are refused. | `ERROR` | `report` substance and `model_boundary` (L2) |
| R4 | **Honest proof is not circuit soundness.** A `constraint-soundness` record must cover every Halo2 circuit file in `[scope].paths`, list every `create_gate` definition in `[scope].gates` (qualifying shared names as `<rel_path>::<gate_name>`), name its `evidence_kind` tier, and link a per-gate `report` on `passed`. Passing output always prints `evidence_kind`. | `ERROR` / `GAP` | lookups, copy constraints, macros, non-Halo2 circuits (L1, L3) |
| R5 | **Record path, naming, and uniqueness.** Each review is one file at `superstructure/<component>/audits/<YYYY-MM-DD>-<method>-<slug>.toml` (`<slug>` matching `[a-z0-9][a-z0-9-]*`), matching `date`, `method`, and folder name `component`. Non-`.toml` files, subdirectories inside `audits/`, and duplicate records with identical metadata under two slugs are refused. | `ERROR` | none |
| R6 | **Honest, validated metadata.** Required keys must be valid; unknown hashes, timestamps, closed counts, or backfilled reviewers are `"not recorded"`, never invented. `reviewer = "not recorded"` forces `reviewer_kind = "not recorded"` and `independent = false`. Leading/trailing whitespace on `reviewer`, `reviewer_kind`, or `report` is refused. Future dates (> UTC today + 1 day) and future timestamps (> UTC now + 5 minutes) are refused. Every `[scope].paths` entry must be a clean repo-relative path without globs (`*`, `?`, `[`) or `..`, and must exist at `reviewed_commit` in git (`git cat-file -e`). | `ERROR` / `warning` | none |
| R7 | **Independence.** `independent = true` applies only when the reviewer did not author or co-author the artifact; another session of the same model family sets `independent = false`. Non-independent or unrecorded reviewers never satisfy `spec-fact-check`, `code-review`, `constraint-soundness`, or `external-audit`. | `ERROR` / `GAP` / `warning` | truthfulness of `independent = true` (L2) |
| R8 | **Severities and closing commits.** `[findings.open]` counts are non-negative integers (booleans rejected) for exact keys `blocker`, `should-fix`, and `nit`. `[findings.closed]` accepts non-negative integers or `"not recorded"`. Any numeric closed count > 0 requires `closed_by`. Every `closed_by` commit must exist in local git (`ERROR` in full repos; `warning` in shallow clones). | `ERROR` / `warning` | none |
| R9 | **Result consistency.** `result` is `passed`, `open`, or `failed`. `passed` requires zero open `blocker` and `should-fix`; `open` requires at least one open finding. A `passed` record whose resolved `reviewed_commit` is absent from a non-empty `closed_by` emits a `warning` and stays anchored at `reviewed_commit`. | `ERROR` / `warning` | confirming re-read of `reviewed_commit` (L2) |
| R10 | **No exploit instructions; withheld records cannot pass.** Public records must never explain how to exploit an unfixed weakness. `detail = "withheld"` carries counts only, refuses `report` or `notes` (including empty strings), and forbids `result = "passed"`. | `ERROR` | prose scan for exploit mechanics (L7) |
| R11 | **Per-method git staleness.** Storing `stale` in TOML is an `ERROR`. Staleness always diffs `HEAD` against `reviewed_commit` over the method's scope (Section 3.3). Exit `0` is fresh, `1` is stale, and any other exit code fails closed as `unverified`. | `ERROR` / `GAP` | keyword-matched files (L5) |
| R12 | **Required methods and policy floors.** Manifests declare `[assurance] required = [...]` (`core = true` needs `spec-fact-check`; circuits need `constraint-soundness`; consensus/funds logic needs `code-review`). Dropping `spec-fact-check` on a `core = true` manifest or `constraint-soundness` on a Halo2 manifest is an `ERROR`. Missing `[assurance]` uses those defaults, emits a missing-table `GAP` and `warning` on every undeclared component, and prevents `assured = true`. | `ERROR` / `GAP` / `warning` | consensus/funds `code-review` and non-Halo2 circuits (L6) |
| R13 | **Assured, incremental `code-review`, and non-masking.** A component is **assured** when `[assurance]` is explicitly declared with non-empty `required`, every required method has zero `open` records, no newer blocking `failed` record in `HEAD`, and fresh independent coverage (`[spec].path` for `spec-fact-check`; every gate and circuit file for `constraint-soundness`; non-empty `[code].paths` with one full baseline plus a fresh per-PR `code-review` for every file changed since that baseline), and no `open` record on any non-required method has `blocker > 0` or `should-fix > 0` (Section 3.3). | `GAP` / `warning` | freeze rule, squash-merge check, file retention (L4); pre-merge gate (L3) |
| R14 | **CLI contract and incremental strict mode.** `scripts/check-superstructure` exits `1` on any `ERROR` (always) or any `GAP` under `--strict`, and `0` otherwise. Unknown CLI arguments and unknown `--component` ids are `ERROR`s. Repeatable `--component <id>` (or `--component=<id>`) scopes `--strict` to those components while checking all manifests for `ERROR`s. Output prints one `assurance` line per component (showing `reviewed_commit` for every state with a record and `evidence_kind` on passed `constraint-soundness`) and emits structured JSON under `--json` with exact keys `components`, `with_spec`, `with_proof`, `assured`, `proof_not_applicable`, `assurance`, `errors`, `gaps`, `warnings`, `unclaimed_source_folders`. | CLI contract | none |

### 2.1 Rule-to-evidence table

All checker functions live in `scripts/check-superstructure`. All 43 automated tests live in `scripts/test-check-superstructure.py` (isolated temporary git repos) and run on every PR in `.github/workflows/superstructure.yml`.

| Rule | Checker function(s) | Automated test(s) |
| --- | --- | --- |
| R1 | `validate_assurance_table`, `validate_audit_record` (`ASSURANCE_METHODS`) | `test_unknown_method_in_assurance_required_is_error`, `test_rejects_bad_filename_bad_commit_bad_counts_and_inconsistent_result`, `test_rejects_stored_stale_and_unknown_keys`, `test_untested_method_and_directory_branches` |
| R2 | `evaluate_component_assurance` | `test_model_proof_does_not_satisfy_constraint_soundness` |
| R3 | `validate_audit_record` (`BASE_AUDIT_KEYS`, `METHOD_EXTRA_TOP_KEYS`, `METHOD_SCOPE_KEYS`, `REPLAY_KEYS`, `FINDINGS_KEYS`) | `test_constraint_soundness_and_model_proof_extra_fields`, `test_replay_and_external_audit_required_fields`, `test_model_proof_does_not_satisfy_constraint_soundness`, `test_rejects_stored_stale_and_unknown_keys`, `test_untested_method_and_directory_branches` |
| R4 | `validate_audit_record`, `discover_circuit_gates`, `missing_circuit_gates`, `evaluate_component_assurance` | `test_constraint_soundness_and_model_proof_extra_fields`, `test_halo2_create_gate_requires_constraint_soundness_and_full_gate_coverage`, `test_withheld_record_cannot_pass`, `test_untested_method_and_directory_branches` |
| R5 | `validate_audit_record`, `main` (`AUDIT_FILE_RE`, `parse_date`, duplicate check) | `test_rejects_bad_filename_bad_commit_bad_counts_and_inconsistent_result`, `test_input_hygiene_duplicates_closed_by_sha_notes_whitespace_globs_cli_flags`, `test_untested_method_and_directory_branches` |
| R6 | `validate_audit_record`, `normalize_repo_path`, `git_path_exists_at_commit`, `is_valid_http_url`, `parse_date`, `parse_utc_ts` | `test_rejects_bad_filename_bad_commit_bad_counts_and_inconsistent_result`, `test_unrecorded_reviewer_cannot_be_independent`, `test_scope_paths_must_exist_at_reviewed_commit_and_reject_globs`, `test_future_dates_and_timestamps_rejected_and_cannot_mask_failed`, `test_input_hygiene_duplicates_closed_by_sha_notes_whitespace_globs_cli_flags` |
| R7 | `validate_audit_record`, `evaluate_component_assurance` (`INDEPENDENT_REQUIRED_METHODS`) | `test_unrecorded_reviewer_cannot_be_independent`, `test_non_independent_pass_does_not_satisfy_required_method`, `test_constraint_soundness_requires_independent_reviewer`, `test_code_review_unverified_and_newer_non_independent_symmetry` |
| R8 | `validate_audit_record`, `resolve_commit` (`is_nonneg_int`, `SEVERITIES`) | `test_rejects_bad_filename_bad_commit_bad_counts_and_inconsistent_result`, `test_closed_record_passes_fresh_when_reviewed_commit_matches_closing_commit`, `test_closed_findings_not_recorded_and_bool_severity_validation`, `test_input_hygiene_duplicates_closed_by_sha_notes_whitespace_globs_cli_flags` |
| R9 | `validate_audit_record`, `resolve_commit` | `test_result_count_consistency_rules`, `test_valid_passed_record_marks_component_assured`, `test_closed_record_passes_fresh_when_reviewed_commit_matches_closing_commit`, `test_closed_by_never_advances_staleness_past_reviewed_commit`, `test_input_hygiene_duplicates_closed_by_sha_notes_whitespace_globs_cli_flags` |
| R10 | `validate_audit_record` (`detail == "withheld"`) | `test_withheld_record_forbids_report_and_notes`, `test_withheld_record_cannot_pass` |
| R11 | `validate_audit_record`, `check_record_stale`, `git_changed_files`, `git_path_unchanged`, `evaluate_component_assurance` | `test_rejects_stored_stale_and_unknown_keys`, `test_stale_record_detected_after_scope_file_changes`, `test_closed_record_passes_fresh_when_reviewed_commit_matches_closing_commit`, `test_closed_by_never_advances_staleness_past_reviewed_commit`, `test_code_change_makes_spec_fact_check_and_code_review_stale`, `test_new_circuit_file_makes_constraint_soundness_stale`, `test_unrelated_ui_edit_does_not_stale_halo2_constraint_soundness`, `test_unverified_staleness_fails_closed_and_spec_scope_mismatch_is_gap`, `test_code_review_unverified_and_newer_non_independent_symmetry`, `test_untested_method_and_directory_branches` |
| R12 | `discover_circuit_gates`, `default_required_methods`, `validate_assurance_table`, `evaluate_component_assurance` | `test_missing_assurance_table_uses_default_rule_and_warns`, `test_non_core_missing_assurance_table_is_gap_not_silent`, `test_core_missing_assurance_table_emits_gap_even_with_passing_default`, `test_unknown_method_in_assurance_required_is_error`, `test_core_component_cannot_drop_spec_fact_check_in_assurance_required`, `test_halo2_create_gate_requires_constraint_soundness_and_full_gate_coverage` |
| R13 | `evaluate_component_assurance`, `scope_covers_path`, `is_commit_in_head`, `record_sort_key` | `test_valid_passed_record_marks_component_assured`, `test_newer_pass_cannot_mask_older_open_record`, `test_failed_abandoned_pr_does_not_revoke_fresh_pass`, `test_failed_review_on_merged_commit_blocks_assurance`, `test_non_independent_pass_does_not_satisfy_required_method`, `test_constraint_soundness_requires_independent_reviewer`, `test_narrow_code_review_cannot_mark_component_assured`, `test_empty_code_paths_cannot_be_assured_by_code_review`, `test_baseline_plus_incremental_pr_code_review_keeps_component_assured`, `test_halo2_create_gate_requires_constraint_soundness_and_full_gate_coverage`, `test_same_day_finished_timestamp_ordering`, `test_open_record_closed_later_sorts_by_finished_date`, `test_unverified_staleness_fails_closed_and_spec_scope_mismatch_is_gap`, `test_non_required_open_blocker_blocks_assurance` |
| R14 | `main`, `parse_cli_args`, `evaluate_component_assurance` | `test_cli_exit_codes_summary_line_and_json_shape`, `test_strict_component_filter_gates_single_component_incrementally`, `test_reviewed_commit_reported_for_open_and_scope_mismatch`, `test_input_hygiene_duplicates_closed_by_sha_notes_whitespace_globs_cli_flags` |

## 3. Methods, staleness, and states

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

### 3.2 Why `model-proof` never substitutes for `constraint-soundness`

A Lean `model-proof` checks a hand-written state machine; it never inspects a Halo2 polynomial constraint system. A circuit can pass every honest proof test while still accepting a forged witness if an advice cell is unconstrained.

**Synthetic example:** Suppose a component `example-zk` has a Lean model for its host state machine and two Halo2 circuit files under `[code].paths`:

- `crates/example_zk/src/circuit.rs` defines `create_gate("balance check", ...)` and `create_gate("nullifier binding", ...)`.
- `crates/example_zk/src/legacy.rs` also defines `create_gate("balance check", ...)`.

`discover_circuit_gates` walks every file or directory in `[code].paths` (skipping `tests/`, `target/`, `.git/`, `*_tests.rs`, and `test_*.rs`) and finds 3 literal `create_gate("...")` definitions. Because `"balance check"` appears in two files, `missing_circuit_gates` rejects a bare `"balance check"` entry and requires both definitions to be qualified as `"crates/example_zk/src/circuit.rs::balance check"` and `"crates/example_zk/src/legacy.rs::balance check"`, plus `"nullifier binding"` (bare or qualified). Passing `model-proof` never satisfies `constraint-soundness` (R2).

Every `constraint-soundness` record declares at least one `evidence_kind` tier, and passing checker output always prints it (`passed@<commit> [<tier>]`):

- `dishonest-witness-test`: mutation tests altering witness cells and verifying refusal by `MockProver` or the verifier. Finite coverage; cannot rule out untested multi-cell witnesses.
- `under-constraint-analyzer`: an automated static or symbolic under-constraint analyzer run. Covers only the analyzer's supported constraint model.
- `extracted-constraint-proof`: a machine-checked soundness proof over a constraint system extracted directly from the circuit code. The only tier proving universal soundness for the extracted constraints.

### 3.3 Per-method staleness, incremental `code-review`, and states

Staleness diffs `HEAD` against `reviewed_commit` over the files that can invalidate that method:

| Method | Paths diffed against `HEAD` | How assurance survives a normal code PR |
| --- | --- | --- |
| `code-review` | `[code].paths` from baseline; each changed file checked against per-PR `[scope].paths` | Requires non-empty `[code].paths` and one independent full-scope baseline covering `[code].paths`. For every file changed in `[code].paths` since that baseline (`git diff --name-only <baseline> HEAD -- <code.paths>`), an independent per-PR `code-review` fresh at `HEAD` (`git diff --quiet <pr_commit> HEAD -- <file>` exits `0`) keeps `code-review` passing without re-reviewing unchanged files. Per-PR paths outside `[code].paths` are not diffed for component assurance. |
| `constraint-soundness` | `[scope].paths` + Halo2 circuit directories (or `[code].paths` if no literal `create_gate`) | Edits outside the circuit directories (for example UI or proxy JS) do not stale the circuit proof. Editing or adding any file in a circuit directory immediately stales it. |
| `spec-fact-check` | `[scope].paths` + `[code].paths` | Any change to the spec or component code stales `spec-fact-check` until an independent reader confirms the spec still matches `HEAD`. |
| `model-proof` | `[scope].paths` + `lean_package` | Only edits to the Lean package or declared scope stale the model proof. |
| `dishonest-input-test`, `replay`, `external-audit` | `[scope].paths` | Only edits to the reviewed scope paths stale the record. |

For example, when a PR adds `crates/demo/fix.rs` after a full-scope baseline at `c1`, `code-review` reports `stale since c1 (1 unreviewed file)` until an independent per-PR record covers `crates/demo/fix.rs` at `HEAD`, restoring `passed@c2 (baseline c1)`; editing an unrelated UI file leaves Halo2 `constraint-soundness` fresh.

**Ordering, independence, and blocking:**

- Records for a method sort newest-first by completion date (`finished[:10]` when recorded, else `date`), then `finished`, `date`, filename.
- Any `open` record on a required method blocks that method. Any `open` record on a non-required method with `blocker > 0` or `should-fix > 0` also emits a `GAP` and blocks `assured`.
- A `failed` record blocks the method when `git merge-base --is-ancestor <reviewed_commit> HEAD` exits `0` (`commit in HEAD`) or exits outside `{0, 1}` (`commit history unverified`), until superseded by a newer valid `passed` record. For `code-review`, a blocking `failed` record invalidates earlier baselines, requiring a newer full-scope baseline. An unmerged `failed` record (exit `1`) emits a `warning` on any method (required or non-required) without revoking an earlier fresh pass (L4).
- For methods requiring independence (R7), only `passed` records with `independent = true` and a recorded reviewer are eligible to satisfy the method; a newer `independent = false` pass emits a `warning` without erasing an older fresh independent pass.

**Finding severities:** **`blocker`** (invalidates a safety, accounting, privacy, or factual guarantee; blocks `passed`), **`should-fix`** (real gap or defect; blocks `passed`), **`nit`** (minor wording or style; may remain open on `passed`).

**Exact checker `state` and `detail` strings:**

| State (`--json`) | Checker `detail` string |
| --- | --- |
| `passed` | `passed@<commit>`, `passed@<commit> (baseline <brc>)`, or `passed@<commit> [<tier>]` |
| `never reviewed` | `never reviewed` |
| `open` | `open@<commit>: <N> finding` / `open@<commit>: <N> findings` |
| `failed` | `failed@<commit>`, `failed@<commit> (commit in HEAD)`, or `failed@<commit> (commit history unverified)` |
| `not independent` | `not independent@<commit>` |
| `scope mismatch` | `no [code].paths@<commit>`, `scope omits <N> code path(s)@<commit>`, `scope omits <spec>@<commit>`, `scope.gates omits <N> discovered gate(s)@<commit>`, or `scope.paths omits <N> circuit file(s)@<commit>` |
| `stale` | `stale since <commit>` or `stale since <commit> (<N> unreviewed file[s])` |
| `unverified` | `staleness unverified (<commit>)` |

## 4. Audit record format and lifecycle

Location: `superstructure/<component>/audits/<YYYY-MM-DD>-<method>-<slug>.toml` (v1 schema; breaking changes require a new spec version; `<slug>` matches `[a-z0-9][a-z0-9-]*`; no subdirectories or non-`.toml` files inside `audits/`). Each component declares its required methods in `superstructure/<component>/component.toml`:

```toml
[assurance]
required = ["spec-fact-check", "code-review", "constraint-soundness"]
```

### 4.1 Field reference

Unknown keys in `[assurance]`, top-level audit records (including `stale`), `[scope]`, `[findings]`, or `[replay]` are `ERROR`s.

| Key | Required | Format and constraints |
| --- | --- | --- |
| `component`, `method`, `date` | always | Must match folder name, one of the 7 v1 methods, and filename `<YYYY-MM-DD>-<method>-<slug>.toml`. `date` must be a valid calendar date not > UTC today + 1 day. |
| `title` | always | Non-empty short description. |
| `reviewed_commit` | always | Lowercase hex commit id (`^[0-9a-f]{7,40}$`). Always the git staleness baseline. |
| `reviewer`, `reviewer_kind` | always | Handle or model id with `"person"` or `"model"`; or both `"not recorded"`. No leading/trailing whitespace. `external-audit` requires `"person"`. |
| `independent` | always | Boolean; `false` required if `reviewer == "not recorded"`. Optional `independence_note` (non-empty string when present) explains why when `false`. |
| `brief_sha256` | always | 64 lowercase hex chars of LF-normalized UTF-8 reviewer instructions, or `"not recorded"`. |
| `started`, `finished` | always | UTC `YYYY-MM-DDTHH:MM:SSZ` (not > UTC now + 5 min; `finished >= started` when both set), or `"not recorded"`. |
| `result` | always | `"passed"`, `"open"`, or `"failed"`. |
| `closed_by` | always | List of hex commit ids existing in local git; non-empty whenever numeric closed findings > 0. Never advances staleness past `reviewed_commit`. |
| `report` | conditional | Existing repo path (no globs/`..`) or valid `http(s)://` URL with host. Required on `passed` for `constraint-soundness`, `dishonest-input-test`, `external-audit`. Forbidden (even `""`) when `detail = "withheld"`. |
| `detail`, `notes` | optional | `detail` is `"public"` (default) or `"withheld"`. `"withheld"` forbids `result = "passed"`, `report`, and `notes` (even `""`). When `detail = "public"`, `notes` must be a non-empty string if present. |
| `model_boundary`, `lean_package` | `model-proof` | Non-empty boundary statement (code and circuits outside model); clean repo path to directory containing `lean-check.toml`. |
| `evidence_kind` | `constraint-soundness` | Non-empty unique subset of `dishonest-witness-test`, `under-constraint-analyzer`, `extracted-constraint-proof`. |
| `[replay]` | `replay` | `chain` (non-empty), `from_height = 1`, `blocks` (int > 0), `snapshot_exported` (UTC timestamp not in the future, or `"not recorded"`), `tool` (non-empty). |
| `[scope].paths` | always | Non-empty list of clean repo-relative paths (no globs/`..`), each existing at `reviewed_commit` in git. Add `[scope].gates` for `constraint-soundness` and `[scope].functions` for `model-proof`. |
| `[findings.open]`, `[findings.closed]` | always | Exact keys `blocker`, `should-fix`, `nit`. `[findings.open]` requires non-negative integers; `[findings.closed]` accepts non-negative integers or `"not recorded"`. |

### 4.2 How to file a review and record lifecycle

**Quickstart (filing a new review):**
1. Pick the method id from Section 3.1 and create `superstructure/<component>/audits/<YYYY-MM-DD>-<method>-<slug>.toml`.
2. Fill in `reviewed_commit`, `[scope].paths`, your `reviewer` id, `independent`, UTC timestamps (or `"not recorded"`), and `[findings.open]` / `[findings.closed]`.
3. Set `result = "open"` if any finding is open (adding `detail = "withheld"` and omitting `report`/`notes` for undisclosed security issues), or `result = "passed"` if zero `blocker` and `should-fix` findings remain.
4. Run `python3 scripts/check-superstructure` before pushing.

**State transitions (operational convention; not enforced across git history by the local checker, L4):** Audit files should be edited in place only to close or retire an `open` review. Once `passed` or `failed`, treat the record as frozen and create a new file for later reviews.

- **Closing (`open` → `passed`).** After closing commit(s) land, the independent reviewer re-reads the full scope at the closing commit (and for a `withheld` security review, waits until the fix is merged and active on any affected live network). Update `reviewed_commit` to that verified closing commit, move counts to `[findings.closed]`, list closing commit(s) in `closed_by`, set `result = "passed"`, remove `detail = "withheld"`, attach `report` if needed, and set `finished`. Keep `date` and filename unchanged. On pre-process backfills where no post-fix re-read was logged, leave `reviewed_commit` at the pre-fix commit (R9 warns; R11 fails closed as stale).
- **Withdrawing or rejecting (`open` → `failed`).** Set `result = "failed"` and keep unresolved counts in `[findings.open]`. Merged `failed` commits block assurance until superseded; unmerged `failed` commits emit a warning (L4).
- **Resolving a non-independent `open` review.** Close or retire it in place with `independent = false` so it stops blocking R13 without satisfying R7; a separate independent reviewer then files a new `independent = true` record at the fixed commit.

### 4.3 Prohibited content

This repository is public. An audit record must **never** describe how an unfixed weakness can be used to take value, mint unbacked value, forge a proof, or break privacy. Keep unfixed security reviews `detail = "withheld"` and `result = "open"` with counts only — or hold them outside the public repository if open blocker counts would expose a live chain (L7).

### 4.4 Examples

**Example 1 — Real historical backfill (`superstructure/signatures/audits/2026-12-02-spec-fact-check-pr-480.toml`).** The review checked `333360464` in another session of the same model family that co-authored the spec (`independent = false`), and findings closed in `1d955f995` before post-fix re-reads were logged. The checker warns on `independent = false` and on `reviewed_commit` absent from `closed_by`, and reports `not independent@333360464` (O3):

```toml
component = "signatures"
method = "spec-fact-check"
date = "2026-12-02"
title = "Fact-check of docs/specs/signatures-multischeme-v1.md (PR #480)"
reviewed_commit = "333360464"
reviewer = "claude-fable-5-2"
reviewer_kind = "model"
independent = false
independence_note = "Not independent: the same model family co-authored the reviewed spec in another session."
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

**Example 2 — Synthetic withheld open record (`superstructure/example-comp/audits/2026-12-01-spec-fact-check-pr-99999.toml`, fixture only).** Counts only; `report` and `notes` omitted; cannot pass while withheld (R10):

```toml
component = "example-comp"
method = "spec-fact-check"
date = "2026-12-01"
title = "Fact-check of docs/specs/example-comp-v1.md (synthetic PR #99999)"
reviewed_commit = "012345678"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "open"
closed_by = []
detail = "withheld"

[scope]
paths = ["docs/specs/example-comp-v1.md"]

[findings.open]
blocker = 1
should-fix = 2
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
```

## 5. Point-in-time backfill snapshot (base `558be763f`)

This section is an informative snapshot of branch `ss/assurance-reviews-v1`, separate from the normative rules above. Running `python3 scripts/check-superstructure` exits `0` (zero `ERROR`s; `--strict` exits `1`) and prints these lines for the five declared manifests plus `validator-service` (which carries backfilled PR #489 records):

```text
23 components, 23 with a spec, 20 with a proof, 0 assured
assurance  dex: 0/1 required passed (code-review=never reviewed); records=0 open=0 closed=0
assurance  navcoin: 0/2 required passed (spec-fact-check=not independent@ebcb8e88d, code-review=never reviewed); records=1 open=0 closed=not recorded
assurance  orchard: 0/3 required passed (spec-fact-check=never reviewed, code-review=scope omits 2 code path(s)@e4acbce5c, constraint-soundness=never reviewed); records=2 open=2 closed=not recorded
assurance  signatures: 0/2 required passed (spec-fact-check=not independent@333360464, code-review=never reviewed); records=2 open=0 closed=22
assurance  validator-service: 0/1 required passed [default] (spec-fact-check=never reviewed); records=2 open=3 closed=0
assurance  wallet: 0/2 required passed (spec-fact-check=never reviewed, code-review=never reviewed); records=0 open=0 closed=0
```

The other 18 manifests omit `[assurance]` (15 `core = true` default to `["spec-fact-check"]`; 3 `core = false` — `identity`, `pft-token-bridge`, `shielded-funding` — default to `[]`), and every undeclared component emits a missing-table `GAP` and `warning` (R12).

| Component | Required | Backfilled records | Reported state and why |
| --- | --- | --- | --- |
| `signatures` | `spec-fact-check`, `code-review` | `2026-12-02-spec-fact-check-pr-480.toml` (`passed`, `333360464`, `independent = false`, 4/10/8 closed by `1d955f995`); `2026-12-02-replay-pr-481.toml` (`passed`, `5bcbf38ab`, all 12 PR #481 files, 2,259 blocks of `postfiat-wan-devnet-2` from height 1, snapshot `2026-12-02T20:20:33Z`, `reviewer = "not recorded"`) | `spec-fact-check` reports `not independent@333360464` (same model family co-authored the spec; also stale after `1d955f995`); `replay` is stale on `main` after PR #482 (`3ce49ad0a`) and does not substitute for `code-review` (R2). |
| `navcoin` | `spec-fact-check`, `code-review` | `2026-12-02-spec-fact-check-pr-465.toml` (`passed`, `ebcb8e88d`, `independent = false`, `closed_by = ["8d0a9e304"]`, closed counts `"not recorded"`) | `spec-fact-check` reports `not independent@ebcb8e88d` (same model family co-authored the spec; also stale after `8d0a9e304`, `4766076e8`, `d022ed67b`); `code-review` is `never reviewed`. |
| `orchard` | `spec-fact-check`, `code-review`, `constraint-soundness` | `2026-12-03-code-review-pr-482.toml` (`passed`, `e4acbce5c`, `gemini-4-neon (xhigh)`, `independent = true`, 0 blocker, 0 should-fix, 2 notes, closed counts `"not recorded"`, merged as `3ce49ad0a`, 61 files); `2026-12-03-replay-pr-482.toml` (`passed`, `e4acbce5c`, 2,259 blocks of `postfiat-wan-devnet-2` from height 1) | `code-review` reports `scope omits 2 code path(s)@e4acbce5c` because PR #482's 61 files do not provide a full-scope baseline of `[code].paths`; other required methods report mechanically as shown above. |
| `validator-service` | `[default]` `spec-fact-check` | `2026-12-03-code-review-pr-489.toml` (`passed`, `8afc70903`, `reviewer = "not recorded"`, `independent = false`, 0 blocker, 0 should-fix, 3 notes, merged as `39fcd3794`, 6 files); `2026-12-03-replay-pr-489.toml` (`passed`, `8afc70903`, 2,259 blocks of `postfiat-wan-devnet-2` from height 1) | Filed under `validator-service` (which owns `crates/node`); `[assurance]` is not yet declared. |
| `dex`, `wallet` | `dex`: `code-review`; `wallet`: `spec-fact-check`, `code-review` | none | All required methods are `never reviewed` (and `dex` currently has `[code].paths = []`, which fails closed on `code-review` until explicit code paths are declared). |

## 6. Open items

Component `owner` fields are empty across all 23 manifests at `558be763f`, so these items have no assigned owner yet.

| # | Item | Severity | Exit criterion |
| --- | --- | --- | --- |
| O1 | **18 of 23 manifests omit `[assurance] required`.** | medium | All 18 declare `[assurance] required = [...]` (zero missing-table warnings or `GAP`s), and an independent second reader confirms in PR review that every consensus, funds, and non-Halo2 circuit component includes `code-review` and `constraint-soundness`. |
| O2 | **The 23-manifest-PR reviews of 2 December 2026 are not backfilled.** PRs #435–#440 and #442–#458 (merged at `2026-12-02T12:00:52Z`–`53Z`) attribute reviews only to "a fresh read-only reviewer sub-agent", followed by `review-2` and `Addendum 4` commits, with no reviewer model/person id, independence record, or severity counts. Per R6, no record was fabricated. | medium | Attributable metadata is recovered or fresh independent `spec-fact-check` records replace them. |
| O3 | **Re-verify `signatures` (`1d955f995`) and `navcoin` (`d022ed67b`; merged `c18af5593` after `33c552d24` and `4585ca45c`) specs independently.** Both pre-process backfills are `independent = false` and stale. | low | An independent reader checks each current spec against the code and files a new passing `spec-fact-check` record, leaving the backfill unchanged. |
| O4 | **Incremental strict CI gating, `CODEOWNERS`, and branch protection.** CI runs on every PR without `--strict` while 0 of 23 components are assured. Once a component clears its gaps and O1 review, CI can gate it with `--strict --component <id>` (R14). | medium | CI gates each assured component via `--strict --component <id>` (expanding to global `--strict` after all 23 clear O1), `CODEOWNERS` protects `superstructure/*/audits/` against deletion or in-place mutation of frozen records (L4), and branch protection requires independent PR review (L3). |
| O5 | **Backfill `model-proof` records for the 17 active Lean packages with `lean-check.toml`.** On `HEAD`, 20 components declare 23 `[[proofs]]` entries referencing 18 directories under `formal/lean/`; 17 have `lean-check.toml` across 19 components (`formal/lean/PFSH02` on `pq-privacy` has no `lean-check.toml`; 4 active packages exist on `main` until PR #429 merges). | low | One passing `model-proof` record exists per active `[[proofs]]` package without substituting for `constraint-soundness`. |
| O6 | **`signatures` replay (`5bcbf38ab`, PR #481) is stale on `main` and unmerged into `superstructure/manifests`.** PR #482 (`3ce49ad0a`) modified `crates/types/src/core_chain.rs` and `crates/types/src/tests.rs` on `main`, so reconciling `superstructure/manifests` with `main` will not make `5bcbf38ab` fresh. (Later 2,259-block devnet-2 replays passed on PR #482 `e4acbce5c` and PR #489 `8afc70903`.) | low | `superstructure/manifests` and `main` reconcile, and a fresh replay record passes against the reconciled tip. |

## 7. How to check this spec

```bash
python3 scripts/check-superstructure                                                       # CI mode (exits 1 on ERROR)
python3 scripts/check-superstructure --strict                                              # strict mode (exits 1 on any GAP)
python3 scripts/check-superstructure --strict --component signatures --component navcoin   # incremental strict mode
python3 scripts/check-superstructure --json                                                # structured JSON output
python3 scripts/test-check-superstructure.py -v                                            # 43 unit tests (R1–R14)
```

## 8. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-12-01 | Component manifests (`superstructure/*/component.toml`) and `scripts/check-superstructure` introduced. | PR #429 |
| 2026-12-02 | Twenty-three manifest PRs (#435–#440, #442–#458), PR #465 (`navcoin`, `c18af5593`), PR #480 (`signatures` spec, `9c1c48b00`), and PR #486 (priority #11, `558be763f`) merged into `superstructure/manifests`. PR #481 (`signatures` replay, `5bcbf38ab`) merged into `main`. | `558be763f`, `5bcbf38ab` |
| 2026-12-03 | PR #482 (`3ce49ad0a`, head `e4acbce5c`) and PR #489 (`39fcd3794`, head `8afc70903`) merged into `main`. This specification, strict audit validation, per-method git staleness, baseline-plus-PR `code-review` chain, per-file Halo2 `create_gate` coverage, `evidence_kind` tier display, `--strict --component`, 43 unit tests, five `[assurance]` declarations, and seven backfilled records authored on `ss/assurance-reviews-v1`. | this document, v1 |
