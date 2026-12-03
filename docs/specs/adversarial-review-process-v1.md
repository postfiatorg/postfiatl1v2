# Adversarial Review Process and Audit Records Specification v1

**Status:** Normative (Sections 1–4); Section 5 snapshots `ss/assurance-reviews-v1` (base `superstructure/manifests` at `558be763f`, unmerged).
**Component:** Repository-wide process under `superstructure/`; tooling belongs to `release-and-ops` (`superstructure/release-and-ops/component.toml`).
**Code:** `scripts/check-superstructure`, `scripts/test-check-superstructure.py`, `.github/workflows/superstructure.yml`, `superstructure/README.md`, `superstructure/<component>/component.toml`, `superstructure/<component>/audits/*.toml`.
**Lean model:** none.
**Related:** `superstructure/README.md`, `docs/specs/navcoin-vault-v1.md`, `docs/specs/signatures-multischeme-v1.md`, `docs/release-process.md`.

## 1. Key terms

- **SuperStructure:** Task Node component map reading `superstructure/` manifests and audit records (UI lives outside this repository).
- **Assurance method:** one of seven v1 review types: `spec-fact-check`, `code-review`, `model-proof`, `constraint-soundness`, `dishonest-input-test`, `replay`, `external-audit`.
- **`reviewed_commit`:** reviewed git commit used as the staleness baseline.
- **`independent`:** `true` only when the reviewer did not author or co-author the artifact. Same model family (same vendor model line, e.g., `gemini-4-neon` reviewing `gemini-4-neon`) sets `independent = false`; if a model authored or co-authored the artifact, only another person or a model from a different family may set `independent = true`.
- **`evidence_kind`:** `constraint-soundness` verification tier(s): `dishonest-witness-test`, `under-constraint-analyzer`, or `extracted-constraint-proof`.
- **`detail = "withheld"`:** non-passing counts-only record omitting `report` and `notes` to avoid disclosing unfixed security issues.
- **`ERROR`, `GAP`, `warning`:** checker diagnostics (`ERROR` always exits `1`; `GAP` exits `1` only under `--strict`; `warning` never exits `1`).
- **`assured`:** component with an explicit non-empty `[assurance].required` list where every required method holds a current valid pass and no open record has blocking findings.
- **Unmerged `failed` commit:** `failed` record whose `reviewed_commit` is not an ancestor of `HEAD`.

## 2. Normative rules

Enforced by `scripts/check-superstructure`; `scripts/test-check-superstructure.py` (48 tests) and `scripts/check-superstructure` (non-strict) run on every PR in `.github/workflows/superstructure.yml` (`fetch-depth: 0`).

