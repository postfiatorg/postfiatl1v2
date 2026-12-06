# Formal Proofs Specification v1 (Lean 4)

## In ten lines

1. **What it is for.** This part holds Post Fiat's machine-checked proofs: small mathematical models of pieces of the node, the bridges and the wallet proxy, written by hand in Lean 4, a language whose core program checks every step of a proof. It also holds the script and the CI job that check the models. It answers one question: when a page says "proved in Lean", what has been established?
2. **What it guarantees.** For each of the 18 checked packages, a green run means: every theorem is true for its model and was re-checked by Lean's core; no proof is unfinished or resting on a hidden assumption; and every statement and model definition is the one recorded in the package. CI did this at `a18687648` for 670 theorems (run 47577907515).
3. **What it does not guarantee.** Every model was copied by hand from the Rust, Solidity or JavaScript, and nothing ties a model to its code. A green run therefore says nothing about the code that runs. One test compares Rust with Lean on NAVCoin arithmetic. It does not run in CI.
4. **What the models found.** Ten faults in the code they model. Seven are fixed behind an activation height that no record shows as set on the recorded chain. One is fixed in code, one by a newer contract, and one is kept because it costs one extra round.
5. **What is live.** No proof is "live" on a chain, because a proof is a document. The release recorded as running on `postfiat-wan-devnet-2` (`v0.5.0-devnet2`) predates every Lean package and the seven gated fixes, so the old rules run there.
6. **Where the packages are.** `main` holds five packages: PFSH02 and four checked ones. The other fourteen checked packages exist only on `superstructure/manifests`, the branch the map reads. Pull request #429 offers it to `main`.
7. **What CI checks and skips.** The job `lean-models` runs when a pull request, or a push to `main`, touches the proofs, the checker or the job file. It skips PFSH02, the post-quantum privacy mathematics, by name. Nothing builds PFSH02, and the author of this spec did not build it.
8. **What is not built.** A check required before a merge, a notice when code changes under a model, and a written review procedure (Section 2.4).
9. **The published posts.** Two posts of 2026-11-30 describe this work. They agree with the code on what the four packages on `main` prove, and differ from it in three places (Section 10). The largest: they describe four test suites that compare the Rust and Solidity with Lean. The repository holds one, for NAVCoin arithmetic.
10. **The new chain.** Nothing here changes with the new genesis. The three planned code changes will change code that several models were copied from, and no tool will flag it. Whether the seven gated fixes are on from genesis is the founder's to choose (Section 14).

**Status:** As the code is, at the two commits named below. This is not a design document. Where nothing enforces a rule, the rule says so.
**Version scope:** `public/main` at `ed1ec35fb` (2026-12-05). On it: the checker `scripts/check-lean-formal-proofs`, the workflow `.github/workflows/lean-formal-verification.yml`, the PFSH02 package and four checked packages (`bridge-finality`, `consensus-v2`, `fastpay-v3`, `navcoin-vault`). This spec, the `superstructure/` folder with its checker `scripts/check-superstructure`, and fourteen more checked packages are on `superstructure/manifests` at `a18687648`. Pull request #429 offers that branch to `main`. The checker, the workflow and `CODEOWNERS` are byte-identical on both branches. `navcoin-vault` is not: 87 theorems on `main`, 103 on `superstructure/manifests`. Line numbers are for these two commits.
**Component:** `formal-proofs` (`superstructure/formal-proofs/component.toml`)
**Code:** `scripts/check-lean-formal-proofs` (1,306 lines of Python with one embedded Lean program), `.github/workflows/lean-formal-verification.yml`, `scripts/check-superstructure`, `.github/workflows/superstructure.yml`, `.github/CODEOWNERS`, the two pin files `formal/lean/lean-release.sha256` and `formal/lean/lean4checker.sha256`, and the eighteen `formal/lean/*/lean-check.toml` files.
**Last runs:**
- CI, `a18687648`: job `lean-models`, run 47577907515, through pull request #429, 2026-12-05. 18 packages, 670 theorems, 1,810 definitions. Self-test 46 of 46.
- CI, `main`: run 46772484837 on `52a15182a` (2026-12-01), the last commit on `main` that touched the proofs, the checker or the workflow. 4 packages, 377 theorems, 1,114 definitions. Self-test 46 of 46. The 47 later commits on `main` touch none of them.
- Local, 2026-12-06, by this spec's author, at `a18687648`: the same two results. A local run is weaker evidence than a CI run (Section 4.2).
- Not run by this author: PFSH02; the Rust-against-Lean test of Section 8.

## 1. What this part does

Other parts attach a Lean package to themselves as evidence. This part owns the rules a package must meet, the script that enforces them, the pinned tools the script runs, the CI job that runs the script, and the plain-words sentences that say what each package means.

Three words carry a fixed meaning in this spec. A **model** is a set of Lean functions written by hand to copy a piece of the Rust, Solidity or JavaScript. A **theorem** is a statement about a model that Lean's core has checked. A **package** is one folder `formal/lean/<name>/` holding a model, its theorems and a file `lean-check.toml` that records them. The **map** is the picture of the code base that reads the `superstructure/` folder, and it reads that folder from the branch `superstructure/manifests`.

### 1.1 Limits of the guarantees, stated first

1. **A pass is about the model, not the running code.** Nothing extracts a model from the code, and nothing in CI runs the two against each other. If the code changes, the model does not change and the checker still passes. Section 8 gives the one test that compares them. The checker's last line is `This does not verify the Rust or Solidity code.` (F4)
2. **A pass does not say a theorem is worth having.** The checker confirms that each statement is proved and that its digest equals the one recorded at the same commit. It does not judge whether a statement is strong, whether its hypotheses can be met, or whether the model leaves out the check that matters. Each package README lists what its model leaves out. Those lists are written and read by people.
3. **"Unchanged" means "equal to the record at this commit".** The checker compares a statement's digest with `lean-check.toml` in the same commit and with no earlier commit. A statement and its digest can change in one pull request and still pass (Section 3.4).
4. **PFSH02 is checked by nothing.** It needs the large maths library Mathlib, so the checker skips it by name and no CI job builds it. Its README states that every theorem compiles with no `sorry` and no custom axiom. A text search of the sources supports that. No build does. (F3)
5. **Nothing requires a check before a merge.** On 2026-12-05 `main` and `superstructure/manifests` have no branch protection and no rulesets. `lean-models` is not a required check. `.github/CODEOWNERS` names an owner for the checker, both pin files and every `lean-check.toml`, and a review by that owner is not required. (F2)
6. **A green run belongs to a commit, not to a branch.** The job runs only on a commit that touches its three paths (R14). The last run on `main` is on `52a15182a`. A later commit inherits that result; it has no run of its own.
7. **A local run is weaker than a CI run.** It does not check the digests of its own tools (Section 4.2).
8. **The plain-words sentences are checked for names only.** A sentence about what a package rules out, or about a fault it found, must name a pinned theorem. Whether the sentence says what the theorem says is decided by a reader. (F8)
9. **Lean's own library is trusted.** The kernel replay re-checks the package's modules. It does not replay `Init`, which comes from the pinned Lean release.

### 1.2 Out of scope

- The rules of the code each package is a model of. They are in the spec of the part the package is attached to.
- The PFSH02 mathematics. See `formal/lean/README.md` and `docs/security/peel-binius-shielded-pq-payments.md`.
- Halo2 and Orchard circuits, the Rust and Solidity test suites, the fuzz harnesses and the SP1 guest programs.

## 2. Rules

"The checker" is `scripts/check-lean-formal-proofs`. Line numbers without a file name are in it. "Self-test case" quotes a label from `self_test` exactly. A rule marked **convention** is enforced by no tool. The last five rules name what is not built.

### 2.1 What a package is and what "checked" means

