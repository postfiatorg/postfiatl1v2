# Adversarial review records and component assurance · v1

SuperStructure is this repository’s component map. A component declares its required methods in `superstructure/<id>/component.toml`. A review record gives one reviewer’s result for one method, scope and Git commit. The [checker](../../scripts/check-superstructure) uses the records to answer a question at the current commit (`HEAD`): **which required reviews still cover this component?**

| What you see | Who decides | What it means |
| --- | --- | --- |
| `result = "passed"` in a record | Reviewer | The scoped review finished with zero open blockers or should-fix findings. |
| `state = "passed"` for a required method | Checker | The records satisfy that method’s identity, ordering, coverage and freshness rules. |
| `assured = true` for a component | Checker | Every required method passes and no non-required open record has an open blocker or should-fix finding. The required list must be nonempty. |

A review is **fresh** when its checked paths have the same contents at the reviewed commit and at `HEAD`. For code review, the checker can combine a full baseline with reviews of individual files. From the repository root, run `scripts/check-superstructure` to see each component’s current evidence.

| Diagnostic | Meaning | Effect on the command |
| --- | --- | --- |
| `ERROR` | A validation check failed. Examples include an unknown field or method, an explicit manifest missing its required floor, or a missing scoped path in a known tree. | Exit 1, including plain mode. Some unverifiable Git evidence becomes an error only in strict scope (R8). |
| `GAP` | A required method has any state other than `passed`, including `failed`, `stale` or `unverified`. Other gaps include an absent assurance table, blocking findings on an optional open review, or a core component missing its spec or its proof declaration or exemption. | If there are only gaps and warnings, plain mode exits 0. Strict mode exits 1 for any in-scope gap. |
| `warning` | A condition to investigate, such as uncertain authorship or a mismatch between the review pin and closing commits. | Printed in either mode. Warnings alone exit 0. |

**Strict scope** means all components with `--strict` alone, or the named components with `--strict --component <id>`. **Plain mode** means the invocation omitted `--strict`.

Rules keep their v1 identifiers and appear in numeric order in the reference. The links below group them by the reader’s task.