1. **R1 — Seven methods (`ERROR`).** `method` and `[assurance].required` accept only the seven v1 ids without duplicates; unknown `[assurance]` keys are refused.
2. **R2 — No substitution (`GAP`).** One method never satisfies another (`model-proof` never satisfies `constraint-soundness`, `code-review`, or `replay`).
3. **R3 — Strict schema (`ERROR`).** Records include method-specific fields (Section 4.1). Unparseable TOML, non-table sections, and unknown keys at top level or in `[scope]`, `[findings]`, or `[replay]` are refused.
4. **R4 — Circuit soundness (`ERROR` / `GAP`).** `discover_circuit_gates` scans non-test `.rs` files in `[code].paths` (skipping `tests/`, `target/`, `.git/`, `*_tests.rs`, `test_*.rs`) for literal `create_gate("...")`. `constraint-soundness` must cover every circuit file in `[scope].paths`, every discovered gate in `[scope].gates` (shared names qualified as `<rel_path>::<gate_name>`), unique `evidence_kind` tier(s), and `report` on `passed`. Passing output prints `evidence_kind`.
5. **R5 — Naming and duplicates (`ERROR`).** One file per review at `superstructure/<component>/audits/<YYYY-MM-DD>-<method>-<slug>.toml` (`<slug>` `[a-z0-9][a-z0-9-]*`), matching `date`, `method`, and folder name `component`. Subdirectories and non-`.toml` files inside `audits/` are refused. Duplicate records matching `(method, date, resolved/raw reviewed_commit, reviewer, started, finished, result, sorted scope.paths, sorted scope.gates, sorted scope.functions)` under two slugs are refused.
6. **R6 — Metadata, paths, and commit pinning (`ERROR` / `warning`).** Unknown hashes, timestamps, closed counts, replay tool names, or backfilled reviewers use `"not recorded"`; `reviewer = "not recorded"` forces `reviewer_kind = "not recorded"` and `independent = false`. Leading/trailing whitespace on `reviewer`, `reviewer_kind`, `report`, or paths and embedded whitespace in URLs are refused. Dates > UTC today + 1 day and timestamps > UTC now + 5 minutes are refused. Paths (`[scope].paths`, repo `report` paths, `lean_package`, manifest paths) must be clean repo-relative paths without globs (`*`, `?`, `[`), `..`, `.`, `\`, leading `/`, or `//`. Every `[scope].paths` entry must exist at `reviewed_commit` (`git cat-file -e`, `ERROR` when `reviewed_commit` is in local git); when `reviewed_commit` is absent from local git or outside a git repo, this degrades to `warning` in plain mode and becomes `ERROR` under `--strict` (scoped by `--component`), leaving otherwise-eligible required passed records in `unverified` state. Pin commits reachable from long-lived branches; for a squash-merged PR, compare `git rev-parse <pre-squash>^{tree}` with `git rev-parse <squash>^{tree}` — if equal, pin the squash commit on `main` and note the pre-squash head; if unequal, keep the pre-squash head, note the mismatch, and let the record show stale (or `unverified` if absent; retire or tag-preserve pre-squash backfills before enabling `--strict` on that component).
7. **R7 — Independence (`ERROR` / `GAP` / `warning`).** `spec-fact-check`, `code-review`, `constraint-soundness`, and `external-audit` require `independent = true` and a recorded reviewer; on those four methods, `independent = false` always warns, never satisfies a required method (emitting a `GAP` when no eligible independent pass exists), and does not erase an older fresh independent pass.
8. **R8 — Severities and `closed_by` (`ERROR` / `warning`).** `[findings.open]` requires non-negative ints (no bools) for `blocker`, `should-fix`, `nit`; `[findings.closed]` accepts non-negative ints or `"not recorded"`. Any numeric closed count > 0 requires non-empty `closed_by`. Every `closed_by` commit must exist in local git and be an ancestor of `HEAD` (`ERROR` in non-shallow repos, `warning` in shallow clones; outside a git repo, `warning` in plain mode and `ERROR` under `--strict`, scoped by `--component`). On `main`, `closed_by` holds only commits reachable from `main`.
9. **R9 — Result consistency (`ERROR` / `warning`).** `result` must be `passed`, `open`, or `failed`; `passed` requires 0 open `blocker`/`should-fix`; `open` requires ≥ 1 open finding. A `passed` record whose resolved `reviewed_commit` is absent from non-empty `closed_by` warns and stays anchored at `reviewed_commit`.
10. **R10 — Prohibited content and `withheld` (`ERROR`).** Never describe how to exploit an unfixed weakness (human check, L7). `detail = "withheld"` carries counts only, refuses `report` and `notes` (even `""`), and forbids `result = "passed"`.
11. **R11 — Git staleness (`ERROR` / `GAP`).** Storing `stale` in TOML is an `ERROR`. Staleness diffs `HEAD` vs `reviewed_commit` over the method's scope (Section 3.1): exit `0` fresh, `1` stale, other `unverified`.
12. **R12 — Required methods and floors (`ERROR` / `GAP` / `warning`).** Manifests declare `[assurance] required = [...]`. Omitting `spec-fact-check` on `core = true` or `constraint-soundness` on a Halo2 manifest is an `ERROR`; consensus/funds logic requires `code-review` by policy (L6). Missing `[assurance]` defaults to `["spec-fact-check"]` if `core = true` plus `["constraint-soundness"]` if Halo2 `create_gate(...)` is discovered (else `[]`), emits a missing-table `GAP` and `warning`, and blocks `assured`.
13. **R13 — `assured`, ordering, incremental `code-review`, and blocking (`GAP` / `warning`).** Records sort newest-first by `(finished[:10] or date, finished or "", date, filename)` (ignoring `"not recorded"`). A component is `assured` iff `[assurance]` is declared with non-empty `required`, no required method has an `open` record, no non-required `open` record has `blocker > 0` or `should-fix > 0`, no blocking `failed` record (ancestor of `HEAD` or unverifiable) is newer than the newest eligible `passed` record (independent for R7 methods; blocking `failed` precedes newer non-independent passes; any unmerged `failed` warns without revoking an earlier pass), and every required method has fresh eligible coverage (`[spec].path` for `spec-fact-check`; all circuit files and gates for `constraint-soundness`; non-empty `[code].paths` with one full baseline plus fresh independent per-PR reviews covering every file changed in `[code].paths` since that baseline, reporting `passed@<commit>` from the newest covering record; for `code-review`, a blocking `failed` record invalidates earlier baselines and per-PR passes, requiring a newer full-scope baseline).
14. **R14 — CLI and JSON contract.** Exits `1` on any `ERROR` or in-scope `--strict` `GAP`, else `0`. Unknown flags, missing/empty `--component` values, and unknown component ids are `ERROR`s. Repeatable `--component <id>` / `--component=<id>` scopes `--strict` `GAP`s and strict unverified-commit `ERROR`s. Output prints one `assurance` line per component (naming `reviewed_commit` for each required method with a record and `evidence_kind` on passed `constraint-soundness`). `--json` emits exact top-level keys `components`, `with_spec`, `with_proof`, `assured`, `proof_not_applicable`, `assurance`, `errors`, `gaps`, `warnings`, `unclaimed_source_folders`; `assurance.<cid>.findings_closed` emits an integer when all closed counts are numeric, or `"not recorded"` / `"<N>+unrecorded"` when unrecorded, alongside boolean `findings_closed_unrecorded`.

