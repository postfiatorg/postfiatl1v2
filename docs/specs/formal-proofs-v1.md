# Formal Proofs Specification v1 (Lean 4)

## In ten lines

1. **What it is for.** This part holds Post Fiat's machine-checked proofs: models written by hand in Lean 4, a language whose core program checks every step of a proof. Most models copy a piece of the node, the bridges or the wallet proxy. Some copy a written specification, one copies a Rust safety model, and PFSH02 formalizes the mathematics of the private-payment design. The part also holds the script and the CI job that check the models. It answers one question: when a page says "proved in Lean", what has been established?
2. **What it guarantees.** For each of the 18 checked packages, a green run means: every theorem was re-checked by Lean's core and follows from its stated hypotheses, with no unfinished proof and none but the three standard axioms; and every source-positioned, non-projection theorem statement, and every package-local definition those statements reach, equals the one recorded in the package. An executable-only definition can change with every fingerprint intact, and a hypothesis can carry the property a reader wants proved. CI did this for 670 theorems in run 47577907515 on pull request #429's test merge.
3. **What it does not guarantee.** Every model was written by hand, and nothing in CI ties a model to its code. A green run therefore says nothing about the code that runs. One test compares Rust with Lean on NAVCoin arithmetic. It does not run in CI.
4. **What the models record.** Ten fault cases, each with a theorem. Three FastPay faults were found with the model and three NAVCoin faults led to code changes. Two faults were already fixed when their models were written. Seven faults are fixed by three gated changes, each behind an activation height that no record shows as set on the chain that was read. One fault is fixed without a height, one by a newer contract, and one is kept.
5. **What is live.** No proof is "live" on a chain, because a proof is a document. The release recorded as running on `postfiat-wan-devnet-2` (`v0.5.0-devnet2`) contains the PFSH02 sources. It predates the checker, the 18 checked packages and the three gated changes, so the old rules run there.
6. **Where the packages are.** `main` holds five packages: PFSH02 and four checked ones. The other fourteen checked packages are not on `main`. They are on `superstructure/manifests`, the branch the map reads, and on branches made from it. Pull request #429 offers that branch to `main`.
7. **What CI checks and skips.** The job `lean-models` runs when a pull request, or a push to `main`, touches the proofs, the checker or the job file. The checker skips PFSH02, the post-quantum privacy mathematics, by name, and no CI job builds it. It has a build target, and the handoff of 25 November records a passing `lake build PFSH02`. Its statements are not pinned and it has no automated package axiom audit or kernel replay. This spec did not build it.
8. **What is not built.** A check required before a merge, a record that ties a proof to the code it was written from, and a review procedure that anyone must follow (Section 2.4).
9. **The published posts.** Two posts of 2026-11-30 describe this work. The protocol post agrees with the checker on what the four packages on `main` prove. Section 10 lists six discrepancies with the repository (not exhaustive). The largest: it describes four test suites that compare the Rust and Solidity with Lean. The repository holds one, for NAVCoin arithmetic. The tutorial's example is its own.
10. **The new chain.** The checker, the job and the packages do not change with the new genesis. The new devnet is the present node with three changes (state held by key, compact votes, root-key accounts). FastPay keeps its fast path and nothing is removed. The three changes touch code that several models were written from, no existing review record ties these models to those paths so no tool flags the drift today, and none of the new-chain properties has a proof here. Two of the three gated changes can be set in genesis today; the third has no genesis field (Section 14).

**Status:** As the code is, at the two commits named below. This is not a design document. Where nothing enforces a rule, the rule says so. Second revision, 2026-12-06, after an independent fact-check (Section 17).
**Version scope:** `public/main` at `3e0eeaffd` (2026-12-06). On it: the checker `scripts/check-lean-formal-proofs`, the workflow `.github/workflows/lean-formal-verification.yml`, the PFSH02 package and four checked packages (`bridge-finality`, `consensus-v2`, `fastpay-v3`, `navcoin-vault`). The `superstructure/` folder with its checker `scripts/check-superstructure` and fourteen more checked packages are on `superstructure/manifests` at `a18687648` (2026-12-05) and on other public branches descending from it. Pull request #429 offers that branch to `main`. This spec is proposed in pull request #563 against `a18687648`. The checker and `CODEOWNERS` are byte-identical on both branches. The workflow differs only by a `concurrency` block that `main` has (#557). `navcoin-vault` is not identical: 87 theorems on `main`, 103 on `superstructure/manifests`. Line numbers are for these two commits; workflow line numbers are for `superstructure/manifests`, and lines inside `jobs:` are six higher on `main`.
**Component:** `formal-proofs` (`superstructure/formal-proofs/component.toml`)
**Code:** `scripts/check-lean-formal-proofs` (1,306 lines of Python with one embedded Lean program), `.github/workflows/lean-formal-verification.yml`, `scripts/check-superstructure`, `.github/workflows/superstructure.yml`, `.github/CODEOWNERS`, the two pin files `formal/lean/lean-release.sha256` and `formal/lean/lean4checker.sha256`, and the eighteen `formal/lean/*/lean-check.toml` files.
**Last runs:**
- CI, `superstructure/manifests`: job `Lean models build and are axiom-clean`, run 47577907515, 2026-12-05, through pull request #429. It checked the test merge `5d566bb7e` of `a18687648` into `ed1ec35fb`. 18 packages, 670 theorems, 1,810 definitions. Self-test 46 of 46.
- CI, `main`: the same job, run 47595096531 on `3e0eeaffd` (2026-12-06). 4 packages, 377 theorems, 1,114 definitions. Self-test 46 of 46. The run before it was 46772484837 on `52a15182a` (2026-12-01). The 50 commits between the two touched no Lean source; #557 touched the workflow file, which started the new run.
- Local, 2026-12-06, on the proof files of pull request #563: the same 18-package result, and the self-test 46 of 46. A local run is weaker evidence than a CI run (Section 4.2).
- Not run for this spec: PFSH02; the Rust-against-Lean test of Section 8.

## 1. What this part does

Other parts attach a Lean package to themselves as evidence. This part owns the rules a package must meet, the script that enforces them, the pinned tools the script runs, the CI job that runs the script, and the plain-words sentences that say what each package means.

Four words carry a fixed meaning in this spec. A **model** is a set of Lean definitions and theorems written by hand. Most were written from the Rust, Solidity or JavaScript. Some were written from a written specification, `fastswap-model` from a Rust safety model, and PFSH02 from the mathematics of a security document. A **theorem** is a statement about a model that Lean's core has checked. A **checked package** is one folder `formal/lean/<name>/` holding a model, its theorems and a file `lean-check.toml` that records them. PFSH02 sits at the root `formal/lean/` with no `lean-check.toml`. The **map** is the picture of the code base that reads the `superstructure/` folder, and it reads that folder from the branch `superstructure/manifests`.

### 1.1 Limits of the guarantees, stated first

1. **A pass is about the model, not the running code.** Nothing extracts a model from the code, and nothing in CI runs the two against each other. If the code changes, the model does not change and the checker still passes. Section 8 gives the one test that compares them. The checker's last line is `This does not verify the Rust or Solidity code.` (F4)
2. **A pass does not say a theorem is worth having.** The checker confirms that each statement is proved and that its digest equals the one recorded at the same commit. It does not judge whether a statement is strong, whether its hypotheses can be met, or whether a hypothesis already contains the property a reader wants proved. Each package README lists what its model leaves out. Those lists are written and read by people.
3. **"Unchanged" means "equal to the record at this commit".** The checker compares a statement's digest with `lean-check.toml` in the same commit and with no earlier commit. A statement and its digest can change in one pull request and still pass (Section 3.4).
4. **PFSH02 is checked by nothing automatic.** It needs the large maths library Mathlib, so the checker skips it by name and no CI job builds it. Its README states that every theorem compiles with no `sorry` and no custom axiom. A text search of the sources supports that. The handoff of 25 November records one passing build. There is no pinned statement, no automated package axiom audit and no kernel replay. (F3)
5. **Nothing requires a check before a merge.** On 2026-12-06 `main` and `superstructure/manifests` have no branch protection and no rulesets. `Lean models build and are axiom-clean` is not a required check. `.github/CODEOWNERS` names an owner for the checker, both pin files and every `lean-check.toml`, and a review by that owner is not required. (F2)
6. **A green run belongs to a commit, not to a branch.** The job runs only on a commit that touches its three paths (R14). A later commit inherits the last result and has no run of its own. For a pull request, GitHub runs the job on a test merge of the branch, so the run's commit is not the branch head.
7. **A local run is weaker than a CI run.** It does not check the digests of its own tools (Section 4.2).
8. **The plain-words sentences are checked for names only.** A sentence about what a package rules out, or about a fault it found, must name a pinned theorem. Whether the sentence says what the theorem says is decided by a reader. (F8)
9. **Lean's own library is trusted.** The kernel replay re-checks each package module's own declarations. It does not replay `Init`, which comes from the pinned Lean release.

### 1.2 Out of scope

- The rules of the code each package is a model of. They are in the spec of the part the package is attached to.
- The PFSH02 mathematics. See `formal/lean/README.md` and `docs/security/peel-binius-shielded-pq-payments.md`.
- Halo2 and Orchard circuits, the Rust and Solidity test suites, the fuzz harnesses and the SP1 guest programs.

## 2. Rules

"The checker" is `scripts/check-lean-formal-proofs`. Line numbers without a file name are in it. "Self-test case" quotes a label from `self_test` exactly. A rule marked **convention** is enforced by no tool. The last five rules name what is not built, or only partly.

### 2.1 What a package is and what "checked" means