| Reader | Rule index |
| --- | --- |
| Component maintainer | [R1 method IDs](#r1-method-ids) · [R2 no substitution](#r2-no-substitution) · [R4 circuit coverage](#r4-circuit-coverage) · [R7 independence](#r7-independence) · [R12 manifest requirements](#r12-manifest-requirements) |
| Reviewer | [R3 record schema](#r3-record-schema) · [R5 filenames and duplicates](#r5-filenames-and-duplicates) · [R6 metadata and commit pins](#r6-metadata-and-commit-pins) · [R8 findings and fixing commits](#r8-findings-and-fixing-commits) · [R9 review result](#r9-review-result) · [R10 withheld detail](#r10-withheld-detail) |
| Release or UI consumer | [R11 freshness](#r11-freshness) · [R13 assurance decision](#r13-assurance-decision) · [R14 checker interface](#r14-checker-interface) |

## Quick start: a passing review

The checker tests create a small repository with one component. These are the contents of its manifest, `superstructure/demo/component.toml`:

```toml
id = "demo"
title = "Demo"
kind = "feature"
core = true
visibility = "community"
proof_not_applicable = "Test fixture."

[spec]
path = "docs/specs/demo.md"

[assurance]
required = ["spec-fact-check"]

[code]
paths = ["crates/demo"]
```

The reviewer checks the declared spec against `crates/demo` and files `superstructure/demo/audits/2026-12-02-spec-fact-check-initial.toml`. The record below uses the fixture’s values. Substitute its actual Git commit for the illustrative ID `012345678`. In the fixture the brief was not recorded.

```toml
component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Fact-check demo spec"
reviewed_commit = "012345678"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-02T10:00:00Z"
finished = "2026-12-02T10:30:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 1

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
```

The demo manifest requires just `spec-fact-check`. The reviewer is independent, the spec is in scope, and no scoped content has changed. The open nit is allowed on a pass. The fixture asserts strict exit 0 and one assured component. Run it from the repository root:

```sh
python3 scripts/test-check-superstructure.py CheckSuperstructureAssuranceTests.test_valid_passed_record_marks_component_assured
```

## Evidence and record structure

### R1. Method IDs

Choose one of these eight method IDs per record. “Scope” below means the record’s `[scope].paths`. The evidence column describes what the reviewer claims. The reviewer supplies the underlying evidence. The checker validates the declaration.

| Method | Independent reviewer needed for credit? | What the reviewer attests at `reviewed_commit` |
| --- | --- | --- |
| `spec-fact-check` | Yes | The spec’s checkable claims agree with the implementation. Unstated defects remain possible. |
| `code-review` | Yes | The reviewer read the scoped code adversarially. This gives neither exhaustive safety nor replay or circuit coverage. |
| `model-proof` | No | Named functions are modeled in Lean 4. The stated theorems hold in the hand-written model without `sorry`, using standard axioms. Implementation code and circuits lie outside the proof. |
| `constraint-soundness` | Yes | The named circuit gates were examined at the reported evidence tier. An honest proof alone gives no dishonest-witness coverage. Host code, setup and cryptographic hardness remain outside scope. |
| `dishonest-input-test` | No | The tested malformed or boundary inputs were rejected. Coverage extends only to the tested classes and does not establish circuit soundness. |
| `replay` | No | The build replayed the named chain from height 1, matching state roots and receipt lists through the recorded block count. Unreached paths, inactive features and circuit soundness remain outside scope. |
| `external-audit` | Yes | A named external **person** published a review of the declared scope. Later code and other paths need their own evidence. |
| `performance-audit` | No | The change was measured under load at `reviewed_commit` (many machines, thousands of transactions). The report gives the setup and numbers. Results apply only to that load and machine mix and establish neither correctness nor safety. |

See [R11](#r11-freshness) for the paths that keep each claim current.

### R2. No substitution

A record contributes only to its named method. A successful replay cannot supply a missing code review. A proof of a model cannot supply a missing circuit review.

### R3. Record schema

Use only the common keys and the additions for the selected method. Unknown keys, invalid TOML or incorrect section types are errors. Quote dates and timestamps as TOML strings.

| Location | Keys |
| --- | --- |
| Top-level scalar and list fields, always required | `component`, `method`, `date`, `title`, `reviewed_commit`, `reviewer`, `reviewer_kind`, `independent`, `brief_sha256`, `started`, `finished`, `result`, `closed_by` |
| Top level, optional or conditional | `independence_note`, `detail`, `notes`, `report` |
| Required tables | `[scope]` contains `paths`. `[findings]` contains exactly `open` and `closed`, each with exactly `blocker`, `should-fix` and `nit`. |
| Additions for one method only | See the table below. |

All other keys are rejected. R6 defines metadata values. R8 and R9 specify finding counts and results.

#### Method-specific fields

Unqualified keys below belong at the top of the TOML file. Dotted names identify keys inside a table. Each entry is required for every record of that method, except `report`, which is required only on a pass.

| Method | Key | TOML type and constraint |
| --- | --- | --- |
| `model-proof` | `scope.functions` | Nonempty array of nonblank strings naming the modeled functions. |
| | `model_boundary` | Nonblank string explaining that implementation code and circuits are outside the model. |
| | `lean_package` | String naming a clean path to one directory containing `lean-check.toml` in the checkout. |
| `constraint-soundness` | `scope.gates` | Nonempty array of nonblank gate names, qualified as required by R4. |
| | `evidence_kind` | Nonempty array of distinct strings from the R4 tier table. |
| | `report` | Required string on pass, pointing to an account of the cells and constraints examined for each gate. |
| `replay` | `replay.chain` | Nonblank string identifying the chain. |
| | `replay.from_height` | Integer, exactly 1. |
| | `replay.blocks` | Positive integer. |
| | `replay.snapshot_exported` | UTC timestamp string in R6 format with the five-minute tolerance, or `"not recorded"`. |
| | `replay.tool` | Nonblank string. Use `"not recorded"` for an unknown tool. These five keys are the entire replay table. |
| `dishonest-input-test`, `external-audit`, `performance-audit` | `report` | Required string on pass. The performance report gives the workload, machine configuration and measurements. The checker sets no numeric load or performance threshold. |

For example, these are the five method-specific fields in the [signatures replay](../../superstructure/signatures/audits/2026-12-02-replay-pr-481.toml):

```toml
[replay]
chain = "postfiat-wan-devnet-2"
from_height = 1
blocks = 2259
snapshot_exported = "2026-12-02T20:20:33Z"
tool = "scripts/release-replay-check"
```

### R4. Circuit coverage

Halo2 is the circuit framework for which the checker discovers gates. It scans Rust source text in the current checkout under `[code].paths`, looking for `create_gate` with a quoted literal first argument.

- Directory walks skip `tests/`, `target/` and `.git/`. Files named `*_tests.rs` or `test_*.rs` are skipped.
- Scope paths must cover every discovered circuit file. Scope gates must cover every discovered name. Missing required fields are errors. Fields that are present but omit discovered coverage give a method gap.
- If two files define the same gate name, list `<repo-path>::<gate-name>` for each. A unique name may be bare or qualified.

A soundness record lists one or more distinct tiers:

| Tier | What the evidence establishes |
| --- | --- |
| `dishonest-witness-test` | The tested witness mutations fail. |
| `under-constraint-analyzer` | A static or symbolic analyzer examined the constraints within its model. |
| `extracted-constraint-proof` | A machine-checked proof establishes the stated property for constraints extracted from circuit code. |

All three can satisfy the method. Read the tier in the output to distinguish finite tests from a universal claim about extracted constraints.

### R5. Filenames and duplicates

File one TOML record at `superstructure/<component>/audits/<YYYY-MM-DD>-<method>-<slug>.toml`. The slug matches `[a-z0-9][a-z0-9-]*`. The directory is flat. Subdirectories, other file types and filename mismatches are errors.

A duplicate record is an `ERROR`, even under a new title or slug. Within one component the checker compares:

- method, date and resolved reviewed commit (raw ID if unresolved);
- reviewer, start, finish and result;
- sorted lists of normalized paths, gates and functions.

## Review metadata and findings

### R6. Metadata and commit pins

Identify the reviewed tree, its scope and the person or model doing the review. The **brief** is the instruction text given to that reviewer. For a **backfill**, a record reconstructed from past evidence, preserve unknown metadata with the field-specific values below.

| Key | TOML type | Omission or unknown value | What to enter |
| --- | --- | --- | --- |
| `component` | String | Required | The component’s folder name. |
| `method` | String | Required | An R1 ID matching the filename. |
| `date` | String | Required | A real calendar date matching the filename, no later than tomorrow in UTC. |
| `title` | String | Required | A nonblank description. |
| `reviewed_commit` | String | Required | 7–40 lowercase hex characters identifying the Git commit reviewed. |
| `scope.paths` | String array | Required | Nonempty list of clean repo-relative paths that exist at the reviewed commit. A directory covers itself and its descendants on a path-component boundary. |
| `reviewer` | String | `"not recorded"` if unknown | Nonblank person handle or model identifier. |
| `reviewer_kind` | String | `"not recorded"` exactly when the reviewer is unknown | Otherwise `"person"` or `"model"`. External audits require `"person"`. |
| `independent` | Boolean | Required | Authorship declaration under R7. Must be false if the reviewer is unknown. |
| `independence_note` | String | Optional | A nonblank explanation. |
| `brief_sha256` | String | `"not recorded"` if unknown | SHA-256 of the LF-normalized UTF-8 brief, in 64 lowercase hex characters. |
| `started` | String | `"not recorded"` if unknown | UTC `YYYY-MM-DDTHH:MM:SSZ`, at most five minutes ahead of UTC now. |
| `finished` | String | `"not recorded"` if unknown | Same format and tolerance as start. With both times known, finish cannot precede start. |
| `detail` | String | Defaults to `"public"` | `"public"` or `"withheld"` (R10). |
| `report` | String | Optional unless required by R3. Omit for withheld detail. | Existing clean path in the checkout or an `http://` or `https://` URL with a nonempty network location and no whitespace. |
| `notes` | String | Optional. Omit for withheld detail. | Nonblank text. |

Unknown values in this table are **literal strings**, not permission to omit a required key.

Clean paths have no surrounding whitespace, leading slash, backslash, doubled slash, `.` or `..` segment, or glob characters `*`, `?`, `[`. A single trailing slash normalizes away. The same path form applies to repo report paths, Lean package paths and checked manifest paths. Reviewer, kind and report strings also reject surrounding whitespace.

### R7. Independence

A valid pass can enter the method’s coverage check under these conditions:

| Methods | Identity needed for credit |
| --- | --- |
| `spec-fact-check`, `code-review`, `constraint-soundness`, `external-audit` | A recorded reviewer and `independent = true`. An external audit must also name a person. An unknown reviewer cannot file a valid external-audit record because its required reviewer kind would conflict with `person`. |
| `model-proof`, `dishonest-input-test`, `replay`, `performance-audit` | Any schema-valid pass qualifies at this step. That includes a reviewer recorded as unknown with `independent = false`. The other coverage and freshness checks still apply. |

For a method in the first row, a valid non-independent record produces a warning. A newer author pass cannot displace an older fresh independent pass.

The author or a co-author of an artifact cannot independently review it. When a model contributed, a different session of the same model family still counts as an author-family review. Independence requires a person who did not contribute or a model from another family that did not contribute. The checker reads the declaration. Verifying authorship and the evidence behind each claim falls to the reader of the review.

### R8. Findings and fixing commits

`[findings.open]` and `[findings.closed]` each require three counts:

| Severity | Meaning |
| --- | --- |
| `blocker` | Invalidates a safety, accounting, privacy or factual guarantee. |
| `should-fix` | A real defect or gap. |
| `nit` | A minor issue. |

Use nonnegative integers. Booleans are invalid. Each **closed** count may instead be `"not recorded"`. Always include `closed_by`, even when it is `[]`. If any known closed count is positive, name at least one fixing commit. Each entry uses the reviewed-commit hex format and must be reachable from `HEAD`. See [Git evidence](#git-evidence) for incomplete history.

#### Git evidence

R6 checks that scope existed in the reviewed tree. R8 checks the ancestry of fixing commits.

| What Git can establish | Plain mode | In strict scope |
| --- | --- | --- |
| `git cat-file -e <commit>:<path>` cannot find a scope path in a known tree | Error | Error |
| Reviewed commit cannot be resolved, or this checkout has no Git repository | Warning about unverified path existence | Error |
| Inside Git, a closing commit is missing, outside `HEAD` ancestry or its ancestry cannot be verified | Error in a full clone, warning in a shallow clone | Same |
| Outside Git, a nonempty `closed_by` cannot be checked | Warning | Error |

### R9. Review result

| `result` | Consistency check |
| --- | --- |
| `"passed"` | Zero open blockers and should-fix findings. Open nits are allowed. |
| `"open"` | At least one open finding, including a lone nit. |
| `"failed"` | A withdrawn or rejected review. No additional count constraint. |

When a pass lists fixing commits:

- Compare `reviewed_commit` with the list, using resolved IDs when available.
- Warn if `reviewed_commit` is absent from `closed_by`. This warning alone cannot change the record result or method state.
- Evaluate freshness from `reviewed_commit` in either case. Listing a fix never moves that baseline.

### R10. Withheld detail

**Publication policy.** Never publish instructions for exploiting an unfixed weakness. Keep live-chain issues off the public repository until patched. Even a counts-only record discloses the component, date, title and scope. A person must read those fields before publication.

**Checker rule.** With `detail = "withheld"`, omit both `report` and `notes`, even if empty. The record may be open or failed. A pass is an error.

For example, in the passing fixture above, changing `result` and adding `detail` gives an open, withheld review. Keep the fixture’s one open nit and omit report and notes:

```toml
result = "open"
detail = "withheld"
```

The record now blocks the required method until the review is closed. A later pass in a different file cannot close it.

## Component assurance and checker output

### R11. Freshness

Never store `stale` in TOML. The checker compares committed trees. It uses the following paths for each method. Scope means the record’s `[scope].paths`. Code paths come from the current manifest’s `[code].paths`.

| Method | Paths compared with `HEAD` |
| --- | --- |
| `spec-fact-check` | Scope plus all declared code paths. |
| `model-proof` | Scope plus the declared `lean_package`. |
| `constraint-soundness` | Scope plus the directories containing discovered gates. If there are no such directories, use scope plus the declared code paths. |
| `dishonest-input-test`, `replay`, `external-audit`, `performance-audit` | Scope. |
| `code-review` | R13 compares the baseline over the declared code paths, then compares each changed file with a record covering that file. |

For a method other than code review, once selection and coverage succeed, the result of `git diff --quiet <reviewed_commit> HEAD -- <paths...>` determines its state:

| Git result | Meaning | Method state |
| --- | --- | --- |
| 0 | Equal contents at both endpoints | `passed` |
| 1 | A scoped change | `stale` |
| Other status or unable to run | Cannot establish equality | `unverified` |

Directory scans and local report/package existence checks use the checkout. A tree match by itself does not attest to a review of every intermediate commit.

### R12. Manifest requirements

`core = true` marks a core component. `[spec].path` names its spec. `[code].paths` lists the files and directories it claims as code. `[code].keywords` connects other files to the component on the map without adding them to the checker’s Git comparisons.

A manifest may also declare Lean packages under `[[proofs]]`, with `package` naming a path and `covers` describing the modeled behavior. A component without an applicable proof can explain why in `proof_not_applicable`. A verification path is a `[[verification]].path` entry.

For example, the [signatures manifest](../../superstructure/signatures/component.toml) declares:

```toml
[assurance]
required = ["spec-fact-check", "code-review"]
```

An explicit table accepts only `required`, a list of distinct [R1 method IDs](#r1-method-ids). A core component must include `spec-fact-check`. A component with discovered gates must include `constraint-soundness`. Omitting either applicable floor from the list is an `ERROR`.

**Human policy floor.** A maintainer must require `code-review` for consensus and funds logic and check circuit requirements outside Halo2. The checker cannot identify those components automatically.

Without the table, the checker uses the two machine-detectable floors as defaults and emits both a warning and a `GAP` for the omission. Even passing every default cannot make the component assured. An explicit empty list is valid where neither floor applies. It gives no assurance and generates no missing-table gap.

### R13. Assurance decision

Apply the decision in three stages:

1. [Select records](#select-records) for each required method. Open records, failures and the independence filter can determine the state immediately.
2. [Check coverage](#check-coverage) for the passes that survive. Use the latest candidate for ordinary methods. Use a full baseline and changed-file coverage for code review.
3. [Decide the component result](#decide-the-component-result) from those method states and open findings on other methods.

Within a method sort newest first by the tuple `(effective day, finish time, record date, filename)`. A known finish supplies its UTC day and full timestamp. An unknown finish supplies the record date and an empty time. This orders review records by their stated dates, independent of Git ancestry.

Start with schema-valid records for **one required method**. For an independence-required method, a **candidate** is a pass with a named, independent reviewer. For the other four methods, every pass is a candidate, including an unknown reviewer’s pass. Only methods marked **Yes** in R1 can yield `not independent`.

A **blocking failure** is a failed record whose commit is in `HEAD`’s ancestry or whose ancestry Git cannot determine. A known non-ancestor failure warns. A maintainer must check whether that change was withdrawn or integrated by squash.

#### Select records

Use the **first matching row**. “Newer” throughout means the record order above. Let F be the newest blocking failure, if any.

| Condition | State or next step | Commit reported |
| --- | --- | --- |
| No records for this method | `never reviewed` | Omit commit |
| Any record is open, even with only one nit | `open`. Sum findings across all open records of this method. | Newest open record |
| No record has result `passed` | `failed` | Newest record, even if its commit was unmerged |
| F exists and either no candidate exists or F is newer than the newest candidate | `failed` | F, with the ancestry reason |
| Passes exist but no candidate remains under R7 | `not independent` | Newest passed record |
| Otherwise | Keep all candidates newer than F, or all candidates if there is no F. Continue to coverage. | Chosen below |

**Worked code-review histories.** Read A, B, C and D from oldest to newest. A is an independent, full-scope pass whose code still matches `HEAD`. B is a failed review. C is an author’s pass. D is an independent pass covering a single file, narrower than the declared code paths. The letters stand for the respective review commits.

| Records present | What happens to B? | Surviving evidence | Outcome |
| --- | --- | --- | --- |
| C alone | No failure | No independent pass | `not independent@C` |
| A, B, C | B is in `HEAD` | B blocks A. C cannot supersede B. | `failed@B (commit in HEAD)` |
| A, B, C | B is a known non-ancestor | B warns. A supplies the full baseline. | `passed@A` |
| A, B, C, D | B is in `HEAD` | D survives B, but A cannot supply its baseline. | `scope mismatch` state at D |

The [checker tests](../../scripts/test-check-superstructure.py) exercise failure precedence with `test_blocking_failed_precedes_non_independent_pass_and_code_review_top_rc_uses_covering_record` and the non-ancestor case with `test_failed_abandoned_pr_does_not_revoke_fresh_pass`.

#### Check coverage

For methods other than `code-review`, use the newest surviving candidate. A spec review must cover the declared spec path when present. A circuit review must cover R4’s discovered files and gates. Missing coverage gives `scope mismatch`. Otherwise the scoped diff gives `passed`, `stale` or `unverified`. A stale candidate cannot fall back to an older pass.

For `code-review` use a full baseline plus coverage of individual files:

1. **Find the baseline.** The manifest must name at least one code path. Take the newest surviving candidate whose scope covers every declared code path. If code paths are empty, return `scope mismatch` at the newest surviving candidate. If no candidate covers them all, also return `scope mismatch`. Report how many declared paths the newest surviving candidate omits.
2. **List changed files.** Run `git diff --name-only <baseline> HEAD -- <code-paths...>`. A failed diff returns `unverified`. An empty diff returns `passed` at the baseline.
3. **Match each file.** Find a surviving candidate that covers the changed file and has the same contents for that file as `HEAD`. Choose the newest match for each file. These roles are inferred from scope and file contents. A covering record need not postdate the baseline.
4. **Return the first matching outcome below.** A file is *uncovered* when it has no matching contents and no inconclusive comparison. A file is *unverified* when it has no matching contents but at least one comparison is inconclusive.

| Changed-file results | State | Commit reported |
| --- | --- | --- |
| At least one uncovered file | `stale` | Baseline, with the number of uncovered files |
| No uncovered files, at least one unverified file | `unverified` | For the first such file in Git’s change list, the newest covering candidate whose comparison was inconclusive |
| Every file has matching contents | `passed` | Newest record used for a match. Include the baseline if it differs. |

For example, suppose one changed file has a mismatch at the full baseline and the only other covering review cites a commit missing from the clone. The checker returns `unverified` at the missing pin. If another changed file has only conclusive mismatches, the first row instead returns `stale` at the baseline. Strict scope also treats the missing pin as a validation error under R6.

For example, the [incremental review test](../../scripts/test-check-superstructure.py) starts with a pass over `crates/demo`. Adding `fix.rs` makes the method stale. An independent pass over just `crates/demo/fix.rs` at its new contents restores credit. The full baseline still covers the unchanged code. Run this trace with:

```sh
python3 scripts/test-check-superstructure.py CheckSuperstructureAssuranceTests.test_baseline_plus_incremental_pr_code_review_keeps_component_assured
```

#### Decide the component result

Set `assured = true` only if all three conditions hold:

1. The manifest explicitly declares a nonempty required list.
2. Every required method has state `passed`.
3. Every open record for a method **outside** that list has zero open blockers and should-fix findings.

Each unmet required method and each optional open record with a blocker or should-fix emits a `GAP`. A lone nit on an optional open review adds to `findings_open`. A lone nit on a required **open** review keeps the method open. A **passed** review may retain nits.

### R14. Checker interface

The [release-and-ops component](../../superstructure/release-and-ops/component.toml) owns the checker. The map UI consumes the result outside this repository. The checker’s rules have no Lean model of their own.

Run from the repository root:

```sh
scripts/check-superstructure
scripts/check-superstructure --strict
scripts/check-superstructure --strict --component signatures --component navcoin
scripts/check-superstructure --json
python3 scripts/test-check-superstructure.py
```

Unknown flags, missing or empty component IDs, and unknown components are errors. Repeatable `--component id` or `--component=id` limits which gaps fail strict mode and which history checks escalate. It still reports **all** components and catches ordinary errors anywhere. The [PR workflow](../../.github/workflows/superstructure.yml) checks out full history, runs the unit tests and runs the plain checker.

Text output prints one assurance line per component. The JSON object has these top-level fields:

| Fields | Type and meaning |
| --- | --- |
| `components`, `with_spec`, `with_proof`, `assured` | Counts of components, components declaring a spec path, components declaring at least one proof with a nonblank package and coverage description, and components meeting R13. |
| `errors`, `gaps`, `warnings` | Arrays of diagnostic strings. |
| `unclaimed_source_folders` | Array of source directories without a matching declared code or verification path. |
| `proof_not_applicable` | Object mapping component IDs to their stated reasons for omitting a proof. |
| `assurance` | Object mapping component IDs to the entries below. |

Each component entry exposes:

| Fields | Meaning |
| --- | --- |
| `declared`, `required`, `passed_required`, `assured` | Explicit-table boolean, list of method IDs, count of passing required methods, component decision. |
| `methods` | Required method ID → object with `state` and human-readable `detail`. A method with a record includes `reviewed_commit`. A passing circuit method also includes the `evidence_kind` list and prints the tiers in its detail. The eight states and their detail strings are listed below. |
| `records`, `findings_open`, `findings_closed`, `findings_closed_unrecorded` | Record count and sums across records of all methods. Closed is an integer when fully known. If any closed count is unknown, the boolean is true and closed is `"not recorded"` for a zero known total or `"<N>+unrecorded"` for a positive known total. Counts describe recorded findings and may include open nits on passes. |

A consumer can branch on `state`. The following forms are the corresponding display strings. Here `c` is the reported commit, `b` the baseline and `N` a count.

| State | `detail` forms |
| --- | --- |
| `never reviewed` | `never reviewed` |
| `open` | `open@c: N finding` (plural `findings` unless N is 1) |
| `failed` | `failed@c`, optionally followed by ` (commit in HEAD)` or ` (commit history unverified)` |
| `not independent` | `not independent@c` |
| `scope mismatch` | `no [code].paths@c`, `scope omits N code path(s)@c`, `scope omits <spec-path>@c`, `scope.gates omits N discovered gate(s)@c`, or `scope.paths omits N circuit file(s)@c` |
| `stale` | `stale since c`, optionally followed by ` (N unreviewed files)` (singular `file` for 1) |
| `unverified` | `staleness unverified (c)` |
| `passed` | `passed@c`, `passed@c (baseline b)`, or `passed@c [tier]` with multiple tiers joined by `+` in record order |

### Worked output: the signatures backfill

At commit `9f48fdbc9` (checker run in a full clone), the [PR #480 record](../../superstructure/signatures/audits/2026-12-02-spec-fact-check-pr-480.toml) names the reviewed commit `333360464` and lists `1d955f995` as the fix. Its four blockers, ten should-fix findings and eight nits sum to 22 closed findings. The historical record preserves an unknown reviewer and a pre-fix pin. It does not establish a re-read.

The plain checker printed these lines for signatures:

```text
assurance  signatures: 0/2 required passed (spec-fact-check=not independent@333360464, code-review=never reviewed); records=2 open=0 closed=22
GAP     signatures/component.toml: assurance requires 'spec-fact-check' (not independent at 333360464)
GAP     signatures/component.toml: assurance requires 'code-review' (never reviewed)
warning signatures/audits/2026-12-02-spec-fact-check-pr-480.toml: spec-fact-check record has independent = false
warning signatures/audits/2026-12-02-spec-fact-check-pr-480.toml: reviewed_commit (333360464) is not in closed_by ['1d955f995']; staleness checks from reviewed_commit until the closing commit is re-read
```

The two warnings concern the individual record (R7, R9). The gaps concern the two required methods (R2, R13). The [second record](../../superstructure/signatures/audits/2026-12-02-replay-pr-481.toml) reports a 2,259-block replay. It contributes to the record count but satisfies neither requirement. The full `assurance.signatures` value for that checkout is:

```json
{
  "declared": true,
  "required": [
    "spec-fact-check",
    "code-review"
  ],
  "passed_required": 0,
  "assured": false,
  "methods": {
    "spec-fact-check": {
      "state": "not independent",
      "detail": "not independent@333360464",
      "reviewed_commit": "333360464"
    },
    "code-review": {
      "state": "never reviewed",
      "detail": "never reviewed"
    }
  },
  "records": 2,
  "findings_open": 0,
  "findings_closed": 22,
  "findings_closed_unrecorded": false
}
```

## Close a review

1. Create an open record while findings need work, or a pass when the review is complete. Run the checker before pushing.
2. Edit an open record in place. To pass it, re-read its full scope at the closing commit. For a withheld live issue, wait until the network has been patched.
3. Pin the re-read commit. Update both findings tables, `closed_by`, `result` and `finished`. Remove withheld detail. Keep the original date and filename.
4. Preserve the reviewer’s identity. Close a non-independent review as non-independent. An independent reviewer files their own record.
5. Freeze passed and failed records. A later review gets a new file.

**After a squash merge.** Pin durable commits. Compare the full trees with `git rev-parse '<reviewed-head>^{tree}'` and `git rev-parse '<squash>^{tree}'`, substituting the real IDs.

- **Same tree:** pin the squash commit on main and note the head actually reviewed.
- **Different trees:** keep the reviewed pin and note the mismatch. The record can be fresh if its scoped files still agree, stale if they differ, or unverified if Git can no longer resolve the pin.
- Before gating the component in strict CI, retain a tag for a needed pre-squash commit or retire that backfill. On main, all listed closing commits must be reachable from main.

## Open items and limits of v1

| Open item | What remains for a maintainer |
| --- | --- |
| **Fix verification** | Inspect the fixing commits and the reviewer’s re-read. List membership cannot show the reviewer saw **all** fixes. It can warn on a legitimate later re-read, or stay silent if the first of several fixing commits was reviewed. An out-of-scope fix can leave a pre-fix pass fresh. A checker rule binding closure to verified fixes remains open. |
| **Evidence and identity** | Inspect the brief, author history and report. The checker validates digest format, reviewer declarations and report references. It does not retrieve a report, replay a chain, run Lean, inspect load measurements, or authenticate a snapshot. Backfills and new records share the same unknown-value rules. Independent re-reviews of the signatures and navcoin backfills need new records. |
| **Coverage and strength** | Compare declared paths to the actual change, including files associated only by `[code].keywords`. The Git checks compare endpoints and cannot establish review of every intervening change. Circuit discovery is a text scan and misses lookups, copy constraints and generated or nonliteral gates. A manifest names a method once. It cannot set a minimum circuit tier or require one passing model-proof record for each of several Lean packages. |
| **Public history and rollout** | PR review must catch edits to frozen records, deletions, unsafe disclosures and failed heads integrated by squash. Protect the audit directory through code ownership and independent review. Populate missing manifest requirements, backfill attributable reviews and package-specific evidence, reconcile old branch pins, then ratchet ready components into strict CI. Run `scripts/check-superstructure --strict --component <id>` to test each proposed rollout gate. |