| # | Rule | Enforced by | Test |
| --- | --- | --- | --- |
| R1 | **Layout.** Every `.lean` file and every lakefile under `formal/lean` is inside a package `formal/lean/<name>/` that holds a `lakefile.toml`, or belongs to the excluded root package (`lakefile.toml`, `PFSH02.lean`, `PFSH02/`). A lakefile nested inside a package is refused. A run that finds no package fails. | `check_layout` (`:874`), `discover` (`:896`), `check_all` (`:911`) | Self-test cases `package nested one level deeper (axiom + sorry) -> layout`, `loose .lean file in a directory with no lakefile -> layout`, `nested lakefile inside a package -> layout`, `zero packages -> fail` |
| R2 | **Contents.** A package holds `lakefile.toml` (R3), `lean-toolchain` (R4), `lean-check.toml` and its sources. `lean-check.toml` has a non-empty `[theorems]` table and only the keys `theorems`, `definitions`, `executables` and `allow`. | `load_manifest` (`:246`), `_validate_fingerprint_table` (`:227`) | `missing manifest file -> manifest`. An empty `[theorems]`, an unknown key and a malformed digest: no test |
| R2a | **README.** A package has a `README.md` that names the commit its model was written from, the assumptions built into its theorems and the checks in the code that the model leaves out. All 18 have one. | Nothing. **Convention.** | No test |
| R3 | **No dependencies and few build options.** `lakefile.lean` is refused because it is executable code. `lakefile.toml` may use only `name`, `version`, `description`, `defaultTargets`, `lean_lib`, `lean_exe` and `leanOptions`. `[[require]]` is refused. A `[[lean_lib]]` may use only `name`, `roots`, `globs`; a `[[lean_exe]]` only `name`, `root`. An option under `leanOptions` must be `warningAsError`, `autoImplicit`, `relaxedAutoImplicit`, `maxHeartbeats`, `maxRecDepth`, `synthInstance.maxHeartbeats`, or start with `linter.`. The value is not checked (finding F7). If `lake-manifest.json` exists, its `packages` list must be empty. | `check_lakefile` (`:316`) | `local path dependency carrying an axiom -> lakefile policy`, `lakefile.lean present -> lakefile policy`, `leanOptions debug.skipKernelTC in lakefile.toml -> lakefile policy`, `moreLeanArgs in lakefile.toml -> lakefile policy` |
| R4 | **Toolchain.** `lean --version` must report the version in the package's `lean-toolchain`. All 18 pin `leanprover/lean4:v4.20.0`. Binding in CI; see Section 4.2 for a local run. | `check_toolchain` (`:295`) | `toolchain pin differs -> toolchain` |
| R5 | **Source scan.** Outside comments and strings, no source file contains any of 16 tokens: `sorry`, `admit`, `axiom`, `native_decide`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`, a `debug.` option, `elab`, `macro`, `syntax`, `run_cmd` (also `run_elab`, `run_meta`, `run_tac`), `#eval`, `initialize`, `addDecl` (also `addAndCompile`). No file imports a module from outside the package except `Init`. An `[[allow]]` entry in `lean-check.toml` with exactly `file`, `token` and `reason` permits one token, or one `import:<Module>`, in one file. No package uses one. | `check_sources` (`:360`), `strip_comments_and_strings` (`:151`), `FORBIDDEN` (`:84`) | Nine of the 16 tokens have one scan case each: `sorry`, `admit`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`, `axiom`, `macro`, `#eval`. The outside-import rule has two: `import Lean in a model module -> source scan` and `path dependency, lakefile gate off -> import scan`. One allow-listed case must pass: `allow-listed macro (reviewed entry) passes`. Seven tokens have no scan case: `native_decide`, a `debug.` option, `elab`, `syntax`, `run_cmd`, `initialize`, `addDecl` |
| R6 | **Build with warnings as errors.** `lake build --wfail` succeeds. A module the default targets did not build is then built by name, also with `--wfail`. | `check_build` (`:383`) | `sorry, scan off -> build --wfail`, `module not imported by the root, scan off -> build --wfail`, `false theorem -> build` |
| R7 | **Axiom audit.** For every declaration in every module, Lean is asked which axioms it depends on. A theorem, and any declaration that is not a compiler-generated artifact, may depend only on `propext`, `Classical.choice` and `Quot.sound`. `sorryAx`, `Lean.ofReduceBool` (behind `native_decide`) and any package axiom are refused. A declaration with no source position must sit under one that has a position. | `audit_axioms` (`:694`) and the Lean program `AUDIT_TEMPLATE` (`:398`) | `sorry, scan+wfail off -> axiom audit`, `custom axiom, scan off -> axiom audit`, `native_decide, scan off -> axiom audit`, `non-standard axiom in a def, scan off -> axiom audit`, `reviewer bypass, scan off -> audit (declaration without source position)`, `path dependency, lakefile+scan off -> axiom audit` |
| R8 | **Kernel replay.** `lean4checker` re-checks every declaration of every module with the Lean kernel, from the compiled `.olean` files, and must report each module by name. It runs without `--fresh`, so `Init` is trusted. | `kernel_replay` (`:788`), `find_lean4checker` (`:774`) | `reviewer bypass, scan+audit+manifest off -> lean4checker kernel replay` |
| R9 | **Fingerprints.** `[theorems]` maps every user-written theorem to the SHA-256 of its statement. `[definitions]` maps every package-local definition those statements reach, directly or through other declarations, to the SHA-256 of its full content. Both tables must equal what the compiled package gives: no name missing, no name extra, no digest different. | `check_manifest` (`:806`); digests from `canonThmType` (`:568`) and `canonDecl` (`:571`) | `weakened theorem conclusion (: True := trivial) -> fingerprint mismatch`, `added vacuous hypothesis (_h : False) -> fingerprint mismatch`, `mutated directly-referenced model def -> definition fingerprint mismatch`, `mutated referenced structure field -> definition fingerprint mismatch`, `mutated 2-hop transitive model def -> definition fingerprint mismatch`, `mutation after U+2028 line separator in theorem type -> fingerprint mismatch`, `proof-body refactor + alpha-renaming theorem binders passes`, `valid but unlisted theorem -> manifest set`, `listed name missing from package -> manifest set`, `duplicated name in manifest -> manifest` |
| R10 | **Executables.** Every executable named in `executables` runs with `lake exe` and exits 0. All 18 name one. | `run_executables` (`:829`) | `listed executable fails -> executables` |
| R11 | **All or nothing.** One failed package fails the run with exit code 1. Every run prints a `NOT CHECKED:` line for each excluded package. | `check_all` (`:911`), `main` (`:1287`), `EXCLUDED` (`:76`) | Every rejected full-run case goes through `check_all` |

A package is checked when R1 to R10 pass for it in one run.

### 2.2 Pins and continuous integration

| # | Rule | Enforced by | Test |
| --- | --- | --- | --- |
| R12 | **Lean release.** CI installs Lean from `lean-4.20.0-linux.tar.zst` and checks it with `sha256sum -c formal/lean/lean-release.sha256`. | Workflow step "Install Lean from the pinned release tarball" (`.github/workflows/lean-formal-verification.yml:32`) | No test |
| R13 | **Kernel checker.** CI downloads the `lean4checker` source for commit `aeaca0f19e8ff3ab8e0c98a52985cba7dcfb2234`, checks it against `formal/lean/lean4checker.sha256`, and builds it. The checker refuses to run if that file exists and names another commit. | The workflow step at `.github/workflows/lean-formal-verification.yml:41`; `find_lean4checker` (`:774`) for the commit string only | No test |
| R14 | **When the job runs.** The workflow `lean-models` runs on a pull request, and on a push to `main`, in both cases only when the change touches `formal/lean/**`, `scripts/check-lean-formal-proofs` or the workflow file. A change to Rust, Solidity or JavaScript does not start it. A push to `superstructure/manifests` does not start it either. | Workflow `on:` block (`:7`) | No test |
| R15 | **What the job runs.** After checkout: install Lean (R12), build `lean4checker` (R13), run the checker on every package (R1 to R11), run the self-test (R16). The limit is 60 minutes. | Workflow (`:24`) | No test |
| R16 | **Self-test.** The self-test copies a package to a temporary folder, injects one violation and requires the checker to fail with a named message. It has 46 cases. Four must pass and 42 must be rejected. Many switch off earlier gates to show that a later gate catches the same violation. | `self_test` (`:991`) | It is the test |