| # | Rule | Enforced by | Test |
| --- | --- | --- | --- |
| R1 | **Layout.** Every `.lean` file and every lakefile under `formal/lean` is inside a package `formal/lean/<name>/` that holds a `lakefile.toml`, or belongs to the excluded root package (`lakefile.toml`, `PFSH02.lean`, `PFSH02/`). The walk skips `.lake` and `.git`. A lakefile nested inside a package is refused. A run that finds no package fails. | `check_layout` (`:874`), `discover` (`:896`), `check_all` (`:911`) | Self-test cases `package nested one level deeper (axiom + sorry) -> layout`, `loose .lean file in a directory with no lakefile -> layout`, `nested lakefile inside a package -> layout`, `zero packages -> fail` |
| R2 | **Contents.** A package holds `lakefile.toml` (R3), `lean-toolchain` (R4), `lean-check.toml` and its sources. `lean-check.toml` has a non-empty `[theorems]` table, a `[definitions]` table that may be empty, and only the keys `theorems`, `definitions`, `executables` and `allow`. The checker reads it before the eight gates. | `load_manifest` (`:246`), `_validate_fingerprint_table` (`:227`) | `missing manifest file -> manifest`. An empty `[theorems]`, an unknown key and a malformed digest: no test |
| R2a | **README.** A package has a `README.md` that names the commit its model was written from, the assumptions built into its theorems and the checks in the code that the model leaves out. All 18 have one. | Nothing. **Convention.** | No test |
| R3 | **No dependencies and few build options.** `lakefile.lean` is refused because it is executable code. `lakefile.toml` may use only `name`, `version`, `description`, `defaultTargets`, `lean_lib`, `lean_exe` and `leanOptions`. `[[require]]` is refused. A `[[lean_lib]]` may use only `name`, `roots`, `globs`; a `[[lean_exe]]` only `name`, `root`. An option under `leanOptions` must be one of six names (`warningAsError`, `autoImplicit`, `relaxedAutoImplicit`, `maxHeartbeats`, `maxRecDepth`, `synthInstance.maxHeartbeats`) or start with `linter.`. The value is not checked (finding F7). Two packages on `superstructure/manifests` set `warningAsError = true`, one of which (`fastpay-v3`) is on `main`. If `lake-manifest.json` exists, its `packages` list must be empty. | `check_lakefile` (`:316`) | `local path dependency carrying an axiom -> lakefile policy`, `lakefile.lean present -> lakefile policy`, `leanOptions debug.skipKernelTC in lakefile.toml -> lakefile policy`, `moreLeanArgs in lakefile.toml -> lakefile policy` |
| R4 | **Toolchain.** `lean --version` must report the version in the package's `lean-toolchain`. All 18 pin `leanprover/lean4:v4.20.0`. Binding in CI; see Section 4.2 for a local run. | `check_toolchain` (`:295`) | `toolchain pin differs -> toolchain` |
| R5 | **Source scan.** Outside comments and strings, no source file contains any of 16 tokens: `sorry`, `admit`, `axiom`, `native_decide`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`, a `debug.` option, `elab`, `macro`, `syntax`, `run_cmd` (also `run_elab`, `run_meta`, `run_tac`), `#eval`, `initialize`, `addDecl` (also `addAndCompile`). No file imports a module from outside the package except `Init` and its submodules. An `[[allow]]` entry in `lean-check.toml` with exactly `file`, `token` and `reason` permits one token, or one `import:<Module>`, everywhere in one file. No package uses one. | `check_sources` (`:360`), `strip_comments_and_strings` (`:151`), `FORBIDDEN` (`:84`) | Nine tokens have a scan case of their own: `sorry`, `admit`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`, `axiom`, `macro`, `#eval`. The outside-import rule has two: `import Lean in a model module -> source scan` and `path dependency, lakefile gate off -> import scan`. One allow-listed case must pass: `allow-listed macro (reviewed entry) passes`. Seven tokens have no scan case of their own: `native_decide`, a `debug.` option, `elab`, `syntax`, `run_cmd`, `initialize`, `addDecl`. Four of them still occur in the self-test: `native_decide` is caught by the axiom audit in two cases, a `debug.` option is reported in the `skipKernelTC` scan case and refused as a lakefile option in another, and the combined `SNEAKY_MODULE` case reports `elab` and `addDecl` while its assertion checks for the forbidden import. `syntax`, `run_cmd` and `initialize` occur in no case (F10) |
| R6 | **Build with warnings as errors.** `lake build --wfail` succeeds. A module the default targets did not build is then built by name, also with `--wfail`. | `check_build` (`:383`) | `sorry, scan off -> build --wfail`, `module not imported by the root, scan off -> build --wfail`, `false theorem -> build` |
| R7 | **Axiom audit.** For every declaration in every module, Lean is asked which axioms it depends on. A theorem, and any declaration that is not a compiler-generated artifact, may depend only on `propext`, `Classical.choice` and `Quot.sound`. `sorryAx`, `Lean.ofReduceBool` (behind `native_decide`) and any package axiom are refused. The one exception lets a compiler-generated auxiliary declaration, which has no source position, use Lean's internal compiler axioms. A declaration with no source position must have a package ancestor with a position, or be a Lean-internal or macro-scoped name. | `audit_axioms` (`:694`) and the Lean program `AUDIT_TEMPLATE` (`:398`) | `sorry, scan+wfail off -> axiom audit`, `custom axiom, scan off -> axiom audit`, `native_decide, scan off -> axiom audit`, `non-standard axiom in a def, scan off -> axiom audit`, `reviewer bypass, scan off -> audit (declaration without source position)`, `path dependency, lakefile+scan off -> axiom audit` |
| R8 | **Kernel replay.** `lean4checker` re-checks with the Lean kernel every declaration of every module, from the compiled `.olean` files, and must report each module by name. For each module it starts from the module's imports and re-adds the module's own declarations; constructors and recursors must equal the ones the kernel generates. It runs without `--fresh`, so `Init` and any explicitly allowed external imports are trusted (no checked package uses an external-import allowance). Its own README calls it a tool to detect "environment hacking", not an external verifier. | `kernel_replay` (`:788`), `find_lean4checker` (`:774`) | `reviewer bypass, scan+audit+manifest off -> lean4checker kernel replay` |
| R9 | **Fingerprints.** `[theorems]` maps every user-written theorem that has a source position and is not a projection to the SHA-256 of its statement. `[definitions]` maps every package-local definition those statements reach, directly or through other declarations, to the SHA-256 of its canonical form. Both tables must equal what the compiled package gives: no name missing, no name extra, no digest different. | `check_manifest` (`:806`); digests from `canonThmType` (`:568`) and `canonDecl` (`:571`) | `weakened theorem conclusion (: True := trivial) -> fingerprint mismatch`, `added vacuous hypothesis (_h : False) -> fingerprint mismatch`, `mutated directly-referenced model def -> definition fingerprint mismatch`, `mutated referenced structure field -> definition fingerprint mismatch`, `mutated 2-hop transitive model def -> definition fingerprint mismatch`, `mutation after U+2028 line separator in theorem type -> fingerprint mismatch`, `proof-body refactor + alpha-renaming theorem binders passes`, `valid but unlisted theorem -> manifest set`, `listed name missing from package -> manifest set`, `duplicated name in manifest -> manifest` |
| R10 | **Executables.** Every executable named in `executables` runs with `lake exe` and exits 0. All 18 name one. | `run_executables` (`:829`) | `listed executable fails -> executables` |
| R11 | **All or nothing.** One failed package fails the run with exit code 1. A full check run prints a `NOT CHECKED:` line for each excluded directory that has a lakefile (`--self-test` and `--print-theorems` have different output). | `check_all` (`:911`), `main` (`:1287`), `EXCLUDED` (`:76`) | Every rejected full-run case goes through `check_all` |

A package is checked when R1 to R10 pass for it in one run.

### 2.2 Pins and continuous integration

The workflow is named `lean-models` and has one job, whose id is also `lean-models`. GitHub shows the job under its display name, `Lean models build and are axiom-clean`.

| # | Rule | Enforced by | Test |
| --- | --- | --- | --- |
| R12 | **Lean release.** CI installs Lean from `lean-4.20.0-linux.tar.zst` and checks it with `sha256sum -c formal/lean/lean-release.sha256`. | Workflow step "Install Lean from the pinned release tarball" (`.github/workflows/lean-formal-verification.yml:32`) | No test |
| R13 | **Kernel checker.** CI takes the `lean4checker` commit from the file name in `formal/lean/lean4checker.sha256`, which is `aeaca0f19e8ff3ab8e0c98a52985cba7dcfb2234`, checks the source tarball against that file, and builds it. The checker refuses to run if that file exists and names another commit. | The workflow step at `.github/workflows/lean-formal-verification.yml:41`; `find_lean4checker` (`:774`) for the commit string only | No test |
| R14 | **When the job runs.** The workflow `lean-models` runs on a pull request, and on a push to `main`, in both cases only when the change touches `formal/lean/**`, `scripts/check-lean-formal-proofs` or the workflow file. A change to Rust, Solidity or JavaScript does not start it. A push to `superstructure/manifests` does not start it either; a pull request does. On `main` since #557, a newer push to the same pull request cancels that pull request's older run. A run on `main` is never cancelled. | Workflow `on:` block (`:7`) and `concurrency` block (on `main`) | No test |
| R15 | **What the job runs.** After checkout: install Lean (R12), build `lean4checker` (R13), run the checker on every package (R1 to R11), run the self-test (R16). The limit is 60 minutes. | Workflow (`:24`) | No test |
| R16 | **Self-test.** The self-test copies a package to a temporary folder, injects one violation and requires the checker to fail with a named message. It has 46 cases. Four must pass and 42 must be rejected. Many switch off earlier gates to show that a later gate catches the same violation. | `self_test` (`:991`) | It is the test |

### 2.3 Attaching a package to a part, and saying what it means

These rules are enforced by `scripts/check-superstructure`, which exists only on `superstructure/manifests`. An attachment is a structural declaration. The checker counts it and checks the theorem names in its claims. Whether a part is assured is decided separately, by its review records. A part is **assured** when its manifest declares its required assurance methods, each of them has a passed review record, and no record has an open blocking finding. A **gap** is one missing piece of that. For a proof-build result, cite a Lean run and the commit it checked.

| # | Rule | Enforced by | Test |
| --- | --- | --- | --- |
| R17 | **Attachment.** A part attaches a package with a `[[proofs]]` entry in its `component.toml`: `package` is the package path and `covers` says which code the model was written from and what it leaves out. A supplied path must exist, or it is an error. A part whose `core` is `true` and that has no entry with both fields and no `proof_not_applicable` gets an assurance gap. The default run passes with that gap. A part that declares both an entry and `proof_not_applicable` gets an error. | `scripts/check-superstructure:1312` to `:1334` | No test in `scripts/test-check-superstructure.py`. Checked by hand on 2026-12-06: a missing path and both declared each give an `ERROR` |
| R18 | **Meaning in plain words.** A `[[proofs]]` entry has three lists, and each may be left out or empty. `rules_out` names an outcome the proofs exclude. `found` names a fault the model found. `not_covered` names something the proofs do not show. Every entry needs a non-empty `says`. A `rules_out` or `found` entry must name at least one theorem, and every named theorem must be a key of `[theorems]` in that package's `lean-check.toml`. A `not_covered` entry must set `checked_by` to `tests` or `nobody`. The sense of `covers` and of each `says` is not checked. | `scripts/check-superstructure:1337` to `:1360` | No test in `scripts/test-check-superstructure.py`. Checked by hand on 2026-12-06: an unknown theorem name, an empty theorem list and a wrong `checked_by` each give an `ERROR`; a changed sentence with the name kept gives none |
| R19 | **An unchecked package makes no positive claim.** A package without `lean-check.toml` pins no theorem, so a `rules_out` or `found` entry that names one of its theorems is an error. PFSH02 is attached to `pq-privacy` with four `not_covered` entries and nothing else. | `scripts/check-superstructure:1341` to `:1360` | No test |
| R20 | **Status is read, not typed.** A `component.toml` does not record whether its package passes. That is read from the checker. | Nothing. **Convention.** | No test |

### 2.4 What is not built, or only partly

Section 13 gives the evidence for each of these.

| # | Rule | Status |
| --- | --- | --- |
| R21 | **A link between a model and its code.** | Not built. One hand-run test covers NAVCoin arithmetic (Section 8). F4 |
| R22 | **A check required before a merge.** | Not built. F2 |
| R23 | **A check of PFSH02.** | Not built. F3 |
| R24 | **A notice when code changes under a model.** | Partly built. The manifest checker marks a passed review record stale when a file in its scope changes after the reviewed commit, and a `model-proof` record also watches its Lean package. It marks the `bridge-core` spec review stale today. No `model-proof` record exists, so no proof is tied to the code it was written from. A stale mark also cannot say whether a proof still applies. F4 |
| R25 | **A review procedure that anyone must follow** for a changed statement, a changed digest, an `[[allow]]` entry or a new Lean version. | Not written as a required procedure (Section 12). O6 |

## 3. How the gates work

### 3.1 Order of the gates

Each run checks the layout once. For each package it loads `lean-check.toml` and runs eight gates in this order: `lakefile`, `toolchain`, `source_scan`, `build`, `axioms`, `kernel_replay`, `manifest`, `executables`. The first failure stops that package. The other packages still run.