## 3. Methods, staleness, and states

### 3.1 Assurance methods and staleness scopes

| Method id | Establishes / Excludes | Paths diffed vs `HEAD` |
| --- | --- | --- |
| `spec-fact-check` | Spec claims match code at `reviewed_commit` (independent). Excludes unstated bugs and circuits. | `[scope].paths` + `[code].paths` |
| `code-review` | `[scope].paths` read adversarially (independent). Excludes exhaustive safety, replay, and circuits. | `[code].paths` from baseline; changed files vs per-PR commits |
| `model-proof` | Lean 4 package proves theorems on a hand-written model (no `sorry`, standard axioms). Excludes Rust/JS and circuits. | `[scope].paths` + `lean_package` |
| `constraint-soundness` | Circuit witness soundness at `evidence_kind` tier (independent). Honest proofs prove nothing; excludes host code, setup, hardness. | `[scope].paths` + circuit dirs (or `[code].paths` if no literal `create_gate`) |
| `dishonest-input-test` | Negative/boundary/fuzz tests refuse malformed inputs. Excludes untested classes and circuits. | `[scope].paths` |
| `replay` | Build replays live chain from height 1 matching all state roots and receipt lists. Excludes unhit paths, unset activations, and circuits. | `[scope].paths` |
| `external-audit` | Named external person published a review of declared scope. Excludes out-of-scope or later code. | `[scope].paths` |

### 3.2 `constraint-soundness` tiers and severities

`model-proof` checks Lean models only, never Halo2 constraints. `evidence_kind` tiers:

- `dishonest-witness-test`: witness-mutation tests verified to fail (finite coverage).
- `under-constraint-analyzer`: automated static/symbolic analyzer run (bounded by analyzer model).
- `extracted-constraint-proof`: machine-checked soundness proof over constraints extracted from circuit code (only universal tier for extracted constraints).

Severities: **`blocker`** (invalidates safety, accounting, privacy, or factual guarantee; blocks `passed`), **`should-fix`** (real defect/gap; blocks `passed`), **`nit`** (minor issue; may remain open on `passed`).

### 3.3 Exact checker `state` and `detail` strings