### 2.3 Attaching a package to a part, and saying what it means

These rules are enforced by `scripts/check-superstructure`, which exists only on `superstructure/manifests`.

| # | Rule | Enforced by | Test |
| --- | --- | --- | --- |
| R17 | **Attachment.** A part attaches a package with a `[[proofs]]` entry in its `component.toml`: `package` is the package path and `covers` says which code the model was written from and what it leaves out. The path must exist. A part whose `core` is `true` must declare either a `[[proofs]]` entry with both fields or `proof_not_applicable`. It may not declare both. | `scripts/check-superstructure:1312` to `:1334` | No test in `scripts/test-check-superstructure.py`. Checked by hand on 2026-12-06: a missing path and both declared each give an `ERROR` |
| R18 | **Meaning in plain words.** A `[[proofs]]` entry has three lists. `rules_out` names an outcome the proofs exclude. `found` names a fault the model found. `not_covered` names something the proofs do not show. Every entry needs a non-empty `says`. A `rules_out` or `found` entry must name at least one theorem, and every named theorem must be a key of `[theorems]` in that package's `lean-check.toml`. A `not_covered` entry must set `checked_by` to `tests` or `nobody`. | `scripts/check-superstructure:1337` to `:1360` | No test in `scripts/test-check-superstructure.py`. Checked by hand on 2026-12-06: an unknown theorem name, an empty theorem list and a wrong `checked_by` each give an `ERROR`; a changed sentence with the name kept gives none |
| R19 | **An unchecked package makes no positive claim.** A package without `lean-check.toml` has no pinned theorem, so a `rules_out` or `found` entry for it is an error. PFSH02 is attached to `pq-privacy` with four `not_covered` entries and nothing else. | `scripts/check-superstructure:1341` to `:1360` | No test |
| R20 | **Status is read, not typed.** A `component.toml` does not record whether its package passes. That is read from the checker. | Nothing. **Convention.** | No test |

### 2.4 What is not built

Section 13 gives the evidence for each of these.

| # | Rule | Status |
| --- | --- | --- |
| R21 | **A link between a model and its code.** | Not built. One hand-run test covers NAVCoin arithmetic (Section 8). F4 |
| R22 | **A check required before a merge.** | Not built. F2 |
| R23 | **A check of PFSH02.** | Not built. F3 |
| R24 | **A notice when code changes under a model.** | Not built. F4 |
| R25 | **A written review procedure** for a changed statement, a changed digest, an `[[allow]]` entry or a new Lean version. | Not written (Section 12). O6 |

## 3. How the gates work

### 3.1 Order of the gates

Each run checks the layout once. For each package it then runs eight gates in this order: `lakefile`, `toolchain`, `source_scan`, `build`, `axioms`, `kernel_replay`, `manifest`, `executables`. The first failure stops that package. The other packages still run.

The gates overlap on purpose. The source scan is fast and gives a line number, but it reads text and text can be disguised. The axiom audit reads the compiled environment, which cannot be disguised by spelling, but the environment can hold a declaration the kernel never checked. The kernel replay closes that hole.

### 3.2 One attack, three gates

The self-test module `SNEAKY_MODULE` (`:941`) is a deliberate attempt to get a proof of `False` past the checker. It defines a command with `elab` that builds the names `bad` and `debug.skipKernelTC` from split strings, switches kernel checking off, and adds a theorem `bad : False` whose proof term is `True.intro`. It then states `theorem everything_false : False := bad` and lists it in the manifest.

| Gates switched off | Gate that rejects it | Message |
| --- | --- | --- |
| none | source scan (R5) | `import Lean` |
| source scan | axiom audit (R7) | `has no source position` |
| source scan, axiom audit, manifest | kernel replay (R8) | `(kernel) declaration type mismatch` |

The third row is the reason R8 exists. The manifest gate is switched off there too because it reads the same audit program as the axiom audit. That leaves the kernel replay as the only gate that can reject.

### 3.3 Fingerprints

The checker compiles `AUDIT_TEMPLATE` against the built package. For each user-written theorem it encodes the statement, as the kernel holds it, into a canonical string and hashes it with SHA-256.

- Binder names and metadata are dropped, and universe parameters are numbered by position. Renaming a bound variable changes nothing.
- The statement is hashed. The proof is not. A proof may be rewritten freely.
- A theorem is keyed by the name a user sees. Example: `"NavcoinVault.primary_split_redemption_par_extracts_profit" = "8b98636df85f1b815b2a49c056300d8a0532ccac1b1fa0579220cb70e077e68e"` in `formal/lean/navcoin-vault/lean-check.toml`.
- A definition is hashed in full: kind, type and, for a `def`, its body. The checker starts from every constant named in a pinned statement and follows references through types, values, constructors and recursor rules, staying inside the package.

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
4. **A definition no theorem refers to.** A function used only by an executable is not in `[definitions]`.
5. **The meaning of `Init`.** Core definitions such as `Nat` are fixed by the pinned Lean release.

## 4. What a green run establishes

### 4.1 The claim

When `lean-models` is green for a commit, these hold for each checked package on that commit:

1. The package built under `lake build --wfail`, with the `leanOptions` its lakefile declares (finding F7), and every declaration in its own modules was then re-checked by the Lean 4.20.0 kernel through `lean4checker`.
2. No theorem depends on any axiom except `propext`, `Classical.choice` and `Quot.sound`.
3. The set of theorem statements, and of the model definitions they reach, is exactly the set whose digests are in `lean-check.toml`.
4. The package has no dependency outside the Lean release.
5. The Lean binary and the `lean4checker` source matched their pinned SHA-256 digests.

Nothing else is established. "Green for a commit" means a run on that commit or on the last earlier commit that touched the three paths of R14.

The trusted base is: the Lean 4.20.0 kernel and its `Init` library, the `lean4checker` source at the pinned commit, the checker script, GitHub's runner, and the reader's own reading of the theorem statements.

### 4.2 CI run and local run

| Point | CI | Local run |
| --- | --- | --- |
| Lean binary | From the release tarball, digest checked (R12) | Whatever `lean` is on `PATH`, or `~/.elan/bin`. No digest check |
| Toolchain gate (R4) | Binding. One Lean is installed | Under `elan`, `lean` is a proxy that reads the package's own `lean-toolchain`, so the gate compares the pin with itself |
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
| `navcoin-vault` | yes, with 87 theorems | 8 | 103 | 178 | `navcoin_vault_check` | `execution-and-state` (4/3/3), `navcoin` (7/3/6) |
| `network-framing` | no | 5 | 34 | 66 | `network_framing_check` | `networking` (5/0/5) |
| `pft-lock` | no | 3 | 7 | 31 | `pft_lock_check` | `pft-token-bridge` (5/0/5) |
| `pfusdc-vault` | no | 3 | 13 | 26 | `pfusdc_vault_check` | `pfusdc-bridge` (5/0/5) |
| `validator-signer-guard` | no | 3 | 23 | 65 | `validator_signer_guard_check` | `validator-service` (5/0/6) |
| `wallet-proxy-safety` | no | 4 | 33 | 67 | `wallet_proxy_safety_check` | `wallet-proxy` (6/0/6) |
| `weth-vault` | no | 3 | 12 | 26 | `weth_vault_check` | `shielded-funding` (5/0/6) |
| **Checked total: 18** | 4 | 88 | **670** | **1,810** | 18 | 23 entries: 119 / 17 / 124 |
| PFSH02 (the root package) | yes | 10 | not pinned | not pinned | none | `pq-privacy` (0/0/4). **Not checked** |