The gates overlap on purpose. The source scan is fast and gives a line number, but it reads text and text can be disguised. The axiom audit reads the compiled environment, which cannot be disguised by spelling, but the environment can hold a declaration the kernel never checked. The kernel replay closes that hole.

### 3.2 One attack, three gates

The self-test module `SNEAKY_MODULE` (`:941`) is a deliberate attempt to get a proof of `False` past the checker. It defines a command with `elab` that builds the names `bad` and `debug.skipKernelTC` from split strings, switches kernel checking off, and adds a theorem `bad : False` whose proof term is `True.intro`. It then states `theorem everything_false : False := bad` and lists it in the manifest.

| Gates switched off | Gate that rejects it | Message the case checks for |
| --- | --- | --- |
| none | source scan (R5) | `import Lean` |
| source scan | axiom audit (R7) | `has no source position` |
| source scan, axiom audit, manifest | kernel replay (R8) | `(kernel) declaration type mismatch` |

In the first row `check_sources` also reports `elab` and `addDecl` (the self-test log prints the first two lines, `import Lean` and `elab`). The third row is the reason R8 exists. The manifest gate is switched off there too because it reads the same audit program as the axiom audit. That leaves the kernel replay as the only gate that can reject.

### 3.3 Fingerprints

The checker compiles `AUDIT_TEMPLATE` against the built package. For each user-written theorem it encodes the statement, as the kernel holds it, into a canonical string and hashes it with SHA-256.

- Binder names and metadata are dropped, and universe parameters are numbered by position. Renaming a bound variable changes nothing.
- The statement is hashed. The proof is not. A proof may be rewritten freely.
- A theorem is keyed by the name a user sees. Example: `"NavcoinVault.primary_split_redemption_par_extracts_profit" = "8b98636df85f1b815b2a49c056300d8a0532ccac1b1fa0579220cb70e077e68e"` in `formal/lean/navcoin-vault/lean-check.toml`.
- A definition is hashed in full: kind, type and, for a `def`, its body. The checker starts from every package constant named in a pinned statement and follows references through types, values, constructors and recursor rules, staying inside the package.

The fixture `FP_FIXTURE_MODULE` (`:958`) holds a theorem `model_safe (s : ModelState) (h : s.limit = 0) : hop1 s = 1`. The self-test edits it one at a time:

| Edit | Result |
| --- | --- |
| Replace the statement with `theorem model_safe : True := trivial` | Rejected: `theorem fingerprint mismatch` |
| Add a hypothesis that can never hold: `(_h : False)` | Rejected: `theorem fingerprint mismatch` |
| Change the statement after a `U+2028` line separator inside a string in its type | Rejected: `theorem fingerprint mismatch` |
| Change `hop1` from `hop2 s.limit` to `hop2 s.limit + 0` | Rejected: `definition fingerprint mismatch` |
| Change the field `tag : Nat` of `ModelState` to `tag : Bool` | Rejected: `definition fingerprint mismatch` |
| Change `hop2`, which the statement reaches only through `hop1`, from `x + 1` to `1 + x` | Rejected: `definition fingerprint mismatch` |
| Rename the binders and rewrite the proof | Passes |

### 3.4 What fingerprints protect against, and what they do not

They protect against one thing: **a statement or a model definition changing without the change appearing in `lean-check.toml`.** The diff of `lean-check.toml` then shows every such change.

They do not protect against:

1. **A change made together with its digest.** An author who edits a statement and its digest in one pull request passes. The protection is a reviewer who reads the digest diff, and that review is not required (R22, R25).
2. **A statement that was weak when it was pinned.**
3. **A model that does not match the code.** The digest is of the model.
4. **A definition no pinned statement reaches.** A function used only by an executable, or only inside a proof, is not in `[definitions]`. It can change with every fingerprint intact.
5. **The meaning of `Init`.** Core definitions such as `Nat` are fixed by the pinned Lean release.

## 4. What a green run establishes

### 4.1 The claim

When `lean-models` is green for a commit, these hold for each checked package on that commit:

1. The package built under `lake build --wfail`, with the `leanOptions` its lakefile declares (finding F7), and the declarations of each of its modules were then re-checked by the Lean 4.20.0 kernel through `lean4checker`.
2. No theorem depends on any axiom except `propext`, `Classical.choice` and `Quot.sound`.
3. The set of source-positioned, non-projection theorem statements, and of the package-local definitions they reach, is exactly the set whose digests are in `lean-check.toml` (executable-only definitions are not pinned).
4. The package has no dependency outside the Lean release.
5. The Lean binary and the `lean4checker` source matched their pinned SHA-256 digests.

Nothing else is established. Later commits with identical proof inputs have prior CI evidence only, not a direct run of their own.

The trusted base is: the Lean 4.20.0 kernel and its `Init` library, the `lean4checker` source at the pinned commit, the checker script, GitHub's runner, and the reader's own reading of the theorem statements and hypotheses.

### 4.2 CI run and local run

| Point | CI | Local run |
| --- | --- | --- |
| Lean binary | From the release tarball, digest checked (R12) | Whatever `lean` is on `PATH`, or `~/.elan/bin`. No digest check |
| Toolchain gate (R4) | Binding. One Lean is installed | The gate calls `lean --version` in the package folder and compares the answer with the pin. Under `elan` the package's own `lean-toolchain` normally selects the toolchain, so the gate compares the pin with itself. An `elan` override can select another toolchain, and the gate then fails |
| `lean4checker` binary | Built from the checked tarball (R13) | Whatever `LEAN4CHECKER` or `PATH` names. The script checks that the pin file names the commit (`:776`). It does not check the binary, and it skips the check when the pin file is missing |
| Missing `lean4checker.sha256` | The CI step fails | The script continues |

## 5. The packages

Counts are read from the files at `a18687648` and equal the CI output. "Lean files" includes `Main.lean`. "Attached to" gives each part and, in brackets, its counts of `rules_out` / `found` / `not_covered` entries. The four `not_covered` entries of PFSH02 are not in the total.

| Package | On `main` | Lean files | Theorems | Definitions | Executable | Attached to |
| --- | --- | --- | --- | --- | --- | --- |
| `bridge-finality` | yes | 5 | 59 | 377 | `bridge_finality_check` | `bridge-core` (6/1/8), `execution-and-state` (5/0/6), `solana-bridge` (4/0/7) |
| `consensus-v2` | yes | 11 | 136 | 229 | `consensus_v2_check` | `consensus` (5/2/5), `mempool-and-ordering` (6/2/4) |
| `crypto-provider` | no | 4 | 21 | 49 | `crypto_provider_check` | `signatures` (5/0/5) |
| `debug-shielded-pool` | no | 3 | 13 | 40 | `debug_shielded_pool_check` | `orchard` (5/0/5) |
| `dex-orderbook` | no | 3 | 6 | 30 | `dex_orderbook_check` | `dex` (5/0/5) |
| `execution-ledger` | no | 5 | 28 | 54 | `execution_ledger_check` | `execution-and-state` (6/0/6) |
| `fastpay-v3` | yes | 12 | 95 | 359 | `fastpay_v3_check` | `execution-and-state` (4/3/4), `fastpay` (5/3/7) |
| `fastswap-model` | no | 3 | 24 | 80 | `fastswap_model_check` | `fastswap` (5/0/5) |
| `identity-flags` | no | 3 | 10 | 33 | `identity_flags_check` | `identity` (5/0/4) |
| `message-protocol` | no | 4 | 14 | 57 | `message_protocol_check` | `message-protocol` (5/0/5) |
| `navcoin-reserve-proofs` | no | 6 | 39 | 43 | `navcoin_reserve_proofs_check` | `navcoin` (6/0/6) |
| `navcoin-vault` | yes (7 files, 87 theorems, 149 definitions) | 8 | 103 | 178 | `navcoin_vault_check` | `execution-and-state` (4/3/3), `navcoin` (7/3/6) |
| `network-framing` | no | 5 | 34 | 66 | `network_framing_check` | `networking` (5/0/5) |
| `pft-lock` | no | 3 | 7 | 31 | `pft_lock_check` | `pft-token-bridge` (5/0/5) |
| `pfusdc-vault` | no | 3 | 13 | 26 | `pfusdc_vault_check` | `pfusdc-bridge` (5/0/5) |
| `validator-signer-guard` | no | 3 | 23 | 65 | `validator_signer_guard_check` | `validator-service` (5/0/6) |
| `wallet-proxy-safety` | no | 4 | 33 | 67 | `wallet_proxy_safety_check` | `wallet-proxy` (6/0/6) |
| `weth-vault` | no | 3 | 12 | 26 | `weth_vault_check` | `shielded-funding` (5/0/6) |
| **Checked total: 18** | 4 | 88 | **670** | **1,810** | 18 | 23 entries: 119 / 17 / 124 |
| PFSH02 (the root package) | yes | 10 | not pinned | not pinned | none | `pq-privacy` (0/0/4). **Not checked** |

On `main` the four checked packages have 35 Lean files, 377 theorems and 1,114 definitions. The other fourteen are on `superstructure/manifests` and on branches made from it.

Every package README names the commit its model was written from: `cade001b` or `cade001b2` in four packages, `bf29d01d7` in thirteen and `ad33891d7` in one. No tool compares that commit with the current code.

### 5.1 Why PFSH02 is skipped

- **How.** `EXCLUDED` (`:76`) has one entry, the `formal/lean` root. `EXCLUDED_OWNS` (`:82`) lists its three paths. `discover` (`:896`) looks for packages only in subfolders, and prints the exclusion when the root has a lakefile. Every full check run prints `NOT CHECKED: formal/lean`.
- **Why.** Its `lakefile.toml` requires Mathlib `v4.20.0`. That breaks R3 and R5.
- **What it holds.** Ten Lean files and 2,856 lines. PFSH02 is the name of the mathematics in `docs/security/peel-binius-shielded-pq-payments.md`. The package also holds results for PFSH03, the current version of the private-payment scheme, which adds a spend authorization signed with ML-DSA-65. A text count finds 112 `theorem` and `lemma` declarations. A search with the checker's own comment stripper finds none of the 16 tokens in code.
- **What is known.** The lakefile has the build target `PFSH02`. `docs/status/handoff-2026-11-25.md` lists `lake build PFSH02` among the checks that passed after a merge that day. The text count is not a build, an automated axiom audit or a kernel replay. This spec did not build the package.

## 6. What each package rules out, found and leaves out

The sentences condense the `[[proofs]]` entries of the manifests, which the checker ties to pinned theorem names (R18). For this revision, each theorem named below was opened and its statement read against the sentence that cites it. Whether a model matches its code is not checked (F4). Every package has an entry saying that nothing checks that the running code matches the rules, so that one is not repeated. In the theorem names the package prefix is left out.

### 6.1 The four packages on `main`

**`bridge-finality`**: three models, written at `cade001b`, of the Ethereum receipt verifiers V1 and V2, of the export and refund lifecycle, and of the Solana deposit bridge. Headline theorem `v2_inductive_committee_ancestry_soundness` (`formal/lean/bridge-finality/BridgeFinality/VerifierV2.lean:855`).

