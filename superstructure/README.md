# Component manifests

Each component of this repository declares itself here, in one small file. SuperStructure, the map of Post Fiat inside Task Node, reads these files. Nothing about a component has to be guessed from file names.

## Layout

```
superstructure/
  product.toml              this repository as a product
  priorities.toml           ordered priority list for this repository
  <component-id>/
    component.toml          one component
    audits/
      <YYYY-MM-DD>-<method>-<slug>.toml   one review record per file
```

The folder name is the component's id.

## What a component declares

| Key | Meaning |
| --- | --- |
| `id`, `title`, `kind` | Its name. `kind` is `feature`, `module`, `service`, `library` or `tooling`. |
| `core` | `true` if safety or money rests on it. A core component must have a spec and either `[[proofs]]` or `proof_not_applicable`. |
| `owner` | The Task Node handle or `pf` address of the person responsible. |
| `visibility` | `community`, `team` or `restricted`. |
| `depends_on` | Other components it cannot work without, where the code does not already show it. |
| `[spec] path` | **The one spec document.** This is the document the Text Improvement Harness scores. |
| `[assurance] required` | List of assurance methods this component must hold (`spec-fact-check`, `code-review`, `model-proof`, `constraint-soundness`, `dishonest-input-test`, `replay`, `external-audit`, `performance-audit`). See `docs/specs/adversarial-review-process-v1.md`. |
| `[[kpi]]` | Operating measurement, source and maximum reading age. Health measurements set good and bad bounds. Informational measurements have no threshold. See the [KPI contract and collector](component-kpis.md). |
| `[[docs]] path` | Other documents: repair notes, designs, runbooks. |
| `[code] paths` | Folders that are this component's code. |
| `[code] keywords` | For a feature spread across folders: source files that name a keyword belong to it. |
| `[[proofs]] package`, `covers` | A Lean package, and which code paths its model is tied to. |
| `proof_not_applicable` | One plain sentence explaining why no formal model applies (for UI, runbooks, or tooling). A core component must declare either `[[proofs]]` or `proof_not_applicable`. |
| `[[verification]] path`, `kind` | An adversarial harness, a fuzz harness, or an evidence packet. |
| `[[live]]` | What runs it: a deployment record (`path`), a service (`unit`), or a contract (`address`, `chain`). |
| `[[posts]] url` | Published blog or research posts about it. |

## What a component does not declare

These are read from the tools and must never be typed in:

- its status, last change, open pull requests and test results;
- the harness score of its spec;
- whether its Lean package passes the checker;
- whether an audit record is stale (derived from git diff against `HEAD`);
- whether its services are running.

## Assurance requirements and audit records

Full rules are specified in `docs/specs/adversarial-review-process-v1.md`.

### `[assurance] required`

Every component declares which review methods it must pass:

```toml
[assurance]
required = ["spec-fact-check", "code-review", "constraint-soundness"]
```

Default policy:

- Every `core = true` component requires `spec-fact-check` (enforced as an `ERROR` if omitted from a declared `[assurance]` table).
- Every component that owns a Halo2 proof circuit (any non-test `.rs` file under `[code].paths` calling `create_gate("...")`) requires `constraint-soundness` (enforced as an `ERROR` if omitted, and every discovered gate name must appear in `[scope].gates`). A `model-proof` never substitutes for `constraint-soundness`.
- Every component with consensus or funds logic requires `code-review` on each change.

When `[assurance]` is omitted, `scripts/check-superstructure` falls back to `["spec-fact-check"]` for `core = true` components plus `["constraint-soundness"]` if Halo2 `create_gate(...)` calls exist in `[code].paths`, and emits a warning (plus a `GAP` on every undeclared component).

### `audits/<YYYY-MM-DD>-<method>-<slug>.toml`

Each review gets one TOML file under `superstructure/<component>/audits/`:

| Field | Format and rules |
| --- | --- |
| `component` | Must equal the component folder name. |
| `method` | One of `spec-fact-check`, `code-review`, `model-proof`, `constraint-soundness`, `dishonest-input-test`, `replay`, `external-audit`, `performance-audit`. Must match the filename. |
| `date` | `YYYY-MM-DD` calendar date (not in the future). Must match the filename prefix. |
| `title` | Non-empty short description. |
| `[scope] paths` | Non-empty list of clean repo-relative paths (no globs, `..`, `.`, `\`, leading `/`, or `//`), each existing at `reviewed_commit` in git (`ERROR` when `reviewed_commit` is in local git; degrades to a `warning` in plain mode and becomes an `ERROR` under `--strict` when `reviewed_commit` is absent from local git or outside a git repo). For component-level assurance, `spec-fact-check` must cover `[spec].path`, `code-review` requires non-empty `[code].paths` and a full baseline covering `[code].paths`, and `constraint-soundness` must cover every file defining a Halo2 `create_gate`. |
| `[scope] gates` | Required non-empty list of gate names for `constraint-soundness`. When two files share a gate name, each definition must be qualified as `<rel_path>::<gate_name>`. |
| `[scope] functions` | Required non-empty list of implementation function names for `model-proof`. |
| `reviewed_commit` | 7–40 lowercase hex characters. Pin a commit reachable from long-lived branches; for a squash-merged PR, pin the squash commit on `main` only if its tree equals the reviewed head's tree (`git rev-parse <sha>^{tree}`). |
| `reviewer` | Person handle, exact model identifier, or `"not recorded"` (no leading/trailing whitespace). |
| `reviewer_kind` | `"person"` or `"model"` (`"not recorded"` only when `reviewer = "not recorded"`). |
| `independent` | Boolean; `true` only if the reviewer did not author or co-author the reviewed artifact (same model family in another session is `false`; must be `false` when `reviewer = "not recorded"`). Optional `independence_note` (non-empty string) explains why when `false`. |
| `brief_sha256` | 64-character lowercase hex SHA-256 of the reviewer brief, or `"not recorded"`. |
| `started`, `finished` | UTC timestamp `YYYY-MM-DDTHH:MM:SSZ` (not in the future), or `"not recorded"`. |
| `result` | `"passed"` (zero open `blocker` and zero open `should-fix`), `"open"` (at least one open finding), or `"failed"` (withdrawn or rejected). |
| `[findings.open]`, `[findings.closed]` | Exact keys `blocker`, `should-fix`, and `nit`: non-negative integers in `[findings.open]`; non-negative integers or `"not recorded"` in `[findings.closed]`. |
| `closed_by` | List of 7–40 lowercase hex commit ids existing in local git and ancestors of `HEAD` (`ERROR` in non-shallow repos; on `main`, reachable from `main`); must be non-empty whenever numeric closed findings > 0. When a review closes as `passed`, the reviewer updates `reviewed_commit` to the closing commit they re-read; leaving `reviewed_commit` at the pre-fix commit warns and fails closed as stale. |
| `report` | Optional clean repo-relative path or valid `http(s)://` URL. Required on passed `constraint-soundness`, `dishonest-input-test`, `external-audit`, and `performance-audit` records. Forbidden (even `""`) when `detail = "withheld"`. |
| `detail` | Optional `"public"` (default) or `"withheld"`. A withheld record cannot have `result = "passed"`, carries counts only, and must omit `report` and `notes` (even empty strings). |
| `model_boundary` | Required for `model-proof`: states that implementation code and proof circuits are outside the model. |
| `lean_package` | Required for `model-proof`: clean path to a Lean package directory containing `lean-check.toml`. |
| `evidence_kind` | Required for `constraint-soundness`: non-empty list from `dishonest-witness-test`, `under-constraint-analyzer`, `extracted-constraint-proof`. |
| `[replay]` | Required for `replay`: `chain`, `from_height = 1`, `blocks` (positive integer), `snapshot_exported` (UTC timestamp not in the future, or `"not recorded"`), and `tool` (non-empty string, or `"not recorded"` on pre-process backfills). |

Public audit records must never describe how to use an unfixed weakness to take or create value or break privacy. Unknown keys and hand-written `stale` fields are rejected as `ERROR`s. Staleness is derived fail-closed from `reviewed_commit` against `HEAD` per method (`spec-fact-check` diffs `[scope].paths` plus `[code].paths`; `constraint-soundness` diffs `[scope].paths` plus circuit directories; `model-proof` diffs `[scope].paths` plus `lean_package`; other methods diff `[scope].paths`). For `code-review`, component assurance requires non-empty `[code].paths`, one full-scope baseline covering `[code].paths`, and a fresh independent `code-review` covering every file changed since that baseline. An open record on a required method always blocks that method from passing, and any open record on a non-required method with `blocker > 0` or `should-fix > 0` blocks `assured`; a newer `failed` record whose `reviewed_commit` is an ancestor of `HEAD` also blocks assurance, while an unmerged `failed` record emits a warning (confirm not squash-merged); `spec-fact-check`, `code-review`, `constraint-soundness`, and `external-audit` require `independent = true` and a recorded reviewer. Every component without an explicit `[assurance]` table emits a `GAP` and cannot be `assured`. Run `scripts/check-superstructure --strict --component <id>` to enforce zero `GAP`s on specific components incrementally.

### Checker output

Each component’s assurance line gives the audit count (`records`) and finding totals (`open`, `closed`), followed by `latest=<date>@<reviewed_commit> method=<method>`. Across all methods and results, the greatest record `date` wins. Equal dates use the lexicographically greatest audit filename. With no records, the line ends in `latest=none`.

In `--json`, each entry under `assurance` has `latest_review_date`, `latest_review_commit` and `latest_review_method`. All three are `null` for a component with no records.

## Rules

1. A pull request that adds a component adds its folder here.
2. A pull request that adds or replaces a spec updates `[spec] path`.
3. Every folder under `crates/` is claimed by one component.
4. Run `scripts/check-superstructure` before pushing. It fails with an `ERROR` on a malformed manifest, malformed audit record, or missing declared path (when an audit record's `reviewed_commit` is absent from local git or outside a git repo, `[scope].paths` existence degrades to a `warning` in plain mode and fails with an `ERROR` under `--strict`). It reports core components with no spec, core components with neither `[[proofs]]` nor `proof_not_applicable`, and required assurance methods without a current passed record as `GAP`s (failing only with `--strict`).

## Posts

A `[[posts]]` entry is the public address of a published post, exactly as the site serves it. Drafts and unpublished posts are not listed. `scripts/check-superstructure --check-urls` fetches each one and fails on any that does not answer.

## Priorities

`superstructure/priorities.toml` is the ordered priority list for the repository. The first entry is the top priority. Each entry has an `id`, a `title`, the `document` that defines it, the `components` it changes, an `owner`, and the Task Node `tasks` that carry it. An entry may also list `terms`: phrases that mark a commit, pull request or task title as work on that priority, in any repository. Links made that way are labelled as matched by title. The checker fails on a missing document, an unknown component or a malformed task id.

## Contributors, tasks and the feed

Nothing about people is typed here. Contributors are read from git history and GitHub. A Task Node task is linked to a component in one of three ways: the task id (`task_` followed by 32 hex characters) appears in a commit message or a pull request, the task's own brief names a pull request or commit, or a component lists it under `tasks = [...]` in its `component.toml`. Put `Task: task_...` on its own line in a pull request description and the link is made for you.