On `main` the four checked packages have 35 Lean files, 377 theorems and 1,114 definitions.

Every package README names the commit its model was written from: `cade001b` or `cade001b2` in four packages, `bf29d01d7` in thirteen and `ad33891d7` in one. No tool compares that commit with the current code.

### 5.1 Why PFSH02 is skipped

- **How.** `EXCLUDED` (`:76`) has one entry, the `formal/lean` root. `EXCLUDED_OWNS` (`:82`) lists its three paths. `discover` (`:896`) looks for packages only in subfolders. Every run prints `NOT CHECKED: formal/lean`.
- **Why.** Its `lakefile.toml` requires Mathlib `v4.20.0`. That breaks R3 and R5.
- **What it holds.** Ten Lean files and 2,856 lines. PFSH02 is the name of the mathematics in `docs/security/peel-binius-shielded-pq-payments.md`. The package also holds results for PFSH03, the current version of the private-payment scheme, which adds a spend authorization. A text count finds 112 `theorem` and `lemma` declarations. A search with the checker's own comment stripper finds none of the 16 tokens in code.
- **What is known.** The text count is not a build, an axiom audit or a kernel replay. This spec's author did not build the package.

## 6. What each package rules out, found and leaves out

The sentences condense the `[[proofs]]` entries of the manifests, which the checker ties to pinned theorem names (R18). Whether each sentence matches its theorem was read by people. Every package also has an entry saying that nothing checks that the running code matches the rules, so that one is not repeated. In the theorem names the package prefix is left out.

### 6.1 The four packages on `main`

**`bridge-finality`**: three models, of the Ethereum finality verifier V1 and V2, of the export and refund lifecycle, and of the Solana deposit bridge. Headline theorem `v2_inductive_committee_ancestry_soundness` (`formal/lean/bridge-finality/BridgeFinality/VerifierV2.lean:855`).

- **Rules out.** The V2 verifier never accepts a receipt from a made-up validator committee (`v2_inductive_committee_ancestry_soundness`). The same receipt or the same proof tag is never accepted twice (`v2_no_receipt_replay`, `v2_no_nullifier_replay`). The stored checkpoint height never moves backwards (`v2_tip_height_monotone`). An exported packet cannot be both delivered and refunded (`l1_export_refund_mutual_exclusion`). On a `BFT_CHECKPOINT` route, bridging to Ethereum cannot create coins (`bft_route_cross_chain_supply_bound`). A Solana deposit is never credited twice (`solana_no_duplicate_deposit_credit`), and a deposit batch cannot add more coins than it claims (`solana_batch_cap_bound`).
- **Found.** One fault, the tenth of Section 7.
- **Assumes.** The SP1 proof programs are sound (`ProofSound`, `HandoffProofSound`). SP1 is the zero-knowledge proof system the bridges use. The Ethereum events the chain reads are correct and final.
- **Leaves out.** The proof programs. Operator-run routes. The live B24 contracts, a different contract set under `ops/b24-replacement/contracts`. Chain id, token code, size limits, the mint pause and the per-packet cap. Ten of the eleven non-zero field checks on a receipt. Overflow.

**`consensus-v2`**: one model, of the prepare, precommit and timeout rules in `crates/ordering_fast/src/consensus_v2.rs`. Headline theorem `bft_commit_agreement` (`formal/lean/consensus-v2/ConsensusV2/Safety.lean:539`).

- **Rules out.** Two different blocks cannot both become final at one height (`bft_commit_agreement`). A validator that follows the rules signs at most one first-stage vote, one final vote and one timeout per round (`honest_prepare_unique`, `honest_precommit_unique`, `honest_timeout_unique`). Its record of what it signed never moves backwards (`HonestStep.preserves`). Any two voting majorities share at least one honest validator, for every committee size (`bft_quorum_intersection_honest`). Under the merged timeout rule, genuine timeout votes are never refused (`highestTimeoutQcFixed_ok_of_authentic_prepare_qcs`) and the order of the votes cannot change the result (`highestTimeoutQcFixed_perm`).
- **Found.** Three faults, the first three of Section 7. The package is attached to two parts, which is why the table shows two `found` entries for each: the `consensus` entry lists faults 1 and 2, and the `mempool-and-ordering` entry lists faults 1 and 3.
- **Assumes.** Fewer than a third of the validators are faulty. An honest validator's signature cannot be forged. Both are hypotheses of the theorems.
- **Leaves out.** That the chain keeps producing blocks. Signature checking and hashing. The older Cobalt code. Networking, timers, storage, restarts, changes to the validator set, and the switch that turns on the merged timeout rule.

**`fastpay-v3`**: one model, of the two versions of the FastPay recovery rules in `crates/execution/src/owned_transfer_recovery.rs`. Headline theorem `certified_payment_cannot_be_cancelled` (`formal/lean/fastpay-v3/FastPayV3/Attestation.lean:177`).

- **Rules out.** A rival order cannot cancel a payment the validators have certified (`certified_payment_cannot_be_cancelled`). Two payments that spend the same coin cannot both be certified (`cross_lane_exclusivity_bft`). FastPay operations cannot create or destroy value (`traceFixed_conserves`). A coin that has been decided cannot be spent again (`no_conflicting_fences_for_ref`). Under the fixed rules, a certified payment cannot get stuck in recovery (`fixed_recovery_confirm_liveness`).
- **Found.** Three faults, numbers four to six of Section 7.
- **Assumes.** Fewer than a third of the validators are faulty. An honest validator never signs both a payment and the cancellation of a rival order. Signatures cannot be forged.
- **Leaves out.** More than one committee. The switch from the old rules to the fixed ones. The validator lock table. Signatures and hashes. Fee rules, the input-count cap, memos and the per-account coin cap.

**`navcoin-vault`**: one model of the NAV floor, backing capacity and settlement rounding, one of the route transitions and one of the per-source reserve. Headline theorem `computeBackingCapacityCeil_preserves_invariant` (`formal/lean/navcoin-vault/NavcoinVault/MarketPolicy.lean:433`).

- **Rules out.** You cannot take out more than you put in (`primary_split_redemption_fixed_with_floor_base_value`). Coins cannot appear or vanish when they move to Ethereum and back (`steps_preserves_valid`). A paused route cannot issue coins or send more to Ethereum (`paused_route_refuses_live_transitions`), and pausing cannot lock coins in (`exit_step_independent_of_liveness`). A redemption cannot be paid from reserve that belongs to another source (`source_redeem_draws_only_on_named_source`). The published price floor and mint room are never overstated (`computeBackingCapacityCeil_preserves_invariant`).
- **Found.** Three faults, numbers seven to nine of Section 7.
- **Needs.** The split-redemption, paused-mint and mint-room results hold under the corrected rounding rule only.
- **Leaves out.** That the chain refuses a mint which would leave supply unbacked: it does not do that. Overflow, replay, expiry, stale prices and signatures. The reserve proof and the Ethereum receipt proofs, which `navcoin-reserve-proofs` models.

### 6.2 The fourteen packages on `superstructure/manifests` only

None of these found a fault. Each is attached to one part.