- **Rules out.** In the model of the V2 contract as it stood at `cade001b`, and under the assumed SP1 proof predicates, every receipt the verifier accepts uses a committee proven from the anchor, and every recorded checkpoint has such a chain (`v2_inductive_committee_ancestry_soundness`). The same receipt or the same proof tag is never accepted twice (`v2_no_receipt_replay`, `v2_no_nullifier_replay`). The stored checkpoint height never moves backwards (`v2_tip_height_monotone`). An exported packet cannot be both delivered and refunded (`l1_export_refund_mutual_exclusion`). On a `BFT_CHECKPOINT` route with unverified replay off, L1 spendable supply plus the wrapped supply outstanding on Ethereum never exceeds the initial supply (`bft_route_cross_chain_supply_bound`). A Solana deposit is never credited twice (`solana_no_duplicate_deposit_credit`), and a deposit batch cannot add more coins than it claims (`solana_batch_cap_bound`).
- **In `found`.** One fault case, the tenth of Section 7 (known and fixed before the model existed).
- **Assumes.** The SP1 proof programs are sound (`ProofSound`, `HandoffProofSound`). SP1 is the zero-knowledge proof system the bridges use. The Ethereum events the chain reads are correct and final.
- **Leaves out.** The proof programs. Operator-run routes. The B24 contract set under `ops/b24-replacement/contracts`. Chain id, token code, size limits, the mint pause and the per-packet cap. Most non-zero field checks on a receipt. Overflow. A stale committee at a particular height cannot be stated in the model (`formal/lean/bridge-finality/BridgeFinality/VerifierV2.lean:444`).
- **The V2 contract has moved since.** On `main`, pull request #530 (`6f5704560`) makes the contract bind the starting authority to the recorded parent checkpoint and height, refuse to replace a recorded checkpoint's height or authority, and require a new checkpoint to extend the current tip. It also ties consuming a receipt to a mint or a cancellation. The model has none of these checks, and no theorem here covers them. Issues #372 and #373 are open.

**`consensus-v2`**: one model, written at `cade001b2` plus PR #367, of the prepare, precommit and timeout rules in `crates/ordering_fast/src/consensus_v2.rs`. Headline theorem `bft_commit_agreement` (`formal/lean/consensus-v2/ConsensusV2/Safety.lean:539`).

- **Rules out.** Two authentic precommit certificates for one height cannot commit different blocks (`bft_commit_agreement`). This holds inside a `SystemExecution`: every honest validator follows the modeled rules with ordered steps, each certificate's honest votes were signed before the certificate formed, honest validators accept only such certificates formed before their own step, and `2q > n + f` with at most `f` faulty validators. A validator that follows the rules signs at most one prepare vote, one precommit vote and one timeout per view (`honest_prepare_unique`, `honest_precommit_unique`, `honest_timeout_unique`). Its record of what it signed never moves backwards (`HonestStep.preserves`). For a nonempty committee, two duplicate-free quorums of at least `floor(2n/3)+1` validators share at least one validator that is not faulty, when at most `floor((n-1)/3)` are (`bft_quorum_intersection_honest`). Under the merged timeout rule, among the highest-ranked reports, the selector picks the smallest certificate ID when all name the same block, refuses distinct blocks at that rank, and preserves the released result whenever the released rule accepted (`highestTimeoutQcFixed_some_spec`, `highestTimeoutQcFixed_extends_strict`). Timeout votes are never refused when every certificate they report is backed by an authentic prepare certificate (`highestTimeoutQcFixed_ok_of_authentic_prepare_qcs`), and vote order cannot change the result (`highestTimeoutQcFixed_perm`).
- **In `found`.** Three fault cases, the first three of Section 7 (fault 3 was observed and fixed before the model existed). The package is attached to two parts, which is why the table shows two `found` entries for each: the `consensus` entry lists faults 1 and 2, and the `mempool-and-ordering` entry lists faults 1 and 3.
- **Assumes.** At most `f` faulty validators and `2q > n + f`. An honest validator's signature cannot be forged. Votes and certificates are causally ordered. All are hypotheses of the theorems.
- **Leaves out.** That the chain keeps producing blocks: end-to-end liveness is not proved. Signature checking and hashing. The older Cobalt code. Networking, timers, storage, restarts, changes to the validator set, the activation height, and the compact vote format that `main` has since #547.

**`fastpay-v3`**: one model, written at `cade001b2` plus PR #366, of the two versions of the FastPay recovery rules in `crates/execution/src/owned_transfer_recovery.rs`. Headline theorem `certified_payment_cannot_be_cancelled` (`formal/lean/fastpay-v3/FastPayV3/Attestation.lean:177`).

- **Rules out.** Under the fixed rules and the honest vote-and-attestation lock, a rival cancellation cannot cancel an overlapping certified payment (`certified_payment_cannot_be_cancelled`); an unrevealed order's own lock can still be cancelled after its reveal window closes. Two distinct orders that share an input version cannot both hold valid certificates (`cross_lane_exclusivity_bft`). Once an input version is fenced, a certificate that spends it is refused (`fenced_blocks_transfer_cert`, `fenced_blocks_unwrap_cert`), and two fences on one input version are the same fence (`no_conflicting_fences_for_ref`). A cancelled fence raises each spent object's version by one (`cancelled_fence_advances_version`), so the object can move again in a new version. The total of accounts, owned objects and burned fees never changes along a trace (`traceFixed_conserves`). A timely valid reveal for an applicable, unfenced order can be confirmed after the reveal window closes, if the reveal and fence tables have room and the theorem's other preconditions hold (`fixed_recovery_confirm_liveness`).
- **In `found`.** Three fault cases, numbers four to six of Section 7. Its README says the model helped find them.
- **Assumes.** At most a third of the validators are faulty, with the Rust quorum formula. The honest vote-and-attestation lock: an honest validator never signs both a vote for an order and a cancel attestation for a different lock on an overlapping input. The honest single-lock rule: no honest validator signs two distinct orders that share an input. Signatures cannot be forged.
- **Leaves out.** More than one committee. The switch from the old rules to the fixed ones. The validator lock table: its effect is assumed, not modelled. Signatures and hashes. Fee rules, the input-count cap, memos and the per-account coin cap. That the reveal and decision calls are ever made: the liveness theorem assumes both and gives no end-to-end progress guarantee.

**`navcoin-vault`**: three models, written at `cade001b2` plus PR #368: of the NAV floor, backing capacity and settlement rounding; of the route transitions; and of the per-source reserve. Headline theorem `computeBackingCapacityCeil_preserves_invariant` (`formal/lean/navcoin-vault/NavcoinVault/MarketPolicy.lean:433`).

- **Rules out, on `main` and here.** At one NAV, with a positive denominator, the redemption multiplier at most 10000 and the issue multiplier at least 10000, redeeming an amount in any number of parts debits no more reserve, and pays out no more, than one subscription of the whole amount (`primary_split_redemption_fixed_with_floor_base_value`). This is the corrected rounding rule. The computed NAV floor satisfies the backing invariant (`computeNavFloor_satisfies_backing_invariant`). A state that is backed stays backed after any mint up to the room published under the corrected rule (`computeBackingCapacityCeil_preserves_invariant`). Every finite sequence of modeled route transitions that succeeds ends in a valid route state (`steps_preserves_valid`), and the bridge transitions leave the authorized supply unchanged (`bridge_transitions_conserve_authorized_supply`). Under the corrected rule, a paused or value-disabled B23 facility mint is refused by a separate route-liveness check (`b23_credit_v1_refuses_unless_live`, `not_live_b23_credit_v1_blocks_supply_mint`).
- **Rules out, on `superstructure/manifests` only.** On a paused route every transition that needs a live route is refused (`paused_route_refuses_live_transitions`). Public and private redemption, source refund and return import do not read the pause flags (`exit_step_independent_of_liveness`). In the separate reserve model, a redemption that names a source draws only on that source's principal (`source_redeem_draws_only_on_named_source`).
- **In `found`.** Three fault cases, numbers seven to nine of Section 7. Its README says the model led to the three changes of PR #368.
- **Assumes.** The route transitions take the base value as an input, so they say nothing about rounding. The reserve model is not composed with the route model. The capacity theorem assumes that the starting state is backed. It does not prove the floor, and no mint checks the backing invariant.
- **Leaves out.** That the chain refuses a mint which would leave supply unbacked: no mint handler reads the capacity or checks the invariant. Overflow, replay, expiry, stale prices and signatures. Nonce, policy and pricing checks. The reserve proof and the Ethereum receipt proofs, which `navcoin-reserve-proofs` models.

### 6.2 The fourteen packages on `superstructure/manifests` and not on `main`

None of these has a `found` entry. Each is attached to one part. An empty `found` list records no discovery; it does not show that the code has no known defect.