| `--json` `state` | Checker `detail` string |
| --- | --- |
| `passed` | `passed@<commit>`, `passed@<commit> (baseline <brc>)`, or `passed@<commit> [<tier>[+<tier>...]]` |
| `never reviewed` | `never reviewed` |
| `open` | `open@<commit>: <N> finding` / `open@<commit>: <N> findings` |
| `failed` | `failed@<commit>`, `failed@<commit> (commit in HEAD)`, or `failed@<commit> (commit history unverified)` |
| `not independent` | `not independent@<commit>` |
| `scope mismatch` | `no [code].paths@<commit>`, `scope omits <N> code path(s)@<commit>`, `scope omits <spec>@<commit>`, `scope.gates omits <N> discovered gate(s)@<commit>`, or `scope.paths omits <N> circuit file(s)@<commit>` |
| `stale` | `stale since <commit>` or `stale since <commit> (<N> unreviewed file[s])` |
| `unverified` | `staleness unverified (<commit>)` |

## 4. Record schema, lifecycle, and examples

### 4.1 Field reference

Manifests declare `[assurance]` with `required = [...]`. Audit records allow only these keys:

| Key | Required | Constraints |
| --- | --- | --- |
| `component`, `method`, `date`, `title` | always | Match folder, v1 method, filename; valid calendar `date` ≤ UTC+1d; non-empty `title`. |
| `reviewed_commit` | always | `^[0-9a-f]{7,40}$`; staleness baseline. |
| `reviewer`, `reviewer_kind` | always | Handle/model id + `"person"`/`"model"`, or both `"not recorded"`. `external-audit` requires `"person"`. |
| `independent`, `independence_note` | `independent` | Bool (`false` if unrecorded); optional non-empty `independence_note`. |
| `brief_sha256` | always | 64 lowercase hex chars (LF-normalized UTF-8 brief) or `"not recorded"`. |
| `started`, `finished` | always | UTC `YYYY-MM-DDTHH:MM:SSZ` (≤ UTC+5m; `finished >= started`) or `"not recorded"`. |
| `result`, `closed_by` | always | `passed`/`open`/`failed`; list of `HEAD`-ancestor hex commits (non-empty if numeric closed > 0). |
| `report`, `detail`, `notes` | conditional | Existing repo path or `http(s)://` URL (required on `passed` for `constraint-soundness`, `dishonest-input-test`, `external-audit`); `detail` `"public"` (default) or `"withheld"` (forbids `passed`, `report`, `notes`); non-empty `notes` when present. |
| `model_boundary`, `lean_package` | `model-proof` | Non-empty boundary string; directory containing `lean-check.toml`. |
| `evidence_kind` | `constraint-soundness` | Non-empty unique subset of Section 3.2 tiers. |
| `[replay]` | `replay` | `chain` (non-empty), `from_height = 1`, `blocks` (int > 0), `snapshot_exported` (UTC ≤ now+5m or `"not recorded"`), `tool` (non-empty or `"not recorded"`). |
| `[scope]` | always | Clean `paths` existing at `reviewed_commit`; add `gates` (`constraint-soundness`) or `functions` (`model-proof`). |
| `[findings.open]`, `[findings.closed]` | always | Exact keys `blocker`, `should-fix`, `nit` (non-neg ints in `open`; non-neg ints or `"not recorded"` in `closed`). |

### 4.2 Lifecycle (operational convention, Section 6 L4)

- Create `<YYYY-MM-DD>-<method>-<slug>.toml` as `open` (using `detail = "withheld"` without `report`/`notes` for undisclosed security issues) or `passed`; run `scripts/check-superstructure` before pushing.
- Edit in place only while `open`. To close as `passed`, re-read full scope at the closing commit (after live-network patching for withheld issues), update `reviewed_commit`, `closed_by`, `[findings.closed]`, `result`, `finished`, and drop `detail = "withheld"` without changing filename or `date`. Treat `passed`/`failed` records as frozen (except pre-squash backfills on unmerged heads, which must be retired or tag-preserved before `--strict`); file a new record for later reviews.
- Close non-independent `open` reviews with `independent = false`, then file a separate `independent = true` record by an independent reviewer.

