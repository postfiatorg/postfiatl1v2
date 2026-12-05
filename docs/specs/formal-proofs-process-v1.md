# Formal Proofs Process Specification v1

**Status:** Implemented on the branch this spec describes, which is not yet merged to `main`. On `main` the same checker and CI job run over 4 of the 17 packages (Section 5). Each rule below names what enforces it. Two rules (R2a, R20) are conventions that no tool enforces, and no repository setting requires the CI job before a merge (open item G1).
**Version scope:** `postfiatl1v2` commit `ad33891d7` (branch `superstructure/manifests` plus the plain-words proof entries). `scripts/check-lean-formal-proofs` was last changed at `b1f5eb74d` (PR #426). `.github/workflows/lean-formal-verification.yml` was last changed at `816b6fa34` (PR #369). `scripts/check-superstructure` was last changed at `4585ca45c`. Both the checker script and the workflow are byte-identical on `main` at `5b7640b34`.
**Component:** `formal-proofs` (`superstructure/formal-proofs/component.toml`)
**Code:** `scripts/check-lean-formal-proofs` (1,306 lines of Python with one embedded Lean program), `.github/workflows/lean-formal-verification.yml`, `scripts/check-superstructure`, `.github/workflows/superstructure.yml`, `.github/CODEOWNERS`, and the pin files `formal/lean/lean-release.sha256`, `formal/lean/lean4checker.sha256` and `formal/lean/*/lean-toolchain`.
**Subject:** the 18 Lean 4 packages under `formal/lean`. 17 are checked. One, PFSH02, is not.
**Last full run, 2026-12-02, at this commit:** a local run, not a CI run (Section 4.2 gives the difference). `scripts/check-lean-formal-proofs` passed on 17 packages, 615 theorems and 1,738 definitions in 3 minutes 33 seconds. `--self-test` passed all 46 cases in 4 minutes 38 seconds. Lean was 4.20.0 from `elan`. The `lean4checker` binary was built from a source tarball whose SHA-256 equals the pinned digest.
**Lean package of this component:** none. This component is the proof system. The manifest declares `proof_not_applicable`.

## 1. What this component does

Other components attach Lean 4 packages to themselves as evidence. This component owns the rules those packages must meet, the script that enforces the rules, the pinned tools the script runs, and the CI job that runs the script. It answers one question: when a page says a Lean package "passes the checker", what exactly has been established?

### 1.1 Limits, stated first

1. **A pass says nothing about the running code.** Every package is a model written by hand from Rust, Solidity or a design document. Nothing extracts a model from the code and nothing runs the two against each other. If the code changes, the model does not change and the checker still passes. The checker's own last line says: `This does not verify the Rust or Solidity code.` The CI job does not run when code changes (R14).
2. **A pass says nothing about whether a theorem is worth having.** The checker confirms that each statement is proved and that it has not changed since it was pinned. It does not judge whether the statement is strong, whether its hypotheses can be met, or whether the model leaves out the check that matters. Each package README lists what its model leaves out. Those lists are written and read by people.
3. **PFSH02 is not checked by anything.** The package at the root of `formal/lean` needs Mathlib. The checker skips it by name and no CI job builds it. Its README claims no `sorry` and no custom axiom. That claim has no automated evidence (open item G2).
4. **Nothing forces the checks to run before a merge.** On 2026-12-02 the `main` branch of the public repository has no branch protection and no rulesets. The CI job is not a required check and the CODEOWNERS review of fingerprint files is not required (open item G1).
5. **The plain-words summaries are checked for names only.** A manifest entry that says what a package rules out must name a pinned theorem. No tool checks that the sentence matches the theorem (open item G4).
6. **The Lean core library is trusted.** The kernel replay re-checks the package's own modules. It does not replay `Init`, which comes from the pinned Lean release (R8).

### 1.2 Out of scope

- What any single package proves. That is in the package README and in the spec of the component the package is attached to.
- The PFSH02 mathematics. See `formal/lean/README.md` and `docs/security/peel-binius-shielded-pq-payments.md`.
- The Rust and Solidity test suites, the fuzz harnesses and the SP1 guest programs.
- The parts of `scripts/check-superstructure` that do not concern proofs (specs, code paths, posts, priorities).

## 2. Rules

"The checker" is `scripts/check-lean-formal-proofs`. "The package manifest" is `lean-check.toml` in a package. "The component manifest" is `superstructure/<id>/component.toml`. A rule marked **convention** is not enforced by any tool.

### 2.1 What a package is

| # | Rule | Enforced |
| --- | --- | --- |
| R1 | **Layout.** A package is a directory `formal/lean/<name>/` that holds a `lakefile.toml`. Every `.lean` file and every lakefile under `formal/lean` must be inside such a package, or belong to the excluded root package (`lakefile.toml`, `PFSH02.lean`, `PFSH02/`). A lakefile nested inside a package is refused. A run that finds no package fails. | checker |
| R2 | **Contents.** A package holds: `lakefile.toml` (R3), `lean-toolchain` (R4), `lean-check.toml` with a non-empty `[theorems]` table (R9), and its Lean sources. `lean-check.toml` may hold only the keys `theorems`, `definitions`, `executables` and `allow`. | checker |
| R2a | **README.** A package has a `README.md` that names the source files and commit the model was written from, the assumptions built into the theorems, and the checks in the code that the model leaves out. All 17 checked packages have a README. | convention |
| R3 | **No dependencies and no build options.** `lakefile.lean` is refused, because it is executable code. `lakefile.toml` may use only the top-level keys `name`, `version`, `description`, `defaultTargets`, `lean_lib`, `lean_exe` and `leanOptions`. `[[require]]` is refused. A `[[lean_lib]]` may use only `name`, `roots`, `globs`. A `[[lean_exe]]` may use only `name`, `root`. A `leanOptions` entry must be one of `warningAsError`, `autoImplicit`, `relaxedAutoImplicit`, `maxHeartbeats`, `maxRecDepth`, `synthInstance.maxHeartbeats`, or any option whose name starts with `linter.`. If `lake-manifest.json` exists its `packages` list must be empty. | checker (option names only; see G5) |
| R4 | **Toolchain.** The version reported by `lean --version` must equal the version in the package's `lean-toolchain`. All 17 packages pin `leanprover/lean4:v4.20.0`. | checker; binding only where one fixed Lean is installed (Section 4.2) |

### 2.2 What "checked" means

A package is checked when all of R5 to R10 pass in one run.

| # | Rule | Enforced |
| --- | --- | --- |
| R5 | **Source scan.** Outside comments and string literals, no source file contains any of 16 tokens: `sorry`, `admit`, `axiom`, `native_decide`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`, a `debug.` option, `elab`, `macro`, `syntax`, `run_cmd` (also `run_elab`, `run_meta`, `run_tac`), `#eval`, `initialize`, `addDecl` (also `addAndCompile`). No file imports a module from outside the package except `Init`. So `import Lean` and `import Mathlib` are refused. One exception path exists: an `[[allow]]` entry in the package manifest with exactly the keys `file`, `token` and `reason` permits one token, or one `import:<Module>`, in one file. No package uses an `[[allow]]` entry today. | checker |
| R6 | **Build with warnings as errors.** `lake build --wfail` succeeds. Any module that the default targets did not build is then built by name, also with `--wfail`. A module that no other module imports is still built. | checker |
| R7 | **Axiom audit.** For every declaration in every module of the package, the checker asks Lean which axioms it depends on. A theorem, and any declaration that is not a compiler-generated artifact, may depend only on `propext`, `Classical.choice` and `Quot.sound`. So `sorryAx`, `Lean.ofReduceBool` (the axiom behind `native_decide`) and any user axiom are refused. The package may declare no axiom. A declaration with no source position must sit under a declaration that has one, or be a Lean internal name; anything else was added by metaprogramming and is refused. | checker |
| R8 | **Kernel replay.** `lean4checker` re-checks every declaration of every module of the package with the Lean kernel, from the compiled `.olean` files. The run must report each module by name. The binary is version `v4.20.0`, commit `aeaca0f19e8ff3ab8e0c98a52985cba7dcfb2234`. It is run without `--fresh`, so imported modules outside the package (`Init`) are trusted, not replayed. | checker |
| R9 | **Fingerprints.** `[theorems]` in the package manifest maps the name of every user-declared theorem to the SHA-256 of its statement. `[definitions]` maps every package-local declaration that those statements reference, directly or through other declarations, to the SHA-256 of its full content. The two tables must equal what the compiled package yields: no name missing, no name extra, no digest different. | checker |
| R10 | **Executables.** Every executable named in `executables` in the package manifest runs with `lake exe` and exits 0. The list may be empty. All 17 packages name one executable. | checker |
| R11 | **All or nothing.** A run checks every package it finds. One failed package fails the run with exit code 1 and the message `N of M package(s) failed`. The run prints a `NOT CHECKED:` line for each excluded package on every run. | checker |

### 2.3 Pins

| # | Rule | Enforced |
| --- | --- | --- |
| R12 | **Lean release.** CI installs Lean from the release tarball `lean-4.20.0-linux.tar.zst` and verifies it with `sha256sum -c formal/lean/lean-release.sha256` (digest `f3b05843…08d4f0`). | CI step only |
| R13 | **Kernel checker.** CI downloads the `lean4checker` source tarball for commit `aeaca0f1…2234`, verifies it against `formal/lean/lean4checker.sha256` (digest `68251b4d…216e1c`), and builds it. The checker refuses to run if that file exists and does not contain the commit that is written in the script. | CI step; checker for the commit string only |

### 2.4 Continuous integration

| # | Rule | Enforced |
| --- | --- | --- |
| R14 | **When the job runs.** The workflow `lean-models` runs on a pull request, and on a push to `main`, only when the change touches `formal/lean/**`, `scripts/check-lean-formal-proofs` or the workflow file. A change to Rust or Solidity does not start it. This is deliberate: the models are not linked to the code, so a code change cannot change the result. | workflow `on:` block |
| R15 | **What the job runs.** Four steps after checkout: install Lean (R12); build `lean4checker` (R13); run the checker on every package (R1 to R11); run `scripts/check-lean-formal-proofs --self-test`. The job has a 60-minute limit. | workflow |
| R16 | **Self-test.** The self-test copies a package to a temporary directory, injects one violation, and requires the checker to fail with a named message. It has 46 cases. 4 must pass and 42 must be rejected. Many cases switch off the earlier gates to show that a later gate also catches the same violation. | checker `self_test` |

### 2.5 Attaching a package to a component

| # | Rule | Enforced |
| --- | --- | --- |
| R17 | **Attachment.** A component attaches a package with a `[[proofs]]` entry in its component manifest: `package` is the package path and `covers` names the code the model was written from and what it leaves out. The path must exist. A component whose `core` is `true` must have either a `[[proofs]]` entry with non-empty `package` and `covers`, or a non-empty `proof_not_applicable` sentence. It may not have both. | `check-superstructure`: path and both-declared are errors; a missing declaration is a gap, which fails only with `--strict` |
| R18 | **Meaning in plain words.** A `[[proofs]]` entry states its meaning in three lists. `rules_out`: an outcome the proofs exclude. `found`: a fault the model found. `not_covered`: something the proofs do not show. Every entry needs a non-empty `says`. A `rules_out` or `found` entry must name at least one theorem, and every named theorem must be a key of `[theorems]` in that package's `lean-check.toml`. A `not_covered` entry must set `checked_by` to `tests` or `nobody`. | `check-superstructure` (errors) |
| R19 | **An unchecked package makes no positive claim.** A package without `lean-check.toml` has no pinned theorem, so any `rules_out` or `found` entry for it is an error. PFSH02 is attached to `pq-privacy` with four `not_covered` entries and nothing else. | follows from R18 |
| R20 | **Status is read, not typed.** A component manifest does not record whether its package passes. That is read from the checker. | convention (`superstructure/README.md`) |

### 2.6 Rule-to-evidence table

Function names are in `scripts/check-lean-formal-proofs` unless the cell names another file. The self-test column quotes case labels from `self_test`. "none" means no automated case exercises the rule.

| Rule | Enforced by | Message on failure | Self-test cases |
| --- | --- | --- | --- |
| R1 | `discover`, `check_layout`, `check_all` | `not inside a checked package`; `nested lakefile inside package`; `no Lean packages found` | `package nested one level deeper (axiom + sorry) -> layout`; `loose .lean file in a directory with no lakefile -> layout`; `nested lakefile inside a package -> layout`; `zero packages -> fail` |
| R2 | `load_manifest`, `_validate_fingerprint_table` | `missing manifest`; `` `[theorems]` is empty ``; `unknown manifest keys` | `missing manifest file -> manifest`. Empty table, unknown key, malformed digest: none |
| R2a | nothing | none | none |
| R3 | `check_lakefile` | `lakefile.toml policy:` then one line per problem | `local path dependency carrying an axiom -> lakefile policy`; `lakefile.lean present -> lakefile policy`; `leanOptions debug.skipKernelTC in lakefile.toml -> lakefile policy`; `moreLeanArgs in lakefile.toml -> lakefile policy`. Extra `lean_lib` or `lean_exe` key, non-empty `lake-manifest.json`: none |
| R4 | `check_toolchain` | `Lean X is installed but <pkg>/lean-toolchain pins Y` | `toolchain pin differs -> toolchain` |
| R5 | `check_sources`, `strip_comments_and_strings` | `forbidden tokens in package sources:` then `file:line: token` | One case each for `sorry`, `admit`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`, `axiom`, `macro`, `#eval`, `import Lean`; `allow-listed macro (reviewed entry) passes`; `path dependency, lakefile gate off -> import scan`. The tokens `native_decide`, `elab`, `syntax`, `run_cmd`, `initialize`, `addDecl` and a `debug.` option other than `skipKernelTC`: none on the scan itself |
| R6 | `check_build` | `` `lake build --wfail` failed `` with the build output | `sorry, scan off -> build --wfail`; `module not imported by the root, scan off -> build --wfail`; `false theorem -> build` |
| R7 | `audit_axioms` and the Lean program `AUDIT_TEMPLATE` | `kernel axiom audit failed:` then `theorem T depends on [...]`, `package declares axiom A`, or `has no source position and no declared parent` | `sorry, scan+wfail off -> axiom audit`; `custom axiom, scan off -> axiom audit`; `native_decide, scan off -> axiom audit`; `non-standard axiom in a def, scan off -> axiom audit`; `reviewer bypass, scan off -> audit (declaration without source position)`; `path dependency, lakefile+scan off -> axiom audit` |
| R8 | `kernel_replay`, `find_lean4checker` | `lean4checker kernel replay failed`; `lean4checker did not replay modules` | `reviewer bypass, scan+audit+manifest off -> lean4checker kernel replay` |
| R9 | `check_manifest`; digests computed in `AUDIT_TEMPLATE` (`canonThmType`, `canonDecl`) | `manifest differs from compiled package:` then `listed in manifest but not found`, `found in package but not in manifest`, or `fingerprint mismatch` | Seven fingerprint cases (Section 3.3); `valid but unlisted theorem -> manifest set`; `listed name missing from package -> manifest set`; `duplicated name in manifest -> manifest` |
| R10 | `run_executables` | `` `lake exe <name>` failed `` | `listed executable fails -> executables` |
| R11 | `check_all`, `main` | `N of M package(s) failed` | every rejected full-run case goes through `check_all` |
| R12 | workflow step `Install Lean from the pinned release tarball` | `sha256sum -c` fails the step | none |
| R13 | workflow step `Build lean4checker v4.20.0 from the pinned commit`; `find_lean4checker` | `sha256sum -c` fails the step; `does not pin lean4checker commit` | none |
| R14, R15 | `.github/workflows/lean-formal-verification.yml` | the job fails | none |
| R16 | `self_test` | `SELF-TEST FAILED: N of M case(s) did not behave as expected` | it is the self-test |
| R17, R18, R19 | `scripts/check-superstructure`, function `main`, run by `.github/workflows/superstructure.yml` | `ERROR` lines: `proofs.package does not exist`; `names a theorem that <pkg>/lean-check.toml does not pin`; `checked_by must be 'tests' or 'nobody'`; `cannot declare both [[proofs]] and proof_not_applicable` | none. `check-superstructure` has no test of its own (G8) |
| R20 | nothing | none | none |

## 3. How the gates work

### 3.1 The order of the gates

For one package the checker runs eight gates in this order: `lakefile`, `toolchain`, `source_scan`, `build`, `axioms`, `kernel_replay`, `manifest`, `executables`. The first failure stops that package. The gates overlap on purpose. The source scan is fast and gives a line number, but it reads text and text can be disguised. The axiom audit reads the compiled environment, which cannot be disguised by spelling, but the environment can hold a declaration the kernel never checked. The kernel replay closes that hole.

### 3.2 Worked example: one attack, three gates

The self-test module `SNEAKY_MODULE` is a deliberate attempt to get a proof of `False` past the checker. It defines a command with `elab` that builds the names `bad` and `debug.skipKernelTC` from split strings, switches kernel checking off, and adds a theorem `bad : False` whose proof term is `True.intro`. It then states `theorem everything_false : False := bad` and lists it in the manifest.

| Gates switched off | Gate that rejects it | Message |
| --- | --- | --- |
| none | source scan (R5) | `import Lean` |
| source scan | axiom audit (R7) | `has no source position` |
| source scan, axiom audit, manifest | kernel replay (R8) | `(kernel) declaration type mismatch` |

The third row is the reason R8 exists. With the scan and the audit both off, only the kernel replay stands between this module and a pass.

### 3.3 Fingerprints: what they are

The checker compiles a small Lean program (`AUDIT_TEMPLATE`) against the built package. For each theorem that a user wrote, it encodes the theorem's type, as the kernel holds it, into a canonical string and hashes that string with SHA-256.

- The encoding drops binder names, binder annotations and metadata, and numbers universe parameters by position. Renaming a bound variable changes nothing.
- The encoding covers the statement only. The proof is not hashed. A proof may be rewritten freely; the kernel checks it either way.
- Theorems that Lean generates (no source position) and structure projections are not in `[theorems]`.
- A theorem is keyed by the name a user sees. Two private theorems with the same visible name fail the run as a duplicate.

For definitions the checker starts from every constant named in a pinned statement and follows references through types, values, constructors and recursor rules, staying inside the package. Each declaration reached is hashed in full: its kind, its type, and for a `def` its body.

The fixture `FP_FIXTURE_MODULE` holds a structure, two functions `hop1` and `hop2`, and the theorem `model_safe (s : ModelState) (h : s.limit = 0) : hop1 s = 1`. The self-test makes these edits one at a time:

| Edit | Result |
| --- | --- |
| Replace the statement with `theorem model_safe : True := trivial` | rejected: `theorem fingerprint mismatch` |
| Add a hypothesis that can never hold: `(_h : False)` | rejected: `theorem fingerprint mismatch` |
| Change a statement after a `U+2028` line separator inside a string in the type | rejected: `theorem fingerprint mismatch` |
| Change `hop1` to `hop2 s.limit + 0` | rejected: `definition fingerprint mismatch` |
| Change the structure field `tag : Nat` to `tag : Bool` | rejected: `definition fingerprint mismatch` |
| Change `hop2`, which the theorem reaches only through `hop1`, to `1 + x` | rejected: `definition fingerprint mismatch` |
| Rename the binders and rewrite the proof | passes |

### 3.4 Fingerprints: what they protect against, and what they do not

They protect against one thing: **a statement or a model definition changing without the change appearing in `lean-check.toml`.** Without them, a theorem could be weakened to `True`, or a model function could be changed until the theorem became easy, and the build would stay green under the same theorem name. With them, the diff of `lean-check.toml` shows every such change, and `.github/CODEOWNERS` assigns that file, the checker script and both pin files to a named reviewer.

They do not protect against:

1. **A change made together with its manifest.** An author who edits a statement and its digest in one pull request passes the checker. The protection is the reviewer who sees the digest change. That review is not enforced today (G1).
2. **A statement that was weak when it was pinned.** A pinned theorem with a hypothesis that cannot be met stays pinned.
3. **A model that does not match the code.** The digest is of the model.
4. **Definitions no theorem refers to.** A function used only by an executable in `Main.lean` is not in `[definitions]`.
5. **The meaning of `Init`.** Core definitions such as `Nat` are fixed by the pinned Lean release, not by a digest.
6. **The plain-words sentence.** R18 checks that the theorem name is pinned. It does not check the sentence against the statement.

### 3.5 Worked example: attaching a package

The `dex` component attaches `formal/lean/dex-orderbook`, which pins 6 theorems and 30 definitions. Its `[[proofs]]` entry has 5 `rules_out` entries and 5 `not_covered` entries. One of each, with the `detail` lines left out:

```toml
[[proofs.rules_out]]
says = "An order never fills at a worse price than its limit."
theorems = ["DexOrderbook.fillOffer_preserves_wf_and_price"]

[[proofs.not_covered]]
says = "That the running Rust code matches the rules the proofs are about."
checked_by = "nobody"
```

`check-superstructure` opens `formal/lean/dex-orderbook/lean-check.toml` and requires `DexOrderbook.fillOffer_preserves_wf_and_price` to be a key of `[theorems]`. If the name is misspelt or the theorem is removed, the result is `ERROR … proofs.rules_out names a theorem that formal/lean/dex-orderbook/lean-check.toml does not pin`. Across all components there are 23 `[[proofs]]` entries with 111 `rules_out`, 17 `found` and 121 `not_covered` entries.

## 4. What a pass establishes

### 4.1 The claim

When the CI job is green at a commit, these hold for each of the 17 checked packages:

1. The package built with no warning, and every declaration in it was then re-checked by the Lean 4.20.0 kernel through `lean4checker`.
2. No theorem depends on any axiom except `propext`, `Classical.choice` and `Quot.sound`.
3. The set of theorem statements, and the model definitions they refer to, is exactly the set whose digests are in `lean-check.toml`.
4. The package has no dependency outside the Lean release.
5. The Lean binary and the `lean4checker` source matched their pinned SHA-256 digests.

Nothing else is established. In particular the claim is about the model. The trusted base is: the Lean 4.20.0 kernel and `Init` library, the `lean4checker` source at the pinned commit, the checker script, GitHub's runner, and the reader's own reading of the theorem statements.

### 4.2 Differences between a CI run and a local run

| Point | CI | Local run |
| --- | --- | --- |
| Lean binary | From the release tarball, digest checked (R12) | Whatever `lean` is on `PATH`, or `~/.elan/bin`. No digest check |
| Toolchain gate (R4) | Binding. One Lean, 4.20.0, is installed, so a package that pins another version fails | Under `elan`, `lean` is a proxy that reads the package's own `lean-toolchain`. The gate then compares the pin with itself. The self-test sets `ELAN_TOOLCHAIN` to make its mismatch case bite |
| `lean4checker` binary | Built from the tarball, digest checked (R13) | Whatever `LEAN4CHECKER` or `PATH` points at. The script checks that the pin file names the commit. It does not check the binary |
| Missing `lean4checker.sha256` | The CI step fails | The script skips the commit check (`if pin.exists()`) |

A local pass is therefore weaker evidence than a CI pass (G6).

### 4.3 The model and the code

Each of the 17 package READMEs names the files and the commit its model was written from: `cade001b` in 4 packages and `bf29d01d7` in 13. For example `formal/lean/bridge-finality/README.md` names commit `cade001b` and lists, check by check, what the Solidity and Rust do that the model leaves out. That list is the only record of the gap between model and code. Three things follow:

- A model can go stale. No tool compares the named commit with the current code.
- Numbers in a model are unbounded naturals unless the model says otherwise. Overflow behaviour in Rust or Solidity is outside the theorems.
- The executables (R10) run the model against fixed inputs written in Lean. They do not call the Rust or the Solidity.

The `not_covered` entries of R18 carry this to the component page. Each of the 23 `[[proofs]]` entries has at least one `not_covered` entry with `checked_by = "nobody"`. In 21 of them the first such entry is the match between the running code and the model.

## 5. The packages

Generated from the files at `ad33891d7`. "Lean files" counts `.lean` files in the package, including `Main.lean`. "Theorems" and "Definitions" are the sizes of `[theorems]` and `[definitions]` in `lean-check.toml`; the run of 2026-12-02 confirmed each equals the compiled package. "Attached to" gives each component and, in brackets, its counts of `rules_out` / `found` / `not_covered` entries.

| Package | Lean files | Theorems | Definitions | Executable | Attached to | Checked |
| --- | --- | --- | --- | --- | --- | --- |
| `bridge-finality` | 5 | 59 | 377 | `bridge_finality_check` | `bridge-core` (6/1/8), `execution-and-state` (5/0/6), `solana-bridge` (4/0/7) | yes |
| `consensus-v2` | 11 | 136 | 229 | `consensus_v2_check` | `consensus` (5/2/5), `mempool-and-ordering` (6/2/4) | yes |
| `crypto-provider` | 4 | 21 | 49 | `crypto_provider_check` | `signatures` (5/0/5) | yes |
| `debug-shielded-pool` | 3 | 13 | 40 | `debug_shielded_pool_check` | `orchard` (5/0/5) | yes |
| `dex-orderbook` | 3 | 6 | 30 | `dex_orderbook_check` | `dex` (5/0/5) | yes |
| `execution-ledger` | 5 | 28 | 54 | `execution_ledger_check` | `execution-and-state` (6/0/6) | yes |
| `fastpay-v3` | 12 | 95 | 359 | `fastpay_v3_check` | `execution-and-state` (4/3/4), `fastpay` (5/3/7) | yes |
| `fastswap-model` | 3 | 24 | 80 | `fastswap_model_check` | `fastswap` (5/0/5) | yes |
| `identity-flags` | 3 | 10 | 33 | `identity_flags_check` | `identity` (5/0/4) | yes |
| `message-protocol` | 4 | 14 | 57 | `message_protocol_check` | `message-protocol` (5/0/5) | yes |
| `navcoin-vault` | 7 | 87 | 149 | `navcoin_vault_check` | `execution-and-state` (4/3/3), `navcoin` (5/3/5) | yes |
| `network-framing` | 5 | 34 | 66 | `network_framing_check` | `networking` (5/0/5) | yes |
| `pft-lock` | 3 | 7 | 31 | `pft_lock_check` | `pft-token-bridge` (5/0/5) | yes |
| `pfusdc-vault` | 3 | 13 | 26 | `pfusdc_vault_check` | `pfusdc-bridge` (5/0/5) | yes |
| `validator-signer-guard` | 3 | 23 | 65 | `validator_signer_guard_check` | `validator-service` (5/0/6) | yes |
| `wallet-proxy-safety` | 4 | 33 | 67 | `wallet_proxy_safety_check` | `wallet-proxy` (6/0/6) | yes |
| `weth-vault` | 3 | 12 | 26 | `weth_vault_check` | `shielded-funding` (5/0/6) | yes |
| **Total checked: 17** | 81 | **615** | **1,738** | 17 | 22 attachments | |
| PFSH02 (root package: `formal/lean/lakefile.toml`, `PFSH02.lean`, `PFSH02/`) | 10 | not pinned | not pinned | none | `pq-privacy` (0/0/4) | **no** |

Every checked package is attached to at least one component. Four of the 17 (`bridge-finality`, `consensus-v2`, `fastpay-v3`, `navcoin-vault`) are on `main` at `5b7640b34`. The other 13 were added on 2026-12-02 on branches that are not yet merged to `main`.

### 5.1 Why PFSH02 is skipped

- **How.** The script's `EXCLUDED` table has one entry, `"."`, the `formal/lean` root. `EXCLUDED_OWNS` lists the three paths that belong to it. `discover` looks for packages only in subdirectories, and the `PFSH02/` subdirectory has no lakefile, so it is never a candidate. `check_layout` lets the three paths through. Every run prints `NOT CHECKED: formal/lean -- PFSH02 Mathlib package at the formal/lean root: needs a Mathlib download and build, so it is not built in CI.`
- **Why.** Its `lakefile.toml` has a `[[require]]` on Mathlib `v4.20.0`. That breaks R3 (no dependency) and R5 (no outside import), and a Mathlib build does not fit the job.
- **What it lacks.** It has no `lean-check.toml`, so no statement is pinned. `formal/lean/PFSH02/` holds 9 modules and no `lean-toolchain` or manifest of its own; the toolchain file and `lake-manifest.json` sit at the root.
- **What is known.** A text count finds 112 `theorem` or `lemma` declarations in the 9 modules. A text search finds none of `sorry`, `admit`, `native_decide` or `axiom` outside one comment. That is a text search. It is not a build, an axiom audit or a kernel replay. This spec's author did not build PFSH02.

## 6. Open items

| # | Item | Severity |
| --- | --- | --- |
| G1 | **Nothing requires the checks before a merge.** `GET /repos/postfiatorg/postfiatl1v2/branches/main/protection` answers `404 Branch not protected` and the repository has no rulesets (read 2026-12-02). The `lean-models` job is not a required status check. CODEOWNERS names a reviewer for `lean-check.toml`, the checker and the pin files, but a code-owner review is not required. Limit 1 of Section 3.4 rests on that review. | high |
| G2 | **PFSH02 has no automated check.** `formal/lean/README.md` states that every theorem compiles with no `sorry` and no custom axiom. No job builds it, audits its axioms or pins its statements. It is attached to `pq-privacy`, a core component. | high |
| G3 | **No link between a model and the code it models.** No extraction, no differential test, and no tool that flags a model whose source files changed after the commit its README names (Section 4.3). The CI job does not run on code changes (R14). | high |
| G4 | **The plain-words sentences are not checked against the theorems.** R18 checks names. Whether "an order never fills at a worse price than its limit" is what the named theorem says is decided by a reader. | medium |
| G5 | **The lakefile gate checks option names, not values, and accepts every `linter.*` option.** `check_lakefile` (lines 337 to 339) accepts `autoImplicit = true`, `warningAsError = false` and `linter.unusedVariables = false`. The comment above `LEAN_OPTIONS_ALLOWED` says the options "may only make the build stricter or tune limits". The script's docstring (line 10) says `leanOptions` is not allowed at all; the code allows it. None of these can make a false theorem pass R7 to R9. They can hide warnings that R6 would otherwise turn into failures. Measured on a copy of `dex-orderbook` on 2026-12-02: with a new `def` that has an unused argument, the run fails at R6 with `unused variable`; after adding `linter.unusedVariables = false` under `[leanOptions]`, the same copy passes every gate. Two packages set `leanOptions`, both to `warningAsError = true`. | low |
| G6 | **A local run does not verify its tools.** See Section 4.2: no digest check of `lean` or of the `lean4checker` binary, a toolchain gate that compares the pin with itself under `elan`, and a silent skip when `lean4checker.sha256` is missing (`find_lean4checker`, line 776). | low |
| G7 | **The manifest workflow does not watch the package manifests.** `.github/workflows/superstructure.yml` runs on changes to `superstructure/**`, `docs/specs/**`, `crates/**/Cargo.toml` and its own two files. A pull request that renames a theorem under `formal/lean/**` updates `lean-check.toml`, passes `lean-models`, and does not start the manifest check. A component manifest that still names the old theorem is caught only on a later run. The workflow also runs without `--strict`, and it is not on `main` yet. | medium |
| G8 | **Gaps in the self-test.** No case for: the source scan on `native_decide`, `elab`, `syntax`, `run_cmd`, `initialize`, `addDecl`; an extra key in `[[lean_lib]]` or `[[lean_exe]]`; a non-empty `lake-manifest.json`; an empty `[theorems]`, an unknown manifest key or a malformed digest; the pin-file commit check. `scripts/check-superstructure` has no test at all. | low |
| G9 | **Two package rules are convention.** No tool requires a package README (R2a) or checks its content. No tool requires a checked package to be attached to a component. | low |
| G10 | **`formal/lean/README.md` describes PFSH02 only.** It is the directory's top-level README and does not mention the 17 checked packages. Its title was also this component's summary until this spec. | low |
| G12 | **`[[allow]]` has no written criteria.** R5 lets a package manifest permit a forbidden token or an outside import with a `reason`. The checker requires the reason to be non-empty and nothing more. No document says what reason is acceptable. The only control is the CODEOWNERS review of `lean-check.toml`, which G1 says is not required. No package uses the exception today. | low |
| G11 | **`Init` is not replayed.** `lean4checker` runs without `--fresh` (R8). The Lean release digest (R12) is the only check on the core library. | low |

## 7. How to check this spec

```bash
# Tools. The checker needs Lean 4.20.0 and a lean4checker binary built from the pinned commit.
export PATH=$HOME/.elan/bin:$PATH
export LEAN4CHECKER=/path/to/lean4checker/.lake/build/bin/lean4checker
cat formal/lean/lean-release.sha256 formal/lean/lean4checker.sha256

# R1 to R11: every package. Ends with "PASS: 17 Lean model package(s) ... 615 theorems and 1738 definitions"
scripts/check-lean-formal-proofs

# R16: 46 cases. Ends with "SELF-TEST PASSED: 46 cases; every injected violation was rejected"
scripts/check-lean-formal-proofs --self-test

# R9: print the tables a package should pin
scripts/check-lean-formal-proofs --print-theorems formal/lean/dex-orderbook

# R17 to R19: component manifests
scripts/check-superstructure --strict

# Section 5: table sizes
python3 -c "import tomllib,glob;[print(p.split('/')[2],len(m['theorems']),len(m['definitions'])) for p in sorted(glob.glob('formal/lean/*/lean-check.toml')) for m in [tomllib.load(open(p,'rb'))]]"

# G1: branch protection
gh api repos/postfiatorg/postfiatl1v2/branches/main/protection
```

## 8. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-11-26 | The PFSH02 Mathlib package and its README are added at the root of `formal/lean`. | PR #280, `b121df606` |
| 2026-11-30 | The checker, the `lean-models` workflow, both pin files and the first package (`bridge-finality`) are added. Gates: layout, lakefile, toolchain, source scan, build, axiom audit, kernel replay, manifest, executables. | PR #369, `816b6fa34` |
| 2026-12-01 | Theorem statements and referenced definitions are pinned by SHA-256 fingerprint. CODEOWNERS gains the fingerprint files, the checker and the pin files. | PR #426, `b1f5eb74d` |
| 2026-12-01 | Component manifests are added. A component attaches a package with `[[proofs]]`. | `c198bb6ab` |
| 2026-12-02 | 13 more packages are added. Every `[[proofs]]` entry states in plain words what it rules out, what it found and what it does not cover; `check-superstructure` validates the theorem names. | `ad33891d7` |
| 2026-12-02 | This spec is written. It replaces `formal/lean/README.md` as the spec of the `formal-proofs` component. That README stays as a supporting document for PFSH02. | this document, v1 |