| Package | Model of | Rules out, in the model | Leaves out |
| --- | --- | --- | --- |
| `crypto-provider` | The ML-DSA-65 signature check with a cache of 64 ready keys, and the `pf` address check, in `crates/crypto_provider` | On a cache that holds the right keys, the cached check gives the same answer as the plain one (`preparedVerify_eq_reference`). Preparing a key keeps the cache at 64 keys or fewer, with unique keys (`prepareKey_preserves_sound`). Four signing labels differ (`signature_contexts_pairwise_distinct`). A signed transaction carries an address in its one lowercase form only (`parseCanonicalAddress_rejects_noncanonical`) | That the signature scheme is secure. The other signing labels: the README says roughly 25 more, the manifest says 55 of 59. ML-DSA-87 and SLH-DSA, which the crate has and the model does not. Whether the checksum catches a mistyped address |
| `debug-shielded-pool` | The debug shielded pool in `crates/privacy`. Its gate in `crates/proofs/src/lib.rs` accepts five literal development chain IDs, `postfiat-wan-devnet` among them, and a 96-character lowercase hexadecimal genesis hash. The recorded chain, `postfiat-wan-devnet-2`, is not on the list, so the gate rejects it | The same note cannot be spent or migrated twice in any reachable state (`spendNote_rejects_reuse_reachable`). Spending cannot create or destroy value. The list of spent notes only grows (`reachable_nullifiers_mono`). Migrating a note marks it spent and lowers the source pool's unspent balance by the note's value (`migrateNote_preserves_wf_and_drops_value`) | Orchard itself: its pool accounting, spent-note list, value balance and circuit have no model. Balances asset by asset. A mint that fails halfway |
| `dex-orderbook` | Price comparison, the fill limit and cancellation in `crates/execution/src/fees_offer_planning.rs` | An order never fills at a worse price than its limit (`fillOffer_preserves_wf_and_price`). It never gives out more than it offered. A cancelled order cannot be filled or cancelled again (`cancelOffer_conserves_funds_and_blocks_reuse`) | The exact size of a fill. Matching against many orders and who goes first. Reserves, fees, expiry. The locked balance is a device of the proof; the Rust has no such record |
| `execution-ledger` | Plain PFT transfers and the fee for a rejected transaction, in `crates/execution` | A transfer cannot create or destroy PFT (`transfer_conserves_supply`). The same transfer cannot run twice (`transfer_rejects_replay`). A transfer is refused if the sender cannot pay (`transfer_rejects_insufficient_funds`). An accepted transfer leaves ordinary sender and recipient accounts at or above their 10-atom reserve; the historical fee-collector address `pffee000000000000000000000000000000000000` has a zero reserve (`transfer_updates_sender`, `transfer_preserves_recipient_reserve`). A rejected transaction's fee is claimed at most once: a receipt already marked `tec_` is never claimed (`fee_claim_tec_never_double_claimed`), and a claim that succeeded once is refused a second time (`fee_claim_no_replay_with_original_code`) | That burned fees are really gone: the burned total exists only in the model. Money held outside plain accounts. Signatures and parsing. Two-signer fee claims. Storage and the state root |
| `fastswap-model` | The FastSwap safety model in `crates/fastswap_model`, not the swap code that runs on the chain | For one modeled committee of at least four validators, within its Byzantine fault bound and with the consumed-input guard, two distinct conflicting swaps cannot both gather effects certificates (`fastswap_no_conflicting_effects_qcs`). A swap cannot be both confirmed and cancelled in a reachable state (`fastswap_reachable_no_conflicting_decision_qcs`). Effects require a confirmed decision certificate (`fastswap_effects_requires_confirm`) | Committee rotation, persistence and the execution of real swaps. Crashes and expiry. That a swap ever completes |
| `identity-flags` | The flag rule of `docs/specs/identity-flag-pipeline-spec-20261023.md`. The proofs restate the specification; no pipeline code is modelled | A flag requires an admissible two-owner classification that agrees and a strict profile that is not met (`flag_requires_admissible_model_and_strict_profile_failure`). Two owners with different bytes never produce a flag (`divergent_replay_never_flags`). Missing owner bytes never produce a flag (`missing_owner_bytes_never_flags`). Empty owner bytes never produce a flag (`empty_owner_bytes_never_flags`). An operator who meets the strict profile is never flagged (`strict_profile_met_never_flags`). In shadow mode no operator is held (`shadow_only_never_holds`). A sitting validator is never held, in binding mode too (`incumbent_never_held`) | The pipeline code. The full four-run replay. Whether the model's judgement about an operator is right |
| `message-protocol` | Pointer flags, the bytes to sign and recipient entries, in `docs/specs/message-protocol-v1.md` and the wallet proxy | A pointer carries exactly one visibility setting (`validPointerFlags_mutually_exclusive_visibility`). It holds either the message or a link, never both. The byte framing tells apart the version and the three signed byte strings when the version and the lengths are below 2^32 (`signingPreimage_injective`). In a valid sealed recipient entry the recipient-account field is empty (`sealed_wrap_hides_recipient_account`) | That the result about signed bytes covers every kind of message, or recipient anonymity elsewhere in an envelope. That the JavaScript checks the sizes inside a recipient entry. That it refuses a message with no visibility set. Encryption and signatures. The wire encoding. The badge rule is in the specification only: no code implements it |
| `navcoin-reserve-proofs` | The arithmetic of the reserve overlay in `crates/nav_reserve_protocol`, the witness size bounds and the fee spread in `crates/pftl_uniswap_proofs`, and the quorum threshold of `crates/ordering_fast` | The overlay sum succeeds exactly when the overlay value is not zero and the sum fits in 64 bits, and is then the exact sum (`overlayTotal_eq_some_iff`). A reserve packet whose overlay is larger than its own net assets is refused (`packetProofNetAssets_refuses_excess`). For a committee that is given, a vote count below `floor(2n/3)+1` is refused (`qcVoteCountAccepted_below_quorum_refused`). A witness is accepted only with 1 to 64 committee members and at most 64 ancestry steps (`witnessBoundsOk_bounds`). The spread guard accepts exactly 10000 to 10500 for issue and 9500 to 10000 for redeem (`spreadOk_iff`) | That the committee which signed is the real validator set. A count of signers does not verify a final block. Hashes. Signatures. The SP1 program and the Ethereum verifier contracts. About 30 field equalities in the receipt statement. The checkpoint bounds check: the model has the receipt form of the hash check. The overlay theorem tests the aggregate overlay total, not every constituent entry; the documented builder can emit a present overlay whose total is zero, which prevents submission (H7 of the reserve spec) |
| `network-framing` | Port assignment, message framing and the fault-injection tool in `crates/network` | A frame that verifies for one chain and payload verifies for no other chain with the same payload (`verify_binds_domain_and_payload`). Two nodes never share an address and port (`buildPeers_nodup_host_ports`). The fault-injection tool cannot invent messages (`applyFaultPlan_no_fabrication`) | SHA3-384 and the text that goes into it. The first result assumes that the hash and the encoding together separate two different payloads of equal length (`EqualLenPayloadHashInjective`); the package does not derive this from SHA3-384. The real network connection. Host name checks |
| `pft-lock` | The lock contract `PFTLockV1.sol` | The contract cannot pay out more than was locked (`releaseTokens_preserves_valid_and_marks_consumed`). The same withdrawal or burn cannot be released twice (`releaseTokens_rejects_replay_reachable`). Two locks never share a number | That a release matches a real burn. That what is locked stays within the token's fixed supply. That the PFT token is well behaved, which the proofs assume. The permit path and re-entry |
| `pfusdc-vault` | The vault contract `ERC20BridgeVaultV2.sol` | The same deposit cannot be recorded twice (`depositV2_rejects_replay_reachable`). The same withdrawal or burn cannot be paid twice. A paused vault takes no deposits and pays no withdrawals (`paused_blocks_deposit`). Only the owner can pause it or hand it on (`setPaused_rejects_non_owner`) | That pfUSDC in circulation is backed by the vault: the model has no pfUSDC supply. The proof check. The other bridge contracts. Re-entry and overflow. The withdrawal amount is a free input behind an assumed proof result, so no theorem ties a burn to an amount |
| `validator-signer-guard` | The consensus signing guard in `crates/node/src/validator_signer_guard.rs` | Once the guard has allowed a message for one signing family, height and view, it refuses any other message digest for that family, height and view, in every later reachable state (`guard_no_double_sign_reachable`). It refuses an older round (`guard_rejects_regression`), another chain (`guard_rejects_wrong_domain`) and every request after its record failed to save (`guard_rejects_when_poisoned`). Its allowance refills at eight steps a second up to 28,800 steps (`allowance_at_bounded`). That caps how far one request moves the guard's floor, not a validator's progress over time | Signatures that skip the guard: transport login, Task Node binding and block attendance. Separate families may sign different messages in one round, including different vote phases. The cross-phase check that the Rust runs. Restarts and crashes. The FastPay and FastSwap signing records. The table holds at most 512 families |
| `wallet-proxy-safety` | Access rules and admission in `wallet-proxy/server.js`, and the certificate outbox | A POST path or JSON-RPC method not on the public list requires authentication (`post_unclassified_requires_auth`, `rpc_nonpublic_requires_auth`). GET requests have their own list of sensitive paths. A proxy that listens outside the loopback needs at least one access token and a non-empty list of allowed sites (`nonloopback_requires_tokens_and_origins`). Local-session checks establish eligibility to issue a token from the modeled loopback host, loopback remote address and same-origin request fields (`local_session_forbidden_nonloopback_host`, `local_session_forbidden_nonloopback_remote`, `local_session_requires_same_origin`). Admitting one request never takes a user past the rate limit (`admission_preserves_valid`). A waiting certificate's ID cannot be reused for a different operation (`enqueue_rejects_pending_conflict`) | That the login check itself is done correctly, or that a token reaches the browser across the network. The two lists are fixed in the model. Reuse of a finished certificate's ID after its record is dropped: 7 days or the latest 1,024. Saving to disk. The connection layer and the job runners |
| `weth-vault` | The WETH vault contract `WETHBridgeVaultL1.sol` | The vault holds at least 1,000,000,000 wei for each pfETH atom owed, after every modeled step (`depositAtoms_preserves_valid_and_marks_seen`, `plainTransferIn_preserves_valid`). The total owed fits in 64 bits. The same deposit, withdrawal or burn cannot be paid twice. Pausing blocks the deposit and withdrawal functions (`paused_blocks_weth_deposit`, `paused_blocks_weth_withdrawal`), while anyone can still transfer WETH directly to the vault without creating an obligation (`plainTransferIn_preserves_valid`). Only the owner can pause it (`setPaused_rejects_non_owner`) | That a withdrawal matches a real burn. Handing the vault to a new owner. What happens to the money after it leaves the vault. The privacy of the shielded pool |

### 6.3 Where to read one theorem of each of the fourteen

| Package | One theorem that carries the main result |
| --- | --- |
| `crypto-provider` | `preparedVerify_eq_reference` (`formal/lean/crypto-provider/CryptoProvider/PreparedCache.lean:222`) |
| `debug-shielded-pool` | `spendNote_rejects_reuse_reachable` (`formal/lean/debug-shielded-pool/DebugShieldedPool/Notes.lean:471`) |
| `dex-orderbook` | `fillOffer_preserves_wf_and_price` (`formal/lean/dex-orderbook/DexOrderbook/OrderBook.lean:251`) |
| `execution-ledger` | `transfer_conserves_supply` (`formal/lean/execution-ledger/ExecutionLedger/Transfer.lean:311`) |
| `fastswap-model` | `fastswap_no_conflicting_effects_qcs` (`formal/lean/fastswap-model/FastSwapModel/Safety.lean:1556`) |
| `identity-flags` | `flag_requires_admissible_model_and_strict_profile_failure` (`formal/lean/identity-flags/IdentityFlags/Policy.lean:71`) |
| `message-protocol` | `signingPreimage_injective` (`formal/lean/message-protocol/MessageProtocol/Envelope.lean:105`) |
| `navcoin-reserve-proofs` | `quorumThresholdNat_gt_two_thirds` (`formal/lean/navcoin-reserve-proofs/NavcoinReserveProofs/Quorum.lean:72`) |
| `network-framing` | `verify_binds_domain_and_payload` (`formal/lean/network-framing/NetworkFraming/Framing.lean:133`) |
| `pft-lock` | `releaseTokens_preserves_valid_and_marks_consumed` (`formal/lean/pft-lock/PftLock/Lock.lean:199`) |
| `pfusdc-vault` | `depositV2_rejects_replay_reachable` (`formal/lean/pfusdc-vault/PfUsdcVault/Vault.lean:299`) |
| `validator-signer-guard` | `guard_no_double_sign_reachable` (`formal/lean/validator-signer-guard/ValidatorSignerGuard/Guard.lean:617`) |
| `wallet-proxy-safety` | `post_unclassified_requires_auth` (`formal/lean/wallet-proxy-safety/WalletProxySafety/AuthPolicy.lean:238`) |
| `weth-vault` | `depositAtoms_preserves_valid_and_marks_seen` (`formal/lean/weth-vault/WethVault/Vault.lean:181`) |

## 7. The ten faults and where each fix stands

"In the release" means: in the tag `v0.5.0-devnet2` (`9f04bf2a2`, 2026-11-28), the release recorded as running (Section 9). The tag contains the PFSH02 sources and lakefile. It predates the checker, the eighteen checked packages and PRs #366, #367 and #368. None of the three activation heights below is recorded as set on the chain that was read.

The ten rows are ten modeled fault cases. They are not ten discoveries and not ten observed chain incidents: fault 3 was observed on the devnet, and faults 3 and 10 were fixed before their models existed.