| Package | Model of | Rules out | Leaves out |
| --- | --- | --- | --- |
| `crypto-provider` | The signature check with a cache of 64 ready keys, and the `pf` address check, in `crates/crypto_provider` | The cached check never gives a different answer from the plain one (`preparedVerify_eq_reference`). The cache never holds a wrong key or more than 64 keys. Four signing labels differ (`signature_contexts_pairwise_distinct`). A signed transaction carries an address in its one lowercase form only (`parseCanonicalAddress_rejects_noncanonical`) | That the signature scheme is secure. About 25 other signing labels. Whether the checksum catches a mistyped address |
| `debug-shielded-pool` | The debug shielded pool in `crates/privacy`, which runs on local, test and devnet chains only | The same note cannot be spent twice (`spendNote_rejects_reuse_reachable`). Spending cannot create or destroy value. The list of spent notes only grows | Orchard itself: its pool accounting, spent-note list, value balance and circuit have no model. Balances asset by asset. A mint that fails halfway |
| `dex-orderbook` | Price comparison, the fill limit and cancellation in `crates/execution/src/fees_offer_planning.rs` | An order never fills at a worse price than its limit (`fillOffer_preserves_wf_and_price`). It never gives out more than it offered. Locked funds cannot vanish (`cancelOffer_conserves_funds_and_blocks_reuse`) | The exact size of a fill. Matching against many orders and who goes first. Reserves, fees, expiry. The locked balance is a device of the proof; the Rust has no such record |
| `execution-ledger` | Plain PFT transfers and the fee for a rejected transaction, in `crates/execution` | A transfer cannot create or destroy PFT (`transfer_conserves_supply`). The same transfer cannot run twice (`transfer_rejects_replay`). Nobody spends more than they have or falls below the reserve of 10. A failed transaction's fee cannot be charged twice (`fee_claim_tec_never_double_claimed`) | That burned fees are really gone: the burned total exists only in the model. Money held outside plain accounts. Signatures and parsing. Two-signer fee claims. Storage and the state root |
| `fastswap-model` | The FastSwap safety model in `crates/fastswap_model` | The same coin cannot be spent by two different swaps (`fastswap_no_conflicting_effects_qcs`). A swap cannot be both confirmed and cancelled. It cannot take effect unless confirmed first (`fastswap_effects_requires_confirm`) | The swap code that runs on the chain. Validator set changes, crashes and expiry. That a swap ever completes |
| `identity-flags` | The flag rule of `docs/specs/identity-flag-pipeline-spec-20261023.md` | A flag cannot be set without two owners agreeing (`divergent_replay_never_flags`). Missing or broken data never produces a flag. An operator who meets the strict profile is never flagged. In shadow mode a flag never costs a seat (`shadow_only_never_holds`) | The pipeline code: the proofs restate the specification. The full four-run replay. Whether the model's judgement about an operator is right |
| `message-protocol` | Pointer flags, the bytes to sign and recipient entries, in `docs/specs/message-protocol-v1.md` and the wallet proxy | A pointer carries exactly one visibility setting (`validPointerFlags_mutually_exclusive_visibility`). It holds either the message or a link, never both. Two different messages never produce the same bytes to sign (`signingPreimage_injective`). A sealed message never names its recipient's account | That the JavaScript checks the sizes inside a recipient entry. That it refuses a message with no visibility set. Encryption and signatures. The wire encoding. The badge rule is in the specification only: no code implements it |
| `navcoin-reserve-proofs` | The arithmetic of the reserve overlay, the witness size bounds and the fee spread in `crates/nav_reserve_protocol` and `crates/pftl_uniswap_proofs` | The reserve total cannot wrap around or be padded with a zero entry (`overlayTotal_eq_some_iff`). A packet cannot claim more than its proof plus the overlay. A block cannot count as final with too few signers: 3 of 4, 5 of 6, 43 of 64 (`quorumThresholdNat_gt_two_thirds`). A witness is refused above 64 committee members or 64 earlier blocks (`witnessBoundsOk_bounds`) | That the committee which signed is the real validator set. Hashes. Signatures. The SP1 program and the Ethereum verifier contracts. About 30 field comparisons in the receipt statement |
| `network-framing` | Port assignment, message framing and the fault-injection tool in `crates/network` | A message framed for one chain cannot pass the check on another (`verify_binds_domain_and_payload`). A changed payload cannot pass. Two nodes never share an address and port (`buildPeers_nodup_host_ports`). The fault-injection tool cannot invent messages (`applyFaultPlan_no_fabrication`) | SHA3-384 and the text that goes into it. The first two results assume that two different inputs of equal length never hash to the same value. The real network connection. Host name checks |
| `pft-lock` | The lock contract `PFTLockV1.sol` | The contract cannot pay out more than was locked (`releaseTokens_preserves_valid_and_marks_consumed`). The same withdrawal or burn cannot be released twice (`releaseTokens_rejects_replay_reachable`). Two locks never share a number | That a release matches a real burn. That what is locked stays within the token's fixed supply. That the PFT token is well behaved, which the proofs assume. The permit path and re-entry |
| `pfusdc-vault` | The vault contract `ERC20BridgeVaultV2.sol` | The same deposit cannot be recorded twice (`depositV2_rejects_replay_reachable`). The same withdrawal or burn cannot be paid twice. A paused vault takes no deposits and pays no withdrawals (`paused_blocks_deposit`). Only the owner can pause it or hand it on (`setPaused_rejects_non_owner`) | That pfUSDC in circulation is backed by the vault: the model has no pfUSDC supply. The proof check. The other bridge contracts. Re-entry and overflow |
| `validator-signer-guard` | The consensus signing guard in `crates/node/src/validator_signer_guard.rs` | A validator cannot sign two different messages for the same round (`guard_no_double_sign_reachable`). It cannot sign for an older round (`guard_rejects_regression`), for another chain, or after its record failed to save (`guard_rejects_when_poisoned`). It cannot be pushed more than 28,800 steps ahead (`allowance_at_bounded`) | Signatures that skip the guard: transport login, Task Node binding and block attendance. Restarts and crashes. The FastPay and FastSwap signing records |
| `wallet-proxy-safety` | Access rules and admission in `wallet-proxy/server.js`, and the certificate outbox | A request or command not on the public list is never treated as public (`post_unclassified_requires_auth`). The proxy cannot be opened to the network without tokens and a list of allowed sites (`nonloopback_requires_tokens_and_origins`). The local session is never given to another machine or website. Admitting one request never takes a user past the rate limit (`admission_preserves_valid`). A waiting certificate's ID cannot be reused for a different operation (`enqueue_rejects_pending_conflict`) | That the login check itself is done correctly. Reuse of a finished certificate's ID after its record is dropped: 7 days or the latest 1,024. Saving to disk. The connection layer and the job runners |
| `weth-vault` | The WETH vault contract `WETHBridgeVaultL1.sol` | The vault always holds 1,000,000,000 wei for each pfETH atom owed (`depositAtoms_preserves_valid_and_marks_seen`). The total owed fits in 64 bits. The same deposit, withdrawal or burn cannot be paid twice. A paused vault takes nothing in and pays nothing out, and only the owner can pause it (`setPaused_rejects_non_owner`) | That a withdrawal matches a real burn. Handing the vault to a new owner. What happens to the money after it leaves the vault. The privacy of the shielded pool |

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

"In the release" means: in the tag `v0.5.0-devnet2` (`9f04bf2a2`), the release recorded as running (Section 9). None of the three activation heights below is recorded as set on that chain.