### 4.3 Examples

**Real example (`superstructure/signatures/audits/2026-12-02-spec-fact-check-pr-480.toml`):**

```toml
component = "signatures"
method = "spec-fact-check"
date = "2026-12-02"
title = "Fact-check of docs/specs/signatures-multischeme-v1.md (PR #480)"
reviewed_commit = "333360464"
reviewer = "not recorded"
reviewer_kind = "not recorded"
independent = false
independence_note = "Reviewer is not named in PR #480 or git history; per R6/R7, reviewer = 'not recorded' requires independent = false."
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

**Synthetic example (`superstructure/example-comp/audits/2026-12-01-spec-fact-check-pr-99999.toml`, fixture only):**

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

## 5. Backfill snapshot (base `558be763f`)

`python3 scripts/check-superstructure` exits `0` (0 `ERROR`s; `--strict` exits `1`, 43 `GAP`s). Five manifests declare `[assurance]`; 18 omit it (15 `core = true` default `["spec-fact-check"]`; 3 `core = false` — `identity`, `pft-token-bridge`, `shielded-funding` — default `[]`). Selected lines:

```text
23 components, 23 with a spec, 20 with a proof, 0 assured
assurance  dex: 0/1 required passed (code-review=never reviewed); records=0 open=0 closed=0
assurance  navcoin: 0/2 required passed (spec-fact-check=not independent@ebcb8e88d, code-review=never reviewed); records=1 open=0 closed=not recorded
assurance  orchard: 0/3 required passed (spec-fact-check=never reviewed, code-review=not independent@e4acbce5c, constraint-soundness=never reviewed); records=2 open=2 closed=not recorded
assurance  signatures: 0/2 required passed (spec-fact-check=not independent@333360464, code-review=never reviewed); records=2 open=0 closed=22
assurance  validator-service: 0/1 required passed [default] (spec-fact-check=never reviewed); records=2 open=3 closed=0
assurance  wallet: 0/2 required passed (spec-fact-check=never reviewed, code-review=never reviewed); records=0 open=0 closed=0
```

| Component | Backfilled records (7 total) | Status |
| --- | --- | --- |
| `navcoin` | `pr-465` `spec-fact-check` (`ebcb8e88d`, `reviewer = "not recorded"`, `independent = false`, `closed_by = ["8d0a9e304"]`, closed `"not recorded"`) | `not independent@ebcb8e88d`; stale after `8d0a9e304`/`4766076e8`/`d022ed67b` (`33c552d24`/`4585ca45c` also edited manifest, proofs, and checker). |
| `signatures` | `pr-480` `spec-fact-check` (`333360464`, `reviewer = "not recorded"`, `independent = false`, 4/10/8 closed by `1d955f995`); `pr-481` `replay` (`5bcbf38ab` tree-identical to `0bfbc15c5`, 12 files, `postfiat-wan-devnet-2`, 2,259 blocks, snapshot `2026-12-02T20:20:33Z`, `scripts/release-replay-check`) | `not independent@333360464` (stale after `1d955f995`). Replay stale on `main` (2/12 files changed by PR #482 `3ce49ad0a`); does not satisfy `code-review` (R2). |
| `orchard` | `pr-482` `code-review` (`e4acbce5c`, `gemini-4-neon (xhigh)`, `independent = false`, `closed_by = []`, 0/0/2, 61 files; PR #482 comments `7370247600`, `7378159441`); `pr-482` `replay` (`e4acbce5c`, `devnet-2`, 2,259 blocks, `snapshot_exported` and `tool` `"not recorded"` per round-4 comment `7370247600`) | `code-review=not independent@e4acbce5c` (same model authored and reviewed PR #482). Pre-squash `e4acbce5c` tree != `main` squash `3ce49ad0a` (17 files, 3 in scope); 7/61 files stale on `main`, `unverified` if branch absent. |
| `validator-service` | `pr-489` `code-review` (`8afc70903`, `gemini-4-neon (xhigh)`, `independent = false`, 0/0/3, 6 files; PR #489 comments `7374418579`, `7378160261`); `pr-489` `replay` (`8afc70903`, `postfiat-wan-devnet-2`, 2,259 blocks, `snapshot_exported = "not recorded"`, `scripts/release-replay-check`) | Filed under `validator-service` (owns `crates/node`); `[assurance]` undeclared. Pre-squash `8afc70903` tree != `main` squash `39fcd3794` (5 files, 1 in scope via PR #488 `8564eb18d`); 1/6 files stale on `main`, `unverified` if branch absent. |
| `dex`, `wallet` | none | `never reviewed` (`dex` has `[code].paths = []`, failing closed on `code-review`). |

## 6. Limits

- **L1:** Each method proves only its tier; multi-package `[[proofs]]` components are checked per record.
- **L2:** Checker validates schema and git diffs, not report depth, `independent = true` truthfulness, or post-fix re-reads.
- **L3:** `discover_circuit_gates` catches literal `create_gate("...")` only (not lookups, copy constraints, macros, or non-Halo2 circuits).
- **L4:** Local checks cannot detect edits to frozen records, deleted audit files, or squash-merged `failed` commits (`CODEOWNERS` and PR review required).
- **L5:** Code staleness tracks `[code].paths`, not `[code].keywords` (e.g., `crates/execution/src/market_policy.rs` for `navcoin`).
- **L6:** Policy floors enforce `core = true → spec-fact-check` and Halo2 `create_gate → constraint-soundness`; consensus/funds `code-review` and non-Halo2 circuits need second-reader review.
- **L7:** CI runs non-strict until components ratchet in via `--strict --component <id>`; public text is not exploit-scanned (keep live-chain issues off this public repo until patched).
- **L8:** `closed_by` checks ancestry of `HEAD` (on unmerged PR branches this includes pre-squash commits; squash-merged PRs must record `main`-reachable closing commits after merge or leave `closed_by = []` when closed counts are unrecorded). Squash-merge tree equality is verified manually; absent `reviewed_commit` warns in plain mode and errors under `--strict` (scoped by `--component`), so pre-squash backfills on pruned branches must be retired or tag-preserved before `--strict`.

## 7. Open items

All 23 manifests have empty `owner` at `558be763f`.

- **O1:** Declare `[assurance] required` on the remaining 18 manifests and confirm consensus/funds `code-review` and non-Halo2 circuit requirements.
- **O2:** Replace the 23 unbackfilled manifest PR reviews (#435–#440, #442–#458, merged `2026-12-02T12:00:52Z`–`53Z`, missing reviewer ids and counts) with independent `spec-fact-check` records.
- **O3:** Independently re-verify `signatures` (`1d955f995`) and `navcoin` (`d022ed67b`, merged `c18af5593`) specs.
- **O4:** Ratchet assured components into `--strict --component <id>` CI, add `CODEOWNERS` on `superstructure/*/audits/`, and enforce independent PR review in branch protection.
- **O5:** Backfill `model-proof` records for the 17 Lean packages with `lean-check.toml` across 19 components (20 components declare 23 `[[proofs]]` entries across 18 `formal/lean/` dirs on `HEAD`; `formal/lean/PFSH02` on `pq-privacy` lacks `lean-check.toml`; 4 active packages exist on `main` until PR #429 merges).
- **O6:** Reconcile `superstructure/manifests` with `main`, file fresh records on `main` for PR #481 (`5bcbf38ab`), PR #482 (`e4acbce5c`), and PR #489 (`8afc70903`), and retire or tag-preserve the `e4acbce5c`/`8afc70903` backfills before `--strict` on `orchard`/`validator-service`.

## 8. Verification

```bash
python3 scripts/check-superstructure                                                       # CI mode (exits 1 on ERROR)
python3 scripts/check-superstructure --strict                                              # strict mode (exits 1 on ERROR or GAP)
python3 scripts/check-superstructure --strict --component signatures --component navcoin   # incremental strict mode
python3 scripts/check-superstructure --json                                                # structured JSON output
python3 scripts/test-check-superstructure.py -v                                            # 48 unit tests (R1–R14)
```