| # | Package | Fault | Theorem that records it | Fix | In the release | Rust or Solidity test of the fix |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `consensus-v2` | Under the released timeout rule, a height could get stuck: every group of timeout votes was refused. The rule's answer also depended on the order of the votes. The counterexample has four validators. | `bug1_every_quorum_deadlocks_highestTimeoutQc`, `bug1_highestTimeoutQc_order_dependent` | PR #367, a merged timeout rule from `consensus_v2_timeout_qc_merge_activation_height`. A new chain can set the height in genesis; the runbook recommends `1`. New-build SP1 finality guests select `MergeSameBlock` from height `1` (`CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS`), separate from validator activation. | No. Merged on `main`, not deployed or activated | `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4` |
| 2 | `consensus-v2` | A validator can time out and then still cast its final vote in the same view, so it refuses the next fresh proposal. | `bug2_timeout_then_precommit_stalls_next_view` | None. Kept. In the four-validator example the next view is lost and the view after it commits. No general bound on the delay is proved. Issue #375 is open | The behaviour is in the release | `timeout_then_same_view_precommit_costs_one_view_then_commits_n4` |
| 3 | `consensus-v2` | A proposer that signed a wrong block locked itself out of proposing the right one in that round. Observed on the devnet at heights 1701 and 1707 and fixed on 2026-11-20, before the model was written. | `pre_fix_reproposal_burns_vote_lock` | Commits `eb0981e71` and `f684e216a` (2026-11-20), no activation height | Yes | `a_spent_view_is_reported_before_a_required_reproposal` |
| 4 | `fastpay-v3` | A rival order could cancel a payment that already held a certificate. | `live_cross_lock_cancellation_exploit`, `live_cross_lock_cancel_before_reveal_window` | PR #366, fixed recovery rules from `fastpay_recovery_v2_activation_height`. A new chain can set the height in genesis. | No | `timing_attack_shadow_cancel_is_refused_after_activation`, `revealed_certificate_blocks_cross_lock_cancel` |
| 5 | `fastpay-v3` | Two certificates for one payment, from two signer sets, froze its recovery. | `live_multisubset_reveal_deadlock_6v`, `live_multisubset_reveal_deadlock_general` | PR #366, same height | No | `two_quorum_subsets_deadlock_before_activation_and_confirm_after` |
| 6 | `fastpay-v3` | A repeated reveal was refused when the reveal table was full. | `live_capacity_check_before_dedup_bug` | PR #366, same height | No | `duplicate_reveal_at_full_table` |
| 7 | `navcoin-vault` | Redeeming coins one at a time paid out more than redeeming them together: at most one settlement atom more per redemption. | `primary_split_redemption_par_extracts_profit` | PR #368, from `navcoin_vault_safety_v1_activation_height`. Only an amendment sets this height; there is no genesis field. | No | `split_redemption_cannot_extract_rounding_atoms_after_activation` |
| 8 | `navcoin-vault` | The published room to mint could be far too high: up to about `unit_scale / nav_floor` atoms. No mint reads it. | `computeBackingCapacity_floor_violates_invariant_default_scale` | PR #368, same height | No | `compute_backing_capacity_never_violates_post_mint_invariant` |
| 9 | `navcoin-vault` | The issuer could mint into a paused route. Only the asset's issuer can sign that mint. | `paused_b23_credit_mints_supply_counterexample` | PR #368, same height | No | `b23_mint_route_rule_follows_activation_height` |
| 10 | `bridge-finality` | The first Ethereum receipt verifier (V1, `PFTLReceiptFinalityVerifierV1.sol`) accepted a receipt from a made-up validator committee. The fault was known before; the proof reproduces it. | `v1_p0_01_forge_checkpoint_and_accept_unauthenticated_committee` | The V2 contract, commit `5806f08ad` (2026-11-11), nineteen days before the package | The V2 source is. What is deployed is in Section 9 | `testRejectsMadeUpCommittee` (Foundry) |

Fault 1 is the one the repository itself records as a live risk: `docs/specs/mempool-and-ordering-v1.md` (on `superstructure/manifests`) lists it as its high-severity gap G-H1 and notes that a chain already halted by it cannot ratify its own fix.

## 8. Rust against Lean: what is tested

The model is tied to its code in one place. `rust_and_lean_agree_on_floor_capacity_and_settlement` (`crates/execution/src/navcoin_vault_safety_tests.rs:1061`, on `superstructure/manifests` only) feeds the same lines to the Rust functions and to the model's own functions, through `lake exe navcoin_vault_check --differential`. It compares the NAV floor, the backing capacity under both roundings, the settlement base value under both roundings and the two multiplier steps.

- It builds 16,075 cases: 2,005 for the NAV floor, 4,008 for the capacity, 6,054 for the settlement base value and 4,008 for the multiplier steps.
- Each case falls in one of three classes. In the first, Rust and Lean must agree exactly. In the second, Rust refuses an intermediate overflow of `u128` and the model, which uses unbounded naturals, must return a value. In the third, Rust refuses because the result does not fit `u64` and the model must return a value above `u64::MAX`. The test asserts more than 13,000 exact matches and at least one case in each overflow class (`crates/execution/src/navcoin_vault_safety_tests.rs:1351`).
- In the settlement sweep it counts the results that needed the legacy NAV unit scale (part of the 6,054 settlement cases, not additional cases). It does not establish correct unit selection.
- It is marked `#[ignore]` because it needs `lake`. It is not run in CI.
- It covers arithmetic only. It compares no route transition, no consensus rule and no contract.
- Not run for this spec: the Rust build disk had under 0.5 GB free. An independent review ran it on 2026-12-06 and reported 14,488 exact matches, 769 intermediate overflows, 818 result-width refusals and 1,470 settlement results on the legacy NAV unit scale (not reproduced here).

The model's other seventeen executables run the model against itself on fixed inputs. They do not call the Rust or the Solidity.

## 9. What is live on a chain

A proof is not deployed. What can be live is the code a proof is about, and the fix a proof prompted. The table repeats what the repository records. Each record is a read on a stated date. No one re-read the chain for this spec.

| Subject | What the repository records | Record |
| --- | --- | --- |
| The chain | One network, `postfiat-wan-devnet-2`, with six Foundation-administered validators on `v0.5.0-devnet2`, read at height 2059 on 2026-11-30. Finality is Consensus v2. Quorum is 5 of 6. Signatures are ML-DSA-65. The page says it is not a live query and that no real value should be put on the network. | `docs/status/network-status.md` |
| The Lean part | The tag `v0.5.0-devnet2` (`9f04bf2a2`, 2026-11-28) contains the PFSH02 sources and lakefile. It contains no checked package, no checker, no workflow, and none of PRs #366, #367 and #368. | Tag history |
| `consensus-v2` | Consensus v2 with the released timeout rule (`Strict`) is active. The merged timeout rule, which the package also proves, is on `main` behind an activation height. No record shows the height as set. | `docs/status/master-state.md`; `docs/specs/mempool-and-ordering-v1.md` (on `superstructure/manifests`) |
| `fastpay-v3` | The fixed recovery rules start at `fastpay_recovery_v2_activation_height`. The repository holds no record that the height is set on a running chain. | `docs/status/master-state.md`; the `fastpay` manifest |
| `navcoin-vault` | Not active. Checked on 2026-12-02 at height 2255: the running release predates PR #368, the status call returns no activation field, and no amendment sets a height. | `docs/specs/navcoin-vault-v1.md` (on `superstructure/manifests`) |
| `bridge-finality` | Three dated records and no inventory. The audit of 21 November found the USDC vault's finality verifier on Ethereum to be `PFTLFinalityVerifierV1.sol`, a file the package does not model. The B24 handoff of 17 November records a handoff controller and a handoff verifier deployed together, with minting and returns paused; the deploy script takes their code from `ops/b24-replacement/contracts`, a set the package does not model. The bridge-core spec records three SP1 guest families as value-bearing on pfUSDC routes, the deployed `pfusdc-egress` ELF as different from the one on `main`, and the `pftl-uniswap-receipt` guest as not activated. The pfUSDC records do not certify the verifier the package models. | `docs/status/bridge-audit-map.md`; `docs/handoffs/2026-11-17___claude__navcoin_b24_live_and_solana_route_to_dravlic.md`; `docs/specs/bridge-core-v1.md` (on `superstructure/manifests`) |
| PFSH02 | PFSH03, the current version of the private-payment scheme, is on the devnet, activated at block 1910 (handoff of 27 November). The package is not checked. | `docs/status/network-status.md` |

On the release that was read, the released timeout rule runs, the FastPay recovery rules are the old ones and the NAVCoin rounding is the old one. Faults 1 and 4 to 9 are possible there under their stated preconditions. What each can cost, as the package READMEs and the NAVCoin spec record it: fault 1 can stop the chain at a height; faults 4 and 5 can leave a certified payment unpaid, with no value created; fault 6 refuses a repeated request; fault 7 can cost one settlement atom per redemption; fault 8 overstates a published figure that no mint reads; fault 9 needs the asset's issuer, who can also unpause the route.

## 10. The two published posts against the code

Both were published on 2026-11-30.