| # | Package | Fault | Theorem that records it | Fix | In the release | Rust or Solidity test of the fix |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `consensus-v2` | Under the released timeout rule, a height could get stuck: every group of timeout votes was refused. The rule's answer also depended on the order of the votes. | `bug1_every_quorum_deadlocks_highestTimeoutQc`, `bug1_highestTimeoutQc_order_dependent` | PR #367, a merged timeout rule from `consensus_v2_timeout_qc_merge_activation_height` | No. Merged on `main`, not deployed or activated | `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4` |
| 2 | `consensus-v2` | A validator can time out and then still cast its final vote in the same round, so it refuses the next fresh proposal. | `bug2_timeout_then_precommit_stalls_next_view` | None. Kept, because it costs one extra round (issue #375) | The behaviour is in the release | `timeout_then_same_view_precommit_costs_one_view_then_commits_n4` |
| 3 | `consensus-v2` | A proposer that signed a wrong block locked itself out of proposing the right one in that round. | `pre_fix_reproposal_burns_vote_lock` | Commits `eb0981e71` and `f684e216a` (2026-11-20), no activation height | Yes | `a_spent_view_is_reported_before_a_required_reproposal` |
| 4 | `fastpay-v3` | A rival order could cancel a payment that already held a certificate. | `live_cross_lock_cancellation_exploit`, `live_cross_lock_cancel_before_reveal_window` | PR #366, fixed recovery rules from `fastpay_recovery_v2_activation_height` | No | `timing_attack_shadow_cancel_is_refused_after_activation`, `revealed_certificate_blocks_cross_lock_cancel` |
| 5 | `fastpay-v3` | Two certificates for one payment, from two signer sets, froze its recovery. | `live_multisubset_reveal_deadlock_6v`, `live_multisubset_reveal_deadlock_general` | PR #366, same height | No | `two_quorum_subsets_deadlock_before_activation_and_confirm_after` |
| 6 | `fastpay-v3` | A repeated reveal was refused when the reveal table was full. | `live_capacity_check_before_dedup_bug` | PR #366, same height | No | `duplicate_reveal_at_full_table` |
| 7 | `navcoin-vault` | Redeeming coins one at a time paid out more than redeeming them together. | `primary_split_redemption_par_extracts_profit` | PR #368, from `navcoin_vault_safety_v1_activation_height` | No | `split_redemption_cannot_extract_rounding_atoms_after_activation` |
| 8 | `navcoin-vault` | The published room to mint could be far too high. | `computeBackingCapacity_floor_violates_invariant_default_scale` | PR #368, same height | No | `compute_backing_capacity_never_violates_post_mint_invariant` |
| 9 | `navcoin-vault` | The issuer could mint into a paused route. | `paused_b23_credit_mints_supply_counterexample` | PR #368, same height | No | `b23_mint_route_rule_follows_activation_height` |
| 10 | `bridge-finality` | The first Ethereum verifier (V1) accepted a receipt from a made-up validator committee. The fault was known before. The proof reproduces it. | `v1_p0_01_forge_checkpoint_and_accept_unauthenticated_committee` | The V2 contract, commit `5806f08ad` (2026-11-11) | The V2 source is. Which verifier each deployed market contract uses is not recorded | `testRejectsMadeUpCommittee` (Foundry) |

Fault 1 is the one the repository itself records as a live risk: `docs/specs/mempool-and-ordering-v1.md` lists it as its high-severity gap G-H1 and notes that a chain already halted by it cannot ratify its own fix.

## 8. Rust against Lean: what is tested

The model is tied to its code in one place. `rust_and_lean_agree_on_floor_capacity_and_settlement` (`crates/execution/src/navcoin_vault_safety_tests.rs:1061`, on `superstructure/manifests` only) feeds the same lines to the Rust functions and to the model's own functions, through `lake exe navcoin_vault_check --differential`. It compares the NAV floor, the backing capacity under both roundings, the settlement base value under both roundings and the two multiplier steps. Every result must match exactly.

- It is marked `#[ignore]` because it needs `lake`. It is not run in CI.
- It covers arithmetic only. It compares no route transition, no consensus rule and no contract.
- This spec's author did not run it. The author ran the Lean side alone for Section 11.

The model's other seventeen executables run the model against itself on fixed inputs. They do not call the Rust or the Solidity.

## 9. What is live on a chain

A proof is not deployed. What can be live is the code a proof is about, and the fix a proof prompted. The table repeats what the repository records.

| Subject | What the repository records | Record |
| --- | --- | --- |
| The chain | One network, `postfiat-wan-devnet-2`, with six Foundation-administered validators on `v0.5.0-devnet2`, read at height 2059 on 2026-11-30. Finality is Consensus v2. Quorum is 5 of 6. | `docs/status/network-status.md` |
| The Lean part | The tag `v0.5.0-devnet2` (`9f04bf2a2`) contains no Lean package, no checker and none of PRs #366, #367 and #368. | Tag history |
| `consensus-v2` | Consensus v2 with the released timeout rule (`Strict`) is active. The merged timeout rule, which the package also proves, is on `main` and not deployed or activated. | `docs/specs/mempool-and-ordering-v1.md`, Section 7 |
| `fastpay-v3` | The fixed recovery rules start at `fastpay_recovery_v2_activation_height`. The repository holds no record that the height is set on a running chain. | `docs/status/master-state.md`; the `fastpay` manifest |
| `navcoin-vault` | The corrected rounding starts at `navcoin_vault_safety_v1_activation_height`. It is not active: the same release, read at height 2255 on 2026-12-02, predates PR #368. | `docs/specs/navcoin-vault-v1.md` |
| `bridge-finality` | The library verifiers are compiled into `postfiat-node`. Three SP1 guest families secure live mainnet USDC routes on the devnet. The deployed `pfusdc-egress` ELF differs from `main`, and clean source rebuilds of the three are unverified. | `docs/specs/bridge-core-v1.md` |
| PFSH02 | PFSH03, the current version of the private-payment scheme, is on the devnet, activated at block 1910. The package is not checked. | `docs/status/network-status.md` |

So on the recorded chain the released timeout rule runs, the FastPay recovery rules are the old ones and the NAVCoin rounding is the old one. Faults 1 and 4 to 9 are possible there. What each costs, as the manifests record it: fault 1 can stop the chain at a height; faults 4 and 5 can leave a certified payment unpaid, with no value created; fault 6 refuses a repeated request; fault 7 lets a redeemer draw more from the reserve than they paid in; fault 8 overstates a published figure that no mint reads; fault 9 lets an issuer mint on a paused route. The network status page says not to put real value on this network.

## 10. The two published posts against the code

Both were published on 2026-11-30.

| Post | What it says | How it stands at `ed1ec35fb` |
| --- | --- | --- |
| [Lean Verification on Post Fiat](https://postfiat.org/blog/lean-verification-on-post-fiat/) | Four packages: NAVCoin vault, Consensus v2, FastPay v3 recovery and Bridge Finality. Each compiles on Lean 4.20.0 with no dependency, no `sorry` and no custom axiom. A Lean proof is about a model, not the Rust or Solidity. | Agrees with CI runs 46772484837 and 47577907515 and with Sections 1 and 4 |
| The same post | Four `--oracle` test suites compare the compiled models with the Rust and with Foundry: `crates/execution/tests/lean_navcoin_oracle.rs`, `crates/ordering_fast/tests/lean_consensus_v2_oracle.rs`, `crates/execution/tests/lean_fastpay_v3_oracle.rs` and `crates/ethereum-contracts/test/LeanBridgeFinalityOracle.t.sol`. All four pass with zero disagreements. | The four files are on neither `main` nor `superstructure/manifests`. No `Main.lean` has an `--oracle` mode. The repository holds the one test of Section 8 |
| The same post | The CI gate disallows custom `leanOptions`. | The gate allows seven option names and every `linter.*` option (R3). Two packages set `warningAsError = true` |
| The same post | A theorem `systemExecution_4v_commit_witness` shows the consensus hypotheses can be met. | Not in the package. The pinned theorems for that are `systemExecution_nonvacuous_commit_f0` and `systemExecution_nonvacuous_commit_f1` |
| [A Hands-On Lean 4 Tutorial for Blockchain Engineers](https://postfiat.org/blog/hands-on-lean-4-tutorial-for-blockchain-engineers/) | A teaching example, `TinyVault`, proved and compared with a Rust reference. It says that Post Fiat uses Lean 4 for its own protocol packages and points to the first post. It states that a proof is about a model and lists what its example does not prove. | Agrees. `TinyVault` is not part of this repository |

This spec claims neither less nor more than the packages establish: four packages are on `main`, their theorems are checked, and the repository holds one hand-run comparison with the Rust.

## 11. Worked examples, with numbers from the code

### 11.1 NAVCoin: the published room to mint

Inputs: assets `A` = 100,000,000 (one dollar, counted in hundred-millionths, the unit `usd_e8`), supply `S` = 999,999,999,999,999,999 atoms, NAV floor `F` = 100,000,000, unit scale `U` = 10^18. Lines sent to `lake exe navcoin_vault_check --differential` on 2026-12-06, and the model's answers:

| Line | Answer: required backing, room in `usd_e8`, room in atoms |
| --- | --- |
| `capacity_legacy 100000000 999999999999999999 100000000 1000000000000000000` | `ok 99999999 1 10000000000` |
| `capacity_ceil 100000000 999999999999999999 100000000 1000000000000000000` | `ok 100000000 0 0` |

Under the old rule the published room is 10,000,000,000 atoms. The exact room is 1 atom: the executable's third check finds `exactCap == 1`. `computeBackingCapacity_floor_violates_invariant_default_scale` (`formal/lean/navcoin-vault/NavcoinVault/MarketPolicy.lean:263`) states the old figures and that minting the published room, or even 2 atoms, breaks the backing invariant. `computeBackingCapacityCeil_preserves_invariant` (`:433`) states that under the corrected rule, for all `A S F U` and any mint up to the published room, a backed state stays backed. The Rust test `compute_backing_capacity_never_violates_post_mint_invariant` asserts the corrected figure 100,000,000.

### 11.2 NAVCoin: redeeming one atom at a time

With `nav_per_unit` = 1,000,001 and `denom` = 1,000,000:

| Line | Answer | Meaning |
| --- | --- | --- |
| `base_ceil 100 1000001 1000000` | `ok 101` | Buying 100 atoms costs 101 |
| `base_ceil 1 1000001 1000000` | `ok 2` | Old rule: redeeming 1 atom debits 2, so 100 redemptions pay 200 |
| `base_floor 1 1000001 1000000` | `ok 1` | Corrected rule: 100 redemptions pay 100 |
| `capacity_ceil 100000000 1000 0 1000000000000000000` | `err` | A NAV floor of zero is refused |

`primary_split_redemption_par_extracts_profit` (`formal/lean/navcoin-vault/NavcoinVault/MarketPolicy.lean:646`) holds the first three numbers. `primary_split_redemption_fixed_with_floor_base_value` (`:681`) holds the corrected rule for every list of parts. The Rust test `split_redemption_cannot_extract_rounding_atoms_after_activation` holds the same case.

### 11.3 Consensus: majority and the released timeout rule

The model sets the majority at `q = 2n/3 + 1` and the fault bound at `f = (n-1)/3`. With four validators `q` is 3 and `f` is 1. With six, `q` is 5 and `f` is 1. `bft_quorum_intersection_honest` (`formal/lean/consensus-v2/ConsensusV2/Quorum.lean:259`) states that any two majorities share at least `f + 1` validators, so one that is honest, for every committee size. The executable `consensus_v2_check` checks the arithmetic for `n` = 1 to 100.

The same executable, step 5, takes four validators holding two certificates for one block, signed by {0,1,2} and by {0,1,3}. It reports: `all 5 quorums (3-of-4 and 4-of-4) are refused by the released rule` and `all 5 quorums are accepted with ref1 by the merge rule`. That is fault 1, as a concrete trace.

### 11.4 FastPay: seven signer sets for one payment

The executable `fastpay_v3_check` uses six validators with a majority of 5. One payment can be certified by 7 signer sets: six of 5 validators and one of 6. It reports: the old rules `accepts BOTH subsets -> 2 reveals stored for same lock_id` and then `refuses the decision with .invalidRecovery (Bug 2 reproduced)`. The package numbers its faults 1 to 3; they are faults 4 to 6 here. For the same payment the fixed rules make `All 7 quorum subsets collapse to exactly 1 reveal entry`. For fault 4 it reports that the old rules cancel a rival order with no validator evidence, and the fixed rules refuse with `.insufficientQuorum 0 5`. Value stays at 600 through every step.

### 11.5 The lakefile gate: names, not values

Measured on 2026-12-06 on a copy of `dex-orderbook` with a new definition that has an unused argument:

| Edit to the copy | Lakefile gate | Build gate |
| --- | --- | --- |
| None | passes | fails on `lake build --wfail` |
| Add `[leanOptions]` with `linter.unusedVariables = false` | passes | passes |
| Add `[leanOptions]` with `warningAsError = false` | passes | fails; the command-line `--wfail` wins |

## 12. How a proof is added, changed and reviewed

No document in the repository describes these steps. They are what the checker and the workflows accept.

**Add a package.**
1. Create `formal/lean/<name>/` with `lakefile.toml` (R3), `lean-toolchain` reading `leanprover/lean4:v4.20.0` (R4), sources that import only `Init` and the package's own modules (R5), a `README.md` (R2a) and, if wanted, a `Main.lean` with an executable (R10).
2. Run `lake build --wfail` in the folder.
3. Run `scripts/check-lean-formal-proofs --print-theorems formal/lean/<name>`. It prints the `[theorems]` and `[definitions]` tables. Save them as `lean-check.toml`, with an `executables` list.
4. Run `scripts/check-lean-formal-proofs`. It finds the new package by itself (R1) and fails until every gate passes.
5. Add a `[[proofs]]` entry with `package`, `covers` and the three lists to the `component.toml` of the part (R17, R18). Run `scripts/check-superstructure`.
6. Open a pull request. `lean-models` runs because `formal/lean/**` changed. The `superstructure` job runs on every pull request.

**Change a theorem or a model definition.** Edit, then repeat step 3. The digest changes in `lean-check.toml`. That diff is the only record that a statement changed, and whether it was weakened is for a reviewer to read (Section 3.4).

**Change the Lean version.** Change `lean-toolchain` in 18 packages and at the root, `LEAN_VERSION` in the workflow, `lean-release.sha256`, `LEAN4CHECKER_TAG` and `LEAN4CHECKER_COMMIT` in the checker (`:118`), and `lean4checker.sha256`. Then regenerate the eighteen `lean-check.toml` files if any digest moved. Nothing tests this path.

**Permit a forbidden token.** Add an `[[allow]]` entry with `file`, `token` and `reason` to the package's `lean-check.toml`. The checker requires only that `reason` be non-empty. No document says what reason is acceptable.

**Review.** The first post of Section 10 lists what a person must check: that no statement was weakened or given an extra precondition, that every assumption matches reality, that each general theorem has a concrete witness, and that the model matches the code. `.github/CODEOWNERS` assigns the checker, both pin files and every `lean-check.toml` to one owner. No file requires these checks, and no check is required before a merge (R22, R25).

## 13. Findings

Severity: **high** means a reader can be misled about what is guaranteed, or a proof can change with no check. **Medium** is a gap in evidence. **Low** is hygiene.

| # | Finding | Severity |
| --- | --- | --- |
| F1 | **The published post describes four test suites that the repository does not hold.** "Lean Verification on Post Fiat" names four `--oracle` files and says all four pass. The four files are on no branch of the public repository (read 2026-12-05). The repository holds one hand-run test for NAVCoin arithmetic (Section 8). The post also names a theorem the package does not have (Section 10). | High |
| F2 | **Nothing requires a check before a merge.** `main` and `superstructure/manifests` are not protected and have no rulesets (read 2026-12-05). `lean-models` is not required. It also does not run on a push to `superstructure/manifests` (R14). Every change to `formal/lean` on that branch so far came through a pull request. A direct push would have no run. | High |
| F3 | **PFSH02 is checked by nothing.** It is attached to `pq-privacy`, a core part, with four `not_covered` entries. Its 112 declarations have no pinned statement, no axiom audit and no kernel replay. | High |
| F4 | **No tool notices when code changes under a model.** Measured on `main`: `crates/crypto_provider/src/lib.rs` and `crates/crypto_provider/src/address.rs` changed in 4 commits after `bf29d01d7`; `wallet-proxy/server.js` and `wallet-proxy/fastpay-certificate-outbox.js` also in 4. PR #530 (`6f5704560`, 2026-12-05) changed `PFTLReceiptFinalityVerifierV2.sol` and `PFTLUniswapPrimaryMarketV2.sol` by 175 added and 138 removed lines, and no file of `bridge-finality` changed. The checker still passes. Whether that model still matches the contract was not checked by this author. | High |
| F5 | **Fourteen of the eighteen checked packages are not on `main`.** They exist on `superstructure/manifests` only. The map shows them as proofs of their parts. PR #429 would bring them to `main`. | Medium |
| F6 | **The manifest check is green in CI while no part is assured.** CI runs `scripts/check-superstructure` without `--strict`, which exits 0 at `a18687648`. With `--strict` it exits 1 with 49 gaps. For this part: `spec-fact-check` never reviewed. No part requires the `model-proof` assurance method and no such record exists. | Medium |
| F7 | **The lakefile gate checks option names, not values** (Section 11.5). A `linter.*` option set to false hides the warnings R6 would turn into failures. The docstring of the checker (`:9`) says `leanOptions` is not allowed; the code (`:110`) allows it. None of this can make a false theorem pass R7 to R9. | Low |
| F8 | **The plain-words rule has no test.** R17 and R18 are not exercised by `scripts/test-check-superstructure.py`, and a changed sentence with the theorem name kept passes (R18). | Medium |
| F9 | **A local run does not verify its tools** (Section 4.2). | Low |
| F10 | **Gaps in the self-test.** No scan case for seven tokens (R5). No case for an extra key in `[[lean_lib]]`, a non-empty `lake-manifest.json` or the pin-file commit check. | Low |
| F11 | **`[[allow]]` has no written criteria.** No package uses it. | Low |
| F12 | **`Init` is not replayed.** The Lean release digest is the only check on the core library. | Low |

F13, closed here: the summary of the `formal-proofs` manifest named PFSH02 only, and the spec of the part was the README of the one unchecked package.

## 14. The new chain, and choices for the founder

### 14.1 What changes for this part on the new chain

The new devnet is the present node software with three changes, on a new genesis. For this part:

- **The checker, the job and the packages do not change with the genesis.** They check files, not a chain.
- **The three changes touch code that models were copied from.** The keyed state engine: no model covers storage or the state root, and `execution-ledger` says so. Compact votes: `consensus-v2` models the vote rules, not the vote format or the signature scheme; `validator-signer-guard` keys its record by kind of message, height and round. Root-key accounts: `crypto-provider` models four signing labels of ML-DSA-65 and nothing of SLH-DSA or ML-DSA-87; no model covers appointing or replacing an everyday key. No tool will flag any of this (R24).
- **The present chain is frozen.** Everything in Section 9 describes it. None of it carries over as a record.

### 14.2 Choices for the founder

Each is the founder's to decide. Nothing here decides it.

| # | Choice | A | Cost of A | B | Cost of B |
| --- | --- | --- | --- | --- | --- |
| C1 | Are the seven gated fixes on from genesis? (O1) | On from genesis: the release that starts the chain applies faults 1 and 4 to 9 as fixed, with no amendment | The old rules never run on the new chain, so there is nothing to compare against. Every validator must run that release at genesis | Behind an amendment, as on the present chain | The faults stay possible until an amendment passes. A chain stopped by fault 1 cannot ratify its own fix |
| C2 | Is PFSH02 checked? (F3, O2) | Add a job that downloads Mathlib, builds the package, audits its axioms and pins its statements | A long job on every proof change. Its size and time were not measured. A one-time effort to pin 112 statements | Leave it unchecked and show it as unchecked | The post-quantum privacy mathematics stays a claim without a machine check |
| C3 | Are the checks required? (F2, O3) | Require `lean-models` and `superstructure` on `main` and on `superstructure/manifests`, and a review by the code owner for the four proof files | A repository setting. Pull requests wait for the Lean job: 10 to 55 minutes in the runs of 2026-12-05. Pushes to the manifests branch must go through pull requests | Leave it as it is | Any merge can weaken a proof or skip the check |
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
| O6 | No written review procedure exists for a changed proof. | Medium | Write the four checks of Section 12 into the repository. Requiring them is C3 |
| O7 | Two open pull requests would add FastPay proofs, #513 and #534. The `lean-models` run of each waits for an action on GitHub, so neither has a finished result. | Medium | Approve the run or rerun it |
| O8 | Findings F7 to F12. | Low | No next step planned |

## 16. How to check this spec

The checker needs Lean 4.20.0 and a `lean4checker` binary built from the tarball pinned in `formal/lean/lean4checker.sha256`, named by `LEAN4CHECKER`.

```bash
# R1 to R11: every package. Ends "PASS: 18 Lean model package(s) ... 670 theorems and 1810 definitions"
scripts/check-lean-formal-proofs

# R16: ends "SELF-TEST PASSED: 46 cases"
scripts/check-lean-formal-proofs --self-test

# R9: print the tables a package should pin
scripts/check-lean-formal-proofs --print-theorems formal/lean/dex-orderbook

# R17 to R20: exits 0. With --strict it exits 1 on the 49 assurance gaps (F6)
scripts/check-superstructure
python3 scripts/test-check-superstructure.py      # 56 tests

# Section 5: package counts
python3 -c "import tomllib,glob;[print(p.split('/')[2],len(m['theorems']),len(m['definitions'])) for p in sorted(glob.glob('formal/lean/*/lean-check.toml')) for m in [tomllib.load(open(p,'rb'))]]"

# Section 11.1 and 11.2: the model's answers
cd formal/lean/navcoin-vault && lake exe navcoin_vault_check --differential

# Section 8: Rust against Lean. Needs lake on PATH. Not run by this spec's author.
cargo test -p postfiat-execution --lib rust_and_lean_agree -- --ignored --nocapture

# F2: branch protection answers "Branch not protected"
gh api repos/postfiatorg/postfiatl1v2/branches/main/protection

# CI runs: 47577907515 (a18687648), 46772484837 (52a15182a)
gh run view 47577907515 --repo postfiatorg/postfiatl1v2
```

## 17. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-11-26 | The PFSH02 Mathlib package and its README are added at the root of `formal/lean`. | PR #280, `b121df606` |
| 2026-11-30 | The checker, the `lean-models` workflow, both pin files and the first package, `bridge-finality`, are added. `navcoin-vault` and `consensus-v2` follow the same day with PRs #368 and #367. | `816b6fa34`, `9119f856e`, `0bbd1d07f` |
| 2026-12-01 | `fastpay-v3` is added with PR #366. Statements and definitions are pinned by SHA-256 fingerprint. `CODEOWNERS` gains the proof files. General timeout liveness and non-vacuity theorems close the day. | `9aa76b4c1`, `b1f5eb74d`, `52a15182a` |
| 2026-12-01 | Component manifests are added on `superstructure/manifests`. A part attaches a package with `[[proofs]]`. PR #429 opens. | `c198bb6ab` |
| 2026-12-02 | Fourteen more packages are added on `superstructure/manifests`. Every `[[proofs]]` entry states in plain words what it rules out, what it found and what it does not cover. | `ad33891d7` and the fourteen package commits |
| 2026-12-02 | A process spec for the proof system is drafted. Its rules R1 to R20 are re-verified here. | PR #473 |
| 2026-12-05 | PR #530 changes the V2 verifier contract. The `bridge-finality` model is not updated. | `6f5704560` |
| 2026-12-06 | This spec is written. It replaces `formal/lean/README.md` as the spec of the `formal-proofs` part. That README stays as a supporting document for PFSH02. | This document, v1 |