| Post | What it says | How it stands at `3e0eeaffd` |
| --- | --- | --- |
| [Lean Verification on Post Fiat](https://postfiat.org/blog/lean-verification-on-post-fiat/) | Four packages: NAVCoin vault, Consensus v2, FastPay v3 recovery and Bridge Finality. Each compiles on Lean 4.20.0 with no dependency, no `sorry` and no custom axiom. A Lean proof is about a model, not the Rust or Solidity. | Agrees with CI runs 46772484837, 47595096531 and 47577907515 and with Sections 1 and 4 |
| The same post | Four `--oracle` test suites compare the compiled models with the Rust and with Foundry: `crates/execution/tests/lean_navcoin_oracle.rs`, `crates/ordering_fast/tests/lean_consensus_v2_oracle.rs`, `crates/execution/tests/lean_fastpay_v3_oracle.rs` and `crates/ethereum-contracts/test/LeanBridgeFinalityOracle.t.sol`. All four pass with zero disagreements. | The four files are on none of the 239 public branch heads (read 2026-12-06). No `Main.lean` has an `--oracle` mode. The repository holds the one test of Section 8, which does not require exact agreement on every case |
| The same post | The CI gate disallows custom `leanOptions`. | The gate allows six option names and every `linter.*` option (R3). Two packages on `superstructure/manifests` set `warningAsError = true`, one of which is on `main` |
| The same post | `lean-check.toml` pins theorem names. | Since #426 (`b1f5eb74d`, 2026-12-01) it pins the SHA-256 digest of each statement and of the definitions it reaches (R9) |
| The same post | A theorem `systemExecution_4v_commit_witness` shows the consensus hypotheses can be met. | Not in the package. The pinned theorems for that are `systemExecution_nonvacuous_commit_f0` and `systemExecution_nonvacuous_commit_f1` |
| The same post | `ProofSound` includes the guest's duty to bind each checkpoint commitment to one height. | In the package, height uniqueness is a separate hypothesis (`CheckpointHeightUnique`) |
| The same post | Checking for an overlapping revealed certificate is enough to stop a cancellation. | In the package, cancelling an unrevealed conflicting order needs a quorum of validator attestations (Section 6.1) |
| [A Hands-On Lean 4 Tutorial for Blockchain Engineers](https://postfiat.org/blog/hands-on-lean-4-tutorial-for-blockchain-engineers/) | A teaching example, `TinyVault`, proved and compared with a Rust reference written for the guide. It says that Post Fiat uses Lean 4 for its own protocol packages and points to the first post. It repeats that the four Post Fiat packages are each paired with a differential oracle. It states that a proof is about a model and lists what its example does not prove. | Agrees, except for the repeated oracle claim (second row). `TinyVault` is not part of this repository |

This spec claims neither less nor more than the packages establish: four packages are on `main`, their theorems are checked under their hypotheses, and the repository holds one hand-run comparison with the Rust arithmetic. The table above is not an exhaustive audit of the protocol post (for example, its banned-token list also omits `extern`).

## 11. Worked examples, with numbers from the code

### 11.1 NAVCoin: the published room to mint

Inputs: assets `A` = 100,000,000 (one dollar, counted in hundred-millionths, the unit `usd_e8`), supply `S` = 999,999,999,999,999,999 atoms, NAV floor `F` = 100,000,000, unit scale `U` = 10^18. Lines sent to `lake exe navcoin_vault_check --differential`, and the model's answers:

| Line | Answer: required backing, room in `usd_e8`, room in atoms |
| --- | --- |
| `capacity_legacy 100000000 999999999999999999 100000000 1000000000000000000` | `ok 99999999 1 10000000000` |
| `capacity_ceil 100000000 999999999999999999 100000000 1000000000000000000` | `ok 100000000 0 0` |

Under the old rule the published room is 10,000,000,000 atoms. The exact room is 1 atom. Run without `--differential`, the executable checks the same example and prints `Exact capacity: exact_rem_atoms=1 is sound and maximal`. `computeBackingCapacity_floor_violates_invariant_default_scale` (`formal/lean/navcoin-vault/NavcoinVault/MarketPolicy.lean:263`) states the old figures and that minting the published room, or even 2 atoms, breaks the backing invariant. `computeBackingCapacityCeil_preserves_invariant` (`:433`) states that under the corrected rule, for all `A S F U`, a mint up to the published room keeps a backed state backed. The Rust test `compute_backing_capacity_never_violates_post_mint_invariant` asserts the corrected figure 100,000,000.

### 11.2 NAVCoin: redeeming one atom at a time

With `nav_per_unit` = 1,000,001 and `denom` = 1,000,000:

| Line | Answer | Meaning |
| --- | --- | --- |
| `base_ceil 100 1000001 1000000` | `ok 101` | Buying 100 atoms costs 101 |
| `base_ceil 1 1000001 1000000` | `ok 2` | Old rule: redeeming 1 atom debits 2, so 100 redemptions pay 200 |
| `base_floor 1 1000001 1000000` | `ok 1` | Corrected rule: 100 redemptions pay 100 |
| `capacity_ceil 100000000 1000 0 1000000000000000000` | `err` | A NAV floor of zero is refused |

`primary_split_redemption_par_extracts_profit` (`formal/lean/navcoin-vault/NavcoinVault/MarketPolicy.lean:646`) holds the first three numbers. `primary_split_redemption_fixed_with_floor_base_value` (`:681`) holds the corrected rule for every list of parts. The Rust test `split_redemption_cannot_extract_rounding_atoms_after_activation` holds the same case.

### 11.3 Consensus: BFT quorum and the released timeout rule

The model sets the BFT quorum threshold at `q = 2n/3 + 1` and the fault bound at `f = (n-1)/3`, with whole-number division. With four validators `q` is 3 and `f` is 1. With six, `q` is 5 and `f` is 1. `bft_quorum_intersection_honest` (`formal/lean/consensus-v2/ConsensusV2/Quorum.lean:259`) states that, for a nonempty committee with duplicate-free quorums of at least `q` validators and at most `f` faulty validators, two quorums share at least one honest validator (an ordinary voting majority is insufficient). Its proof first shows that they share at least `f + 1` validators (`quorum_intersection_size`). The executable `consensus_v2_check` checks the arithmetic for `n` = 1 to 100.

The same executable, step 5, takes four validators holding two certificates for one block, signed by {0,1,2} and by {0,1,3}. It reports: `all 5 quorums (3-of-4 and 4-of-4) are refused by the released rule` and `all 5 quorums are accepted with ref1 by the merge rule`. That is fault 1, as a concrete trace. The merged rule accepts them because it picks the certificate with the smallest ID when all the top-ranked certificates name one block.

### 11.4 FastPay: seven signer sets for one payment

The executable `fastpay_v3_check` uses six validators with a quorum of 5. One payment can be certified by 7 signer sets: six of 5 validators and one of 6. It reports: the old rules `accepts BOTH subsets -> 2 reveals stored for same lock_id` and then `refuses the decision with .invalidRecovery (Bug 2 reproduced)`. The package numbers its faults 1 to 3; they are faults 4 to 6 here. For the same payment the fixed rules make `All 7 quorum subsets collapse to exactly 1 reveal entry`. For fault 4 it reports that the old rules cancel a rival order with no validator evidence, and the fixed rules refuse with `.insufficientQuorum 0 5`. Its end-to-end trace keeps the conserved total at 600 while the burned-fee part of it rises from 0 to 3.

### 11.5 The lakefile gate: names, not values

Measured on 2026-12-06 on a copy of `dex-orderbook` with a new definition that has an unused argument:

| Edit to the copy | Lakefile gate | Build gate |
| --- | --- | --- |
| None | passes | fails on `lake build --wfail` |
| Add `[leanOptions]` with `linter.unusedVariables = false` | passes | passes |
| Add `[leanOptions]` with `warningAsError = false` | passes | fails; the command-line `--wfail` wins |

## 12. How a proof is added, changed and reviewed

The package READMEs describe the gates, each package's assumptions and how to refresh fingerprints (`formal/lean/bridge-finality/README.md` under "The checker", `formal/lean/fastpay-v3/README.md` under "Reproduce"). The map's README says what a `[[proofs]]` entry must hold. No document makes a review mandatory, and none describes the procedures below as steps. They are what the checker and the workflows accept.

**Add a package.**
1. Create `formal/lean/<name>/` with `lakefile.toml` (R3), `lean-toolchain` reading `leanprover/lean4:v4.20.0` (R4), sources that import only `Init`, its submodules and the package's own modules (R5), a `README.md` (R2a) and, if wanted, a `Main.lean` with an executable (R10).
2. Run `lake build --wfail` in the folder.
3. Run `scripts/check-lean-formal-proofs --print-theorems formal/lean/<name>`. It prints the `[theorems]` and `[definitions]` tables and nothing else. Save them as `lean-check.toml`, with an `executables` list.
4. Run `scripts/check-lean-formal-proofs`. It finds the new package by itself (R1) and fails until every gate passes.
5. Add a `[[proofs]]` entry with `package`, `covers` and the three lists to the `component.toml` of the part (R17, R18). Run `scripts/check-superstructure`.
6. Open a pull request. `lean-models` runs because `formal/lean/**` changed. The `superstructure` job runs on every pull request.

**Change a theorem or a model definition.** Edit, then repeat step 3. The digest changes in `lean-check.toml`. Keep the `executables` list (and any `[[allow]]` entries): overwriting the file with the printed tables removes them. The source diff also records a changed statement; the diff of `lean-check.toml` draws attention to a changed kernel statement or a definition it uses, and whether a statement was weakened is for a reviewer to read (Section 3.4).

**Change the Lean version.** Change `lean-toolchain` in 18 packages and at the root, `LEAN_VERSION` in the workflow, `lean-release.sha256`, `LEAN4CHECKER_TAG` and `LEAN4CHECKER_COMMIT` in the checker (`:118`), and `lean4checker.sha256`. For PFSH02, the root lakefile also needs a Mathlib revision that fits the new Lean, and a new `lake-manifest.json`. Then rebuild the packages and refresh the two tables of the eighteen `lean-check.toml` files where a digest moved, keeping each `executables` list. Check PFSH02 separately. Nothing tests this path.

**Permit a forbidden token.** Add an `[[allow]]` entry with `file`, `token` and `reason` to the package's `lean-check.toml`. The checker requires only that `reason` be non-empty. No document says what reason is acceptable.

**Review.** The first post of Section 10 lists what a person must check: that no statement was weakened or given an extra precondition, that every assumption matches reality, that each general theorem has a concrete witness, and that the model matches the code. `.github/CODEOWNERS` assigns the checker, both pin files and every `lean-check.toml` to one owner. No file requires these checks, and no check is required before a merge (R22, R25).

## 13. Findings

Severity: **high** means a reader can be misled about what is guaranteed, or a proof can change with no check. **Medium** is a gap in evidence. **Low** is hygiene.

| # | Finding | Severity |
| --- | --- | --- |
| F1 | **The published post describes four test suites that the repository does not hold.** "Lean Verification on Post Fiat" names four `--oracle` files and says all four pass. The four files are on no public branch (read 2026-12-06). The repository holds one hand-run test for NAVCoin arithmetic (Section 8). The post also names a theorem the package does not have (Section 10). | High |
| F2 | **Nothing requires a check before a merge.** `main` and `superstructure/manifests` are not protected and have no rulesets (read 2026-12-06). The Lean job is not required. It does not run on a push to `superstructure/manifests` (R14). Git records a direct change to a proof path on that branch: the merge `3f241f392` of `ss/navcoin-vault-spec` changed `formal/lean/navcoin-vault/README.md`, and no merged pull request delivered that commit. A direct push of a Lean source would have no run of its own. | High |
| F3 | **PFSH02 is checked by nothing automatic.** It is attached to `pq-privacy`, a core part, with four `not_covered` entries. Its 112 declarations have no pinned statement, no automated package axiom audit and no kernel replay. | High |
| F4 | **No record ties a model to its code, and the code has moved.** On `main` at `3e0eeaffd`, nine packages' modelled sources changed after the commit their model was written from (table below). No Lean source changed on `main` after 2026-12-01, and the checker still passes. For #530 the difference is known (Section 6.1). Whether the other models still match their code was not checked line by line for this spec. | High |
| F5 | **Fourteen of the eighteen checked packages are not on `main`.** They are on `superstructure/manifests` and on branches made from it. The map shows them as proofs of their parts. PR #429 would bring them to `main`. | Medium |
| F6 | **The manifest check is green in CI while no part is assured.** CI runs `scripts/check-superstructure` without `--strict`. At the head of pull request #563 that exits 0 with 49 assurance gaps and 0 of 27 parts assured; with `--strict` it exits 1. For this part: `spec-fact-check` never reviewed. No part requires the `model-proof` assurance method and no such record exists. | Medium |
| F7 | **The lakefile gate checks option names, not values** (Section 11.5). A `linter.*` option set to false hides the warnings R6 would turn into failures. The docstring of the checker (`:10`) says `leanOptions` is not allowed; the code (`:110`, `:338`) allows six names and every `linter.` option. None of this can make a false theorem pass R7 to R9. | Low |
| F8 | **The plain-words rule has no test.** R17 and R18 are not exercised by `scripts/test-check-superstructure.py`, and a changed sentence with the theorem name kept passes (R18). | Medium |
| F9 | **A local run does not verify its tools** (Section 4.2). | Low |
| F10 | **Gaps in the self-test.** Seven tokens have no scan case of their own (R5). No case for an extra key in `[[lean_lib]]`, a non-empty `lake-manifest.json` or the pin-file commit check. | Low |
| F11 | **`[[allow]]` has no written criteria.** No package uses it. | Low |
| F12 | **`Init` is not replayed.** The Lean release digest is the only check on the core library. | Low |

F13, closed here: the summary of the `formal-proofs` manifest named PFSH02 only, and the spec of the part was the README of the one unchecked package.

Commits on `main` after each package's base commit that changed files its model was written from (F4):

| Package (base commit) | Commits | Pull requests | Note |
| --- | --- | --- | --- |
| `crypto-provider` (`bf29d01d7`) | 4 | #481, #514, #515, #528 | |
| `wallet-proxy-safety` (`bf29d01d7`) | 4 | #441, #482, #497, #505 | |
| `consensus-v2` (`cade001b2`) | 3 | #367, #371, #547 | #547 changed 263 lines of `consensus_v2.rs` |
| `execution-ledger` (`bf29d01d7`) | 2 | #481, #517 | |
| `bridge-finality` (`cade001b`) | 2 | #368, #530 | #530 changed the V2 verifier and primary-market contracts by 175 added and 138 removed lines |
| `fastpay-v3` (`cade001b2`) | 2 | #366, #365 | |
| `navcoin-reserve-proofs` (`ad33891d7`) | 2 | #530, #547 | |
| `navcoin-vault` (`cade001b2`) | 1 | #368 | |
| `validator-signer-guard` (`bf29d01d7`) | 1 | #547 | One line of `validator_signer_guard.rs` |
| The other nine packages | 0 | | |

The READMEs of `consensus-v2`, `fastpay-v3` and `navcoin-vault` say their models include PR #367, #366 and #368.

## 14. The new chain, and choices for the founder

### 14.1 What changes for this part on the new chain

The new devnet is the present node with three changes, on a new genesis with the corrected supply and a new chain name (the founder's decisions of 5 and 6 December 2026). It is not a new transaction layer. FastPay keeps its fast path. Every transaction kind and feature carries over: nothing is removed, and no feature needs the offline root key. The public status page names the same three pieces: state held by key, more than one signature scheme, and compact consensus votes (`docs/status/new-chain-work-state.md`). The account and validator rules are in `docs/specs/signatures-multischeme-v1.md`. Both are on `superstructure/manifests` and not on `main`.

For this part:

- **The checker, the job and the packages do not change with the genesis.** They check files, not a chain.
- **State held by key.** No model covers storage or the state root, and `execution-ledger` says so. `main` has had a standalone engine since #554 (`crates/state_engine`). No model covers it.
- **Compact votes.** `consensus-v2` models the vote rules, not the vote format or the signature scheme. `main` has had height-gated compact certificates since #547. On `main`, `check_compact` in `crates/ordering_fast/src/consensus_v2/compact.rs` refuses any compact vote that does not carry the ML-DSA-65 scheme.
- **Root-key accounts.** Every account has a root-derived address from block one. An ordinary account uses its replaceable ML-DSA-87 everyday key with its guard off. Its SLH-DSA-SHA2-256s root key gives it its address, appoints or replaces that key and controls the optional guard. `crypto-provider` models four ML-DSA-65 signing labels and nothing of SLH-DSA or ML-DSA-87. No model covers appointing or replacing an everyday key. The PFSH02 spend-authorization result (`formal/lean/PFSH02/AuthAndPrivacy.lean:169`) assumes the previous ML-DSA-65 spend authorization.
- **Validators.** They start with ML-DSA-87, each registers a hash-based fallback key at genesis, and votes carry a scheme tag so the set can switch by governance without a reset. The consensus and FastSwap models treat signatures as abstract and unforgeable; neither models scheme-tagged votes or a governed scheme switch.
- **None of these new-chain properties has a proof in these models, and no existing review record ties these models to implementation paths so no tool flags the drift today** (R24).
- **What `main` shows is source, not a launch.** The genesis of the new chain is not in the repository: PR #553, which would specify it, is a draft. The founder decision record leaves open the general chain hash (SHA3-384 or SHA-384), the guard default amount, measured size caps and the state-root cadence. The signatures spec says no root-account implementation is claimed. `docs/status/new-chain-work-state.md` predates #540, #547 and #554 (it still calls #540 open and compact votes "not started in the node").
- **The present chain is frozen.** Section 9 describes it as it was read. None of it carries over as a record.

### 14.2 Choices for the founder

Each is the founder's to decide. Nothing here decides it.

| # | Choice | A | Cost of A | B | Cost of B |
| --- | --- | --- | --- | --- | --- |
| C1 | Are the seven gated faults fixed from genesis? (O1) | All three changes on from genesis, with no amendment | Two need only a block-one genesis field: `consensus_v2_timeout_qc_merge_activation_height` and `fastpay_recovery_v2_activation_height` (`crates/types/src/core_chain.rs:385`, `crates/types/src/core_chain.rs:396`). NAVCoin vault safety reads a governance amendment and has no genesis field (`crates/types/src/shielded_bridge_governance.rs:1951`), so enabling all seven without an amendment requires additional implementation work before launch. Either implementation can still be compared with its historical model and fixtures. Every validator must run that release at genesis. The founder decision record specifies no final schedule for these three rules | Behind amendments, as on the present chain | The faults stay possible until the amendments pass. A chain stopped by fault 1 cannot ratify its own fix |
| C2 | Is PFSH02 checked? (F3, O2) | Add a job that downloads Mathlib, builds the package, audits its axioms and pins its statements | A long job on every proof change. Its size and time were not measured. A one-time effort to pin 112 statements | Leave it unchecked and show it as unchecked | The post-quantum privacy mathematics stays a claim without a machine check |
| C3 | Are the checks required? (F2, O3) | Require `Lean models build and are axiom-clean` and `Component manifests are well formed` (the latter exists only on `superstructure/manifests` until #429 merges), plus a review by the code owner for the four proof-owner patterns of `CODEOWNERS` (including `/formal/lean/**/lean-check.toml`). The Lean job must also report a result on pull requests outside its path filter, or an unrelated pull request waits indefinitely. Pushes to the manifests branch must go through pull requests | A repository setting plus a path-filter fallback check. The Lean job took about 8 to 10 minutes in the runs of 5 and 6 December | Leave it as it is | Any merge can weaken a proof or skip the check |
| C4 | The published post and the missing test suites (F1, O4) | Bring the four test suites into the repository and run them in CI | Engineering time, and a Lean toolchain on the Rust and Solidity jobs | Correct the post to what the repository holds | The public claim becomes weaker: one hand-run comparison |

## 15. Open items

The findings of Section 13 are the open items of the code. These are the decisions and the pieces of work that are not findings.

| # | Item | Severity | Next step |
| --- | --- | --- | --- |
| O1 | Faults 1 and 4 to 9 are fixed in `main` and active nowhere that the records show. The present chain is to be replaced, so the question moves to the new chain. | High | C1 |
| O2 | PFSH02 has no automated check. | High | C2 |
| O3 | No check is required before a merge. | High | C3 |
| O4 | The repository holds one comparison between the models and the code, and the published post describes four. | High | C4 |
| O5 | Fourteen checked packages, the manifests and their checker are not on `main`. | Medium | PR #429. Merging is not part of this spec |
| O6 | No review procedure for a changed proof is required, and none is written down as a procedure. | Medium | Write the four checks of Section 12 into the repository. Requiring them is C3 |
| O7 | Two open pull requests would add FastPay proofs, #513 and #534. The `lean-models` run of each ended with GitHub's conclusion `action_required` and produced no package result. | Medium | Approve the run or rerun it |
| O8 | Findings F7 and F9 to F12. | Low | No next step planned |
| O9 | Finding F8: the plain-words rule has no test. | Medium | Add cases for R17 and R18 to `scripts/test-check-superstructure.py` |

## 16. How to check this spec

The checker needs Lean 4.20.0 and a `lean4checker` binary built from the tarball pinned in `formal/lean/lean4checker.sha256`, named by `LEAN4CHECKER`. Run every command from the repository root.

```bash
# R1 to R11: every package. Ends "PASS: 18 Lean model package(s) ... 670 theorems and 1810 definitions"
scripts/check-lean-formal-proofs

# R16: ends "SELF-TEST PASSED: 46 cases"
scripts/check-lean-formal-proofs --self-test

# R9: print the tables a package should pin
scripts/check-lean-formal-proofs --print-theorems formal/lean/dex-orderbook

# R17 to R20: exits 0. With --strict it exits 1 on the assurance gaps (F6)
scripts/check-superstructure
python3 scripts/test-check-superstructure.py      # 56 tests

# Section 5: package counts
python3 -c "import tomllib,glob;[print(p.split('/')[2],len(m['theorems']),len(m['definitions'])) for p in sorted(glob.glob('formal/lean/*/lean-check.toml')) for m in [tomllib.load(open(p,'rb'))]]"

# Section 11.1 and 11.2: pipe a line of input from the package directory, then stay in the root.
(cd formal/lean/navcoin-vault && printf '%s\n' 'base_ceil 100 1000001 1000000' | lake exe navcoin_vault_check --differential)

# Section 8: Rust against Lean. Needs lake on PATH. Not run for this spec.
cargo test -p postfiat-execution --lib rust_and_lean_agree -- --ignored --nocapture

# F2: branch protection answers "Branch not protected"
gh api repos/postfiatorg/postfiatl1v2/branches/main/protection

# CI runs: 47577907515 (a18687648 through #429), 47595096531 and 46772484837 (main)
gh run view 47577907515 --repo postfiatorg/postfiatl1v2
```

## 17. History

Dates are UTC.

| Date | Change | Reference |
| --- | --- | --- |
| 2026-11-11 | The V2 Ethereum receipt verifier is added with its Foundry tests. | `5806f08ad` |
| 2026-11-20 | The proposer-lock fault (fault 3) is fixed, ten days before its model. | `eb0981e71`, `f684e216a` |
| 2026-11-25 | A handoff records `lake build PFSH02` among the checks that passed. | `docs/status/handoff-2026-11-25.md` |
| 2026-11-27 | The PFSH02 Mathlib package and its README are added at the root of `formal/lean`. | PR #280, `b121df606` |
| 2026-11-28 | The release `v0.5.0-devnet2` is cut. It contains PFSH02 and no checked package. | `9f04bf2a2` |
| 2026-11-30 | The checker, the `lean-models` workflow, both pin files and the first package, `bridge-finality`, are added. `navcoin-vault` follows the same evening with PR #368. | `816b6fa34`, `9119f856e` |
| 2026-12-01 | `consensus-v2` is added just after midnight with PR #367, and `fastpay-v3` with PR #366. In the evening, statements and definitions are pinned by SHA-256 fingerprint and `CODEOWNERS` gains the proof files. General timeout liveness and non-vacuity theorems close the day. | `0bbd1d07f`, `9aa76b4c1`, `b1f5eb74d`, `52a15182a` |
| 2026-12-01 | Component manifests are added on `superstructure/manifests`. A part attaches a package with `[[proofs]]`. PR #429 opens. | `c198bb6ab` |
| 2026-12-02 | Fourteen more packages are added on `superstructure/manifests`. Every `[[proofs]]` entry states in plain words what it rules out, what it found and what it does not cover. | `ad33891d7` and the fourteen package commits |
| 2026-12-02 | A process spec for the proof system is drafted. Its rules R1 to R20 are re-verified here. | PR #473 |
| 2026-12-05 | PR #530 changes the V2 verifier contract. The `bridge-finality` model is not updated. | `6f5704560` |
| 2026-12-06 | Just after midnight, `main` gains the standalone state engine (#554) and height-gated compact consensus certificates (#547). No Lean source changes with them. | `f69d2a8cb`, `26e68ab6f` |
| 2026-12-06 | This spec is written. It replaces `formal/lean/README.md` as the spec of the `formal-proofs` part. That README stays as a supporting document for PFSH02. | This document, first revision |
| 2026-12-06 | PR #557 adds a `concurrency` block to the Lean workflow on `main`. | `3e0eeaffd` |
| 2026-12-06 | Second revision after independent fact-check: corrected 35 false or misleading statements and 9 smaller items, verified against Lean sources, `public/main` at `3e0eeaffd` and the founder's new-chain decisions. | This document, second revision |
