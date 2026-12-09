# Formal Proofs Specification v2 (Lean 4)

**Component:** `formal-proofs` (`superstructure/formal-proofs/component.toml`)  
**Status:** Normative v2 Target Architecture (Part I) paired with Verified As-Built Repository Baseline & Package Audit (Part II).  
**Codebase Anchors:** `public/main` at `42cdd44e0` (2026-12-09; 5 checked packages including PFSH02 after PRs #620 and #624–#627) and `public/superstructure/manifests` at `09894edd2` (2026-12-09; 18 checked standalone packages and 27 component manifests, pending merge of PR #429 and synchronization with PRs #620 and #624–#627).

---

## Executive Summary

Post Fiat's `formal-proofs` component governs the Lean 4 formal verification stack, its automated verification gates, its mechanical link to production Rust and Solidity implementations, and the assurance claims attached to protocol components.

A machine-checked theorem about a hand-written model is necessary for mathematical rigor, yet insufficient for production L1 security when running code diverges from the model. Earlier baseline audits documented four structural risks: hand-written models had no CI-enforced link to Rust or Solidity code (allowing 9 of 18 packages' modeled sources to drift on `main` while CI passed green), distributed-system models omitted crash-reboot persistence and cross-module composition, a known consensus view-stall fault (Fault 2) remained unbounded while seven other fixes lacked a genesis activation commitment, and neither branch protection nor PFSH02 CI verification was enforced across branches.

This specification commits decisively to one normative architecture (Part I) and separates it cleanly from the current repository baseline (Part II):

1. **Mandatory CI Differential Refinement Oracles:** Compile Lean 4 models to native executables (`lake exe`) and execute deterministic state-transition traces plus randomized property fuzzing (minimum 10,000 transition steps per core package per CI run) directly against Rust (`consensus-v2`, `fastpay-v3`, `navcoin-vault`, `execution-ledger`) and Foundry (`bridge-finality`). Any behavioral divergence fails CI. Upgrade modeled-source drift checking (`--strict-sources`) from warn-only to a merge blocker.
2. **Shared Crash-Reboot & Network-Fault Semantics + Compositional Contracts:** Standardize a shared zero-dependency Lean operational library (`formal/lean/pf-network-semantics/`) modeling asynchronous packet reordering, duplication, drops, timeouts, and node crash-reboot persistence (`CRASH`, `REBOOT`, durable hook `H_rbt`). Compose safety invariants across the three highest-risk boundaries: NAVCoin reserve–route–mint enforcement, Consensus–SignerGuard–Execution non-equivocation, and Bridge Finality–Vault cross-chain supply conservation.
3. **Block-One Genesis Activation & Bounded Partial-Synchrony Liveness:** Activate all audited safety fixes (Faults 1 and 4–9) at block one (`height = 1`) from genesis, including the code change enabling genesis activation for NAVCoin vault safety without a post-genesis governance amendment. Eliminate Fault 2 (prohibiting same-view precommit after timeout) and prove explicit partial-synchrony liveness and progress bounds under Global Stabilization Time (`GST`) and weak fairness for `consensus-v2`, `fastpay-v3`, and `fastswap-model`.
4. **Pinned-Mathlib CI for PFSH02, Tightened Kernel Replay, & Enforced Branch Protection:** Decouple dependency policy from kernel soundness by verifying `PFSH02` in a dedicated required CI job against a commit-pinned `Mathlib` revision (`lake-manifest.json`), while keeping the 18 standalone protocol packages zero-dependency. Extend SHA-256 fingerprinting to executable-reachable definitions, disallow `linter.* = false`, run `lean4checker --fresh`, add a release-gate independent export checker, and enforce GitHub branch protection with required `CODEOWNERS` sign-off and a written four-point review checklist on both `main` and `superstructure/manifests`.

---

# Part I — Normative Verification Architecture (v2)

## 1. Scope, Terminology, and Core Architectural Commitments

### 1.1 Scope and Boundaries

This specification owns:

- The structural, lexical, build, axiom, kernel-replay, fingerprinting, differential-oracle, and drift-gating rules every Lean 4 package must satisfy (Gates G1–G14).
- The shared operational network, crash-reboot, trace-refinement, ghost-erasure, and cross-module composition standards for protocol models.
- The CI workflows, branch protection rules, Trusted Computing Base (TCB) boundaries, and plain-language claim rules in `superstructure/*/component.toml`.

Out of scope (owned by their respective component specifications):

- Domain rules of individual consensus, execution, bridge, or privacy components.
- The mathematical proof content of PFSH02/PFSH03 (`docs/security/peel-binius-shielded-pq-payments.md`).
- Halo2/Orchard circuit soundness, SP1 zkVM guest soundness, and standalone Rust/Solidity unit-test suites unrelated to Lean differential refinement.

### 1.2 Fixed Terminology

- **Model:** A set of Lean 4 definitions and theorems specifying a protocol state machine, arithmetic kernel, or cryptographic security game.
- **Theorem:** A proposition checked by the Lean 4 kernel under stated hypotheses and restricted to the three standard axioms (`propext`, `Classical.choice`, `Quot.sound`).
- **Checked Package:** A directory `formal/lean/<name>/` (or `formal/lean/PFSH02/` under Gate G11) containing a valid `lakefile.toml`, `lean-toolchain`, `lean-check.toml`, and Lean sources that pass all applicable gates in one run.
- **Differential Refinement Oracle:** A CI test harness that executes a compiled Lean 4 reference state machine (`lake exe`) alongside the production Rust or Solidity implementation over identical deterministic and randomized inputs and enforces observational refinement at every step.
- **Assurance Status (`assured`):** A component in `superstructure/` is `assured` only when it declares at least one required assurance method, every required method passes freshness and review checks at `HEAD`, and no open non-required review holds a blocking finding.

### 1.3 Committed Design Decisions and Rejected Alternatives

Every architectural boundary below is normative. No option remains open for deferred ruling.

| Domain | Normative v2 Commitment | Concrete Failure Modes Prevented | Rejected Alternative & Why Rejected |
| --- | --- | --- | --- |
| **Model-to-Code Link** | Mandatory CI Differential Refinement Oracles (`lake exe` vs. Rust/Foundry, deterministic corpus + >= 10,000 randomized steps/package) plus blocking `--strict-sources` drift gating (G10, G12). | Silent code-to-model rot (9 of 18 packages drifted on `main` across PRs #530, #547, #554 while CI stayed green); serialization/overflow mismatches between Rust/Solidity and Lean; false public assurance claims. | *Full Lean-to-C/OCaml code extraction replacing Rust/Solidity (pure Verdi/IronFleet runtime)* — rejected because institutional L1 deployment requires EVM Solidity contracts, production Rust PQ crypto (`ML-DSA-87`, `SLH-DSA-SHA2-256s`), and SP1/Halo2 provers. *Manual periodic review only* — rejected because it already failed silently on 9 packages. |
| **Crash-Reboot & Network Faults** | Shared zero-dependency Lean semantics library (`pf-network-semantics`) with explicit `DELIVER`, `DUPLICATE`, `DROP`, `TIMEOUT`, `CRASH`, `REBOOT`, and durable-state hook `H_rbt` (Section 4.1). | Honest-validator double-signing after crash-restart when consensus locks or `validator-signer-guard` high-water marks are lost across volatile/non-volatile storage boundaries; wire duplication or reordering breaking recovery. | *Idealized single-step / crash-free models* — rejected because Raft and BFT production failures routinely occur at crash-reboot persistence boundaries (Verdi Section 8.2). |
| **Module Composition** | Formal compositional transfer/refinement lemmas across NAVCoin reserve–route–mint, Consensus–SignerGuard–Execution, and Bridge Finality–Vault boundaries (Section 4.2). | Boundary exploits where a mint handler never enforces a separately proved capacity bound (`navcoin-vault`), or a bridge vault releases assets without binding committee checkpoint heights. | *Siloed micro-models with prose boundary assumptions* — rejected because isolated proofs multiply audit cost without proving end-to-end solvency, non-equivocation, or supply conservation. |
| **Activation & Liveness** | Block-one genesis activation (`height = 1`) for Faults 1 and 4–9 (including Rust genesis-config support for NAVCoin vault safety); fix Fault 2 (no post-timeout same-view precommit) and prove partial-synchrony liveness bounds under `GST` (Section 4.3). | Chain halt under Fault 1 on a network unable to ratify its own on-chain fix; adversarial view-stall griefing under unbounded Fault 2; split-redemption rounding extraction and rival-lock payment cancellation post-genesis. | *Post-genesis governance amendment activation* — rejected because a halted chain cannot ratify an amendment and pre-activation windows expose live capital. *Keeping Fault 2 unbounded* — rejected because institutional settlement L1s require bounded view-change latency. |
| **PFSH02 & Mathlib** | Dedicated required CI job (`lean-pfsh02-mathlib`, G11) building `PFSH02` against a commit-pinned `lake-manifest.json` Mathlib revision, enforcing `--wfail`, three-axiom audit, `lean4checker --fresh`, and pinned fingerprints; 18 standalone packages remain zero-dependency. | Silent `sorry`, custom axiom injection, or build breakage inside the core PQ shielded payment proofs (`pq-privacy`) caused by hardcoded CI exclusion. | *Banning Mathlib globally and excluding PFSH02 from CI* — rejected because it conflates dependency minimization with kernel soundness (Lean 4's small trusted kernel verifies Mathlib-backed proofs identically). *Allowing Mathlib in all 18 standalone packages* — rejected because it bloats CI runtime and human audit surface unnecessarily. |
| **Merge Governance** | Branch protection on `main` and `superstructure/manifests` requiring Lean, PFSH02, differential-oracle, strict-drift, and manifest jobs (with path-filter fallback aggregator), PR-only merges, `allow = []` default lock, and `CODEOWNERS` approval with written 4-point checklist (G13). | Single-PR silent weakening of a theorem statement alongside its digest; direct pushes bypassing CI (as happened in commit `3f241f392`); unreviewed `[[allow]]` tokens or disabled linters (`linter.* = false`). | *Advisory CI without branch protection* — rejected because optional checks and unreviewed digest refreshes invalidate the verification TCB for institutional custodians. |

---

## 2. Normative Verification Gates (G1–G14)

Every pull request and push targeting `main` or `superstructure/manifests` must satisfy Gates G1–G14. Gates G1–G12 are executed by `scripts/check-lean-formal-proofs` and CI workflows; Gate G13 is enforced by GitHub repository rulesets and `CODEOWNERS`; Gate G14 is enforced by `scripts/check-superstructure`.

For each standalone package, the checker executes G1 once globally, loads `lean-check.toml` (G2), and runs G3–G10 and G12 in order; the first failure stops that package while remaining packages still execute, and any single package failure exits non-zero (all-or-nothing).

| Gate | Requirement | Normative Specification & Failure Condition | Automated Enforcement |
| --- | --- | --- | --- |
| **G1** | **Package Layout** | Every `.lean` file and lakefile under `formal/lean/` must reside inside a top-level package `formal/lean/<name>/` holding `lakefile.toml` (no nested lakefiles, no loose `.lean` files), or belong to the dedicated Mathlib root package (`formal/lean/lakefile.toml`, `PFSH02.lean`, `PFSH02/`) verified under G11, or belong to the shared operational library `formal/lean/pf-network-semantics/`. Zero discovered packages fails. | `check_layout`, `discover`, `check_all` |
| **G2** | **Manifest & README Schema** | Every checked package must contain `lakefile.toml`, `lean-toolchain`, `lean-check.toml`, and `README.md`. `lean-check.toml` must contain a non-empty `[theorems]` table, `[definitions]`, `[executable_definitions]` (required whenever `executables` is non-empty), `[sources]` (SHA-256 of every modeled implementation/spec file), `executables`, and `allow`. Unknown keys or malformed 64-hex SHA-256 digests fail. `README.md` must record modeled paths, base commit, assumptions, and explicit omissions. | `load_manifest`, `_validate_fingerprint_table`, `check_readme_metadata` |
| **G3** | **Lakefile & Linter Enforcement** | `lakefile.lean` is forbidden (executable build script). For standalone packages, `[[require]]` is forbidden except an audited path dependency on the zero-dependency shared library `../pf-network-semantics` (whose own files pass G3–G8), and `lake-manifest.json` must list no external packages. Permitted `lakefile.toml` top-level keys are strictly `name`, `version`, `description`, `defaultTargets`, `lean_lib`, `lean_exe`, and `leanOptions`. Under `leanOptions`, only `warningAsError`, `autoImplicit`, `relaxedAutoImplicit`, `maxHeartbeats`, `maxRecDepth`, `synthInstance.maxHeartbeats`, and `linter.*` keys are permitted, and **every `linter.*` option value must be `true`** (`linter.* = false` is rejected; suppressing any linter warning requires an audited waiver in `lean-check.toml`). The checker docstring and enforcement code must remain identical. | `check_lakefile` |
| **G4** | **Pinned Toolchain & Tool Integrity** | `lean --version` must match `lean-toolchain` (`leanprover/lean4:v4.20.0`). In CI, Lean is installed from `lean-4.20.0-linux.tar.zst` verified by `sha256sum -c formal/lean/lean-release.sha256`, and `lean4checker` is built from the commit-pinned tarball verified by `sha256sum -c formal/lean/lean4checker.sha256`. Local runs verify tool SHA-256 digests by default and must fail if `lean4checker.sha256` is missing unless the caller explicitly passes `--unsafe-local-tools` (never allowed in CI). | `check_toolchain`, `verify_tool_digests`, workflow install steps |
| **G5** | **Source Scan & Zero-Allowlist Lock** | Outside comments and string literals, no `.lean` file may contain any of the 16 forbidden tokens: `sorry`, `admit`, `axiom`, `native_decide`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`, `debug.*`, `elab`, `macro`, `syntax`, `run_cmd` (including `run_elab`, `run_meta`, `run_tac`), `#eval`, `initialize`, `addDecl` (including `addAndCompile`). Standalone packages may import only `Init.*`, `PfNetworkSemantics.*`, and package-local modules. `allow = []` is locked by default (Gate 10). TCB-critical tokens (`sorry`, `admit`, `axiom`, `native_decide`, `unsafe`, `extern`, `implemented_by`, `skipKernelTC`, `addDecl`, `elab`) can never be allowlisted under any flag. Every one of the 16 tokens must have a dedicated negative self-test case in `--self-test`. | `check_sources`, `FORBIDDEN`, `TCB_NEVER_ALLOW`, `self_test` |
| **G6** | **Warning-Free Build** | `lake build --wfail` must exit 0 for default targets and for every unimported package module built explicitly by name. | `check_build` |
| **G7** | **Strict Three-Axiom Audit** | For every declaration in every module, Lean's compiled environment is audited via `AUDIT_TEMPLATE`. Every theorem and user-defined declaration may depend solely on `{propext, Classical.choice, Quot.sound}`. `sorryAx`, `Lean.ofReduceBool`, and user-declared axioms fail. Compiler-generated auxiliary declarations (`COMPILER_AUX`, no source position) may use internal LCNF axioms (`lcProof`, `lcUnreachable`, `lcErased`) only if no theorem or user definition depends on them and they trace to a source-positioned package ancestor or Lean-internal/macro-scoped name. | `audit_axioms`, `AUDIT_TEMPLATE` |
| **G8** | **Fresh Kernel Replay & Release Export Verifier** | CI runs `lean4checker --fresh` on every module of every checked package, replaying both package declarations and `Init` declarations from compiled `.olean` files through the Lean kernel and verifying constructors and recursors match kernel-generated definitions. In addition, every testnet/mainnet release tag must pass an independent Lean 4 export-format reference checker (`lean4export` piped to a clean-room external typechecker such as `nanoda_lib`) so kernel trust does not rest on a single C++ implementation. | `kernel_replay` (`--fresh`), release-gate export workflow |
| **G9** | **Theorem, Definition, & Executable Fingerprinting** | `[theorems]` pins the canonical SHA-256 of every user-written source-positioned non-projection theorem statement (alpha-invariant, universe-indexed, proof-body independent). `[definitions]` pins the canonical SHA-256 of every package-local declaration transitively referenced by those statements. `[executable_definitions]` pins the canonical SHA-256 of `main` and every package-local declaration transitively reachable from every binary in `executables`, preventing silent modification of differential oracle wrappers or harnesses. Exact set and digest equality is required. | `check_manifest`, `canonThmType`, `canonDecl` |
| **G10** | **Mandatory CI Differential Refinement Oracles** | Every executable listed in `executables` runs via `lake exe` and must exit 0. For all five core packages (`consensus-v2`, `fastpay-v3`, `navcoin-vault`, `execution-ledger`, `bridge-finality`), CI must run the paired Rust or Foundry differential refinement oracle harness against the compiled Lean executable (Section 3), executing both the canonical fault-witness trace suite and >= 10,000 randomized property-fuzzing transition steps with zero unmapped divergences. | `run_executables`, `lean-differential-oracles` CI job |
| **G11** | **Pinned-Mathlib PFSH02 CI Verification** | `formal/lean/PFSH02/` is verified in a dedicated required CI job (`lean-pfsh02-mathlib`, running `scripts/check-lean-formal-proofs --pfsh02`). Its `lakefile.toml` may require `mathlib` only when `formal/lean/lake-manifest.json` pins the exact git commit revision (`c211948581bde9846a99e32d97a03f0d5307c31e` for `v4.20.0`) and `lake-manifest.json` SHA-256 matches the committed pin. CI restores `.lake` via `actions/cache` and `lake exe cache get`, then enforces G4, G5 (permitting `import Mathlib.*` while keeping all 16 forbidden tokens banned and `allow = []`), G6 (`--wfail`), G7 (three-axiom audit), G8 (`lean4checker --fresh`), G9 (`formal/lean/PFSH02/lean-check.toml`), and G12 (`[sources]`). | `check_pfsh02`, `lean-pfsh02-mathlib` CI job |
| **G12** | **Strict Modeled-Source Drift Gating** | Every checked package pins `[sources]` mapping each modeled Rust, Solidity, JavaScript, and specification file path to its SHA-256 hash at the verified revision. CI runs `scripts/check-lean-formal-proofs --strict-sources` on every PR and push. Any change to a modeled file fails CI until the author either (a) updates the Lean model, differential oracle, fingerprints, and `[sources]` hash together, or (b) records a `CODEOWNERS`-approved `model-proof` review verifying that the change does not alter modeled behavior and refreshes `[sources]`. | `check_sources_drift --strict-sources`, `lean-source-drift` CI job |
| **G13** | **Branch Protection & Written PR Review Protocol** | GitHub rulesets on both `main` and `superstructure/manifests` require pull-request-only merges (zero direct pushes), required status checks (`Lean verification gate` aggregator covering `lean-models`, `lean-pfsh02-mathlib`, `lean-differential-oracles`, `lean-source-drift`, and `Component manifests are well formed`), and mandatory `CODEOWNERS` approval on `formal/lean/**`, `scripts/check-lean-formal-proofs`, `.github/workflows/lean-formal-verification.yml`, and any `lean-check.toml` edit. Every PR touching a theorem digest or `[sources]` must complete the four-point review checklist (Section 6.2). | GitHub branch rulesets, `.github/CODEOWNERS`, path-filter fallback aggregator job |
| **G14** | **Superstructure Manifest & Assurance Integrity** | `scripts/check-superstructure` verifies every `[[proofs]]` attachment in `superstructure/*/component.toml`: package path exists, `proof_not_applicable` is mutually exclusive with `[[proofs]]`, every `rules_out` and `found` entry names at least one pinned theorem in that package's `lean-check.toml` (blocking positive claims on unchecked packages), and `not_covered` declares `checked_by` in `{tests, nobody}`. `scripts/test-check-superstructure.py` must include dedicated negative tests for R17/R18 attachment and claim errors. Core components require a passed, non-stale `model-proof` review record before claiming `assured`. | `scripts/check-superstructure`, `scripts/test-check-superstructure.py` |

### 2.1 Path-Filter Fallback Aggregator (Closing L2)

GitHub skips path-filtered workflow jobs on PRs that do not touch listed paths, which would otherwise block required status checks or allow unverified merges across > 3,000-file diffs. Under G13, `.github/workflows/lean-formal-verification.yml` must use a single required aggregator job (`Lean verification gate`) that always runs:

- If any file under `formal/lean/**`, `scripts/check-lean-formal-proofs`, the workflow, or any path listed in any package's `[sources]` table changed, the aggregator requires `lean-models`, `lean-pfsh02-mathlib`, `lean-differential-oracles`, and `lean-source-drift` to run and pass.
- If a PR touches zero proof files and zero modeled `[sources]` files (verified deterministically by `git diff` against the merged `[sources]` index, without relying solely on GitHub's 3,000-file path filter), the aggregator runs `--strict-sources` as a fast sanity check (< 5 seconds) and passes.

---

## 3. Closing the Formality Gap: Differential Refinement Oracles

Verdi (PLDI '15) and IronFleet (SOSP '15) establish that verifying a disconnected abstract model fails to prevent production regressions whenever implementation code diverges from the model. Because Post Fiat executes its L1 node in Rust and its Ethereum bridge contracts in Solidity rather than extracting an OCaml or Lean runtime, mechanical behavioral lockstep is enforced through **CI Differential Refinement Oracles** leveraging Lean 4's native C code generator (`lake exe`, Lean 4 Section 3).

### 3.1 Observational Refinement Contract

For each of the five core packages, the differential oracle defines:

1. **Concrete-to-Abstract Projection (`α`):** A deterministic serializer translating concrete Rust or Solidity state `σ` and input command `cmd` into the canonical Lean model state `α(σ)` and command `β(cmd)` sent over newline-delimited JSON or structured stdin to `lake exe <pkg>_check --oracle`.
2. **Step-Lockstep Assertion:** For every command `cmd` in a trace starting from an agreed initial state `σ₀`:
   - Execute `res_impl = step_impl(σ, cmd)` in Rust (`cargo test`) or Solidity (`forge test` with FFI).
   - Execute `res_model = step_model(α(σ), β(cmd))` in the compiled Lean 4 executable.
   - Assert exact equivalence of:
     - **Accept/Reject Outcome and Error Class:** Every rejected input must map to the identical semantic error variant (for example, `.versionFenced`, `.insufficientQuorum`, `.routePaused`, `.replayDetected`).
     - **Post-State Projection:** On accepted steps, `α(σ') = s'` for all modeled state fields (balances, locks, fences, checkpoints, nullifiers, tip heights, quorum views, and reserve principals).
     - **Externally Visible Outputs:** Emitted certificates, settlement payouts, floor/capacity values, and receipt acceptance booleans must match bit-for-bit.
3. **Explicit Arithmetic Width Mapping:** Where Lean models use unbounded `Nat` and Rust/Solidity use fixed-width `u64`/`u128`/`uint256`, the oracle enforces a three-class partition (generalizing the existing NAVCoin arithmetic harness):
   - *In-range exact match:* Both succeed with identical numeric result.
   - *Intermediate overflow:* Implementation returns checked-overflow error and Lean's arbitrary-precision intermediate exceeds the implementation's intermediate width (for example, `> u128::MAX`).
   - *Result-width overflow:* Implementation returns width-overflow error and Lean's result exceeds target width (for example, `> u64::MAX`).
   No silent truncation, unchecked wrapping, or uncategorized mismatch is permitted.

### 3.2 Mandatory Core Package Oracle Matrix

Every core oracle below runs on every qualifying PR and push to `main` inside the required `lean-differential-oracles` CI job, executing both a **deterministic canonical trace corpus** (covering all 10 modeled faults in Section 9 plus boundary cases) and **randomized property-based trace fuzzing** (>= 10,000 transition steps per package per CI run, with deterministic CI seed logging and single-command failure replay).

| Package | Oracle Harness Target | Executable Mode | Modeled Scope Checked Against Production Code |
| --- | --- | --- | --- |
| `consensus-v2` | `crates/ordering_fast/tests/lean_consensus_v2_oracle.rs` | `lake exe consensus_v2_check --oracle` | Prepare/precommit/timeout transitions, merged timeout-QC selection (`highestTimeoutQcFixed`), Fault 1/2/3 traces, compact ML-DSA-87 vote sets and scheme-tag validation (`CompactVotes.lean`), and crash-reboot persistence hooks (`H_rbt`). |
| `fastpay-v3` | `crates/execution/tests/lean_fastpay_v3_oracle.rs` | `lake exe fastpay_v3_check --oracle` | Owned transfer/unwrap certification, recovery reveal/decision rules (legacy v1 and fixed v2/v3), cross-lock cancellation refusal, multi-subset deduplication, compact recovery and Option D epochs/guards (`CompactRecovery.lean`), and fee conservation. |
| `navcoin-vault` | `crates/execution/src/navcoin_vault_safety_tests.rs` (remove `#[ignore]`) + `crates/execution/tests/lean_navcoin_oracle.rs` | `lake exe navcoin_vault_check --oracle` | Full arithmetic sweep (16,075+ deterministic cases + randomized fuzzing) PLUS full route state machine: subscription, issuance, redemption, B23 live/paused gating, per-source reserve draws, Option D authority separation, and mint-handler backing-capacity enforcement. |
| `execution-ledger` | `crates/execution/tests/lean_execution_ledger_oracle.rs` | `lake exe execution_ledger_check --oracle` | Plain PFT transfers, reserve floors, `tec_` fee claims, multi-step replay resistance, root-key/everyday-key replacement and vault-guard spending limits, tested directly against `crates/state_engine` persistent storage and state-root commits. |
| `bridge-finality` | `crates/ethereum-contracts/test/LeanBridgeFinalityOracle.t.sol` (Foundry FFI) | `lake exe bridge_finality_check --oracle` | Deployed V2 receipt verifier (`#530` parent-height and authority binding, tip extension, receipt-to-mint/cancel consumption), B24 replacement contracts (`ops/b24-replacement/contracts`), export/refund mutual exclusion, and Solana deposit credit/cap bounds (`OptionDSolanaAndGenesis.lean`). |

### 3.3 Public Claims Parity Rule

External documentation and blog posts may claim differential oracle coverage only for suites that exist on `main`, pass in the required `lean-differential-oracles` CI job, and appear in the table above. Discrepancies in the two 2026-11-30 published posts (Section 10) must be corrected or superseded by an explicit errata banner until all five CI suites above are live on `main`.

---

## 4. Distributed Semantics, Composition, Liveness, and Trace Discipline

### 4.1 Shared Verdi-Style Crash-Reboot and Network-Fault Semantics (`pf-network-semantics`)

To close the distributed-system fault gap (Verdi Section 3, Figures 6–9), Post Fiat standardizes a zero-dependency shared Lean library at `formal/lean/pf-network-semantics/` (checked under G3–G8 with zero external dependencies) defining a unified small-step operational network and node-failure semantics:

```lean
-- Normative interface contract for formal/lean/pf-network-semantics/
structure DurableState (D : Type) where
  fsynced : D

structure NodeRuntime (V D : Type) where
  volatile : V
  durable  : DurableState D
  crashed  : Bool

-- Small-step environment transitions over asynchronous packet multiset `net`:
--   DELIVER   : deliver any queued packet in arbitrary order; node updates (V, D) and emits packets
--   DUPLICATE : duplicate any packet currently in `net`
--   DROP      : drop any packet from `net`
--   TIMEOUT   : fire a local timer event on a non-crashed node
--   CRASH     : clear `volatile` state on node `i`, preserve `durable.fsynced`, set `crashed := true`
--   REBOOT    : reconstruct post-reboot state via explicit hook `H_rbt : D -> (V x D)`, set `crashed := false`
```

Mandatory adoption targets:

1. **`consensus-v2`:** Model validator consensus state with explicit durable fields (`locked_qc`, `highest_voted_round`, `last_signed_prepare`, `last_signed_precommit`, `last_signed_timeout`) persisted via `H_rbt` before any vote packet enters `net`. Prove that `bft_commit_agreement` and `HonestStep.preserves` hold across arbitrary interleaved `DELIVER`, `DUPLICATE`, `DROP`, `TIMEOUT`, `CRASH`, and `REBOOT(H_rbt)` traces.
2. **`validator-signer-guard`:** Model the family high-water-mark table (<= 512 entries), configured minimum height floor, and poison bit inside `DurableState` with explicit write-ahead persistence before signature release, and extend the model to include the Rust cross-phase check. Prove `guard_no_double_sign_reachable` survives arbitrary `CRASH`/`REBOOT(H_rbt)` sequences.
3. **`fastswap-model` and `wallet-proxy-safety`:** Model durable swap decision locks (with timer expiry) and durable certificate outbox records (including compaction rules) under `CRASH`/`REBOOT(H_rbt)` so restarts cannot replay or double-settle a committed swap or overwrite a pending certificate ID.

### 4.2 Compositional Cross-Module Verification Contracts

Rather than maintaining 18 isolated micro-models, v2 mandates Verdi-style Verified System Transformer (VST) transfer lemmas (`holds(Φ, S, ↝₁) → holds(transfer(Φ), T(S), ↝₂)`) and IronFleet-style concise top-level system invariants across the three highest-risk protocol boundaries:

1. **NAVCoin Reserve–Route–Mint Composition (`navcoin-vault` + `navcoin-reserve-proofs`):**
   - Compose the per-source reserve ledger (`SourceLedger`) directly into the `navcoin-vault` route transition state machine so every source redemption debits both route supply and the named source principal atomically.
   - Require every modeled mint entrypoint (`subscribe`, `issue`, `b23Credit`) to invoke `computeBackingCapacityCeilWithUnitScale` and enforce the post-mint backing invariant as an explicit transition guard, proving top-level **End-to-End Solvency Conservation**: no reachable multi-step sequence of mint, redeem, reserve-overlay, and pause transitions can produce unbacked circulating supply.
2. **Consensus–SignerGuard–Execution Composition (`consensus-v2` + `validator-signer-guard` + `execution-ledger`):**
   - Discharge `consensus-v2`'s `HonestStep` non-equivocation hypotheses (`honest_prepare_unique`, `honest_precommit_unique`, `honest_timeout_unique`) as a formal refinement theorem from `validator-signer-guard`'s durable `guard_no_double_sign_reachable` (with cross-phase checks enabled).
   - Compose finalized block commit sequences from `consensus-v2` into `execution-ledger` trace execution, proving **Deterministic Ledger Fork-Freedom**: no two honest validators can apply conflicting state roots at the same block height.
3. **Bridge Finality–Vault Supply Composition (`bridge-finality` + `pft-lock` + `pfusdc-vault` + `weth-vault` + `navcoin-reserve-proofs`):**
   - Replace the unconstrained `proofOk : Bool` abstraction in `pft-lock`, `pfusdc-vault`, and `weth-vault` and the unconstrained `depositProofOk` in `bridge-finality` (`solana_batch_cap_bound`) with a shared typed `VerifiedReceipt` contract whose public-value fields bind `(chainId, checkpointHeight, committeeHash, receiptId, nullifier, amount, recipient)` to `bridge-finality`'s V2/B24 verifier state.
   - Compose `bridge-finality`'s canonical checkpoint ancestry (`v2_inductive_committee_ancestry_soundness` upgraded with `#530` parent-height and authority binding) with vault lock/release invariants to prove **Top-Level Cross-Chain Supply Conservation**: across all reachable joint L1 + Ethereum + Solana traces, minted wrapped supply never exceeds finalized locked/escrowed backing minus burned exits.

### 4.3 Block-One Genesis Activation and Partial-Synchrony Liveness Bounds

1. **Block-One Genesis Activation (Closing Old Choice C1):** All seven activation-gated safety fixes—Fault 1 (`consensus_v2_timeout_qc_merge_activation_height`), Faults 4–6 (`fastpay_recovery_v2_activation_height`), and Faults 7–9 (`navcoin_vault_safety_v1_activation_height`)—are mandated to activate at **block one (`height = 1`) from genesis** on all new devnets, testnets, and mainnet. For NAVCoin vault safety, this includes the required Rust genesis-configuration change in `crates/types/src/shielded_bridge_governance.rs` so height-1 activation takes effect at genesis without requiring a post-genesis governance amendment.
2. **Elimination of Fault 2 (Closing Issue #375):** Keeping `bug2_timeout_then_precommit_stalls_next_view` unfixed is rejected. `consensus_v2.rs` and the `consensus-v2` Lean model must enforce that once a validator emits a timeout vote for view `v`, it transitions its local phase past precommit for view `v` and refuses to emit a same-view precommit vote, eliminating the next-view stall entirely.
3. **End-to-End Partial-Synchrony Liveness & Progress Theorems (IronFleet DIV-2):** Under explicit partial-synchrony hypotheses—Global Stabilization Time (`GST`), bounded honest-to-honest network delay `Δ` after `GST`, weak fairness of `DELIVER` and `TIMEOUT` transitions, and `n >= 3f + 1` with at most `f` Byzantine validators—the following liveness theorems are mandatory:
   - **`consensus-v2`:** Bounded view synchronization and commit progress after `GST`: once `t >= GST` and an honest leader holds the view, a new block commits within `O(Δ)` steps with zero unbounded view stalls.
   - **`fastpay-v3`:** Bounded certification and recovery termination: every valid owned-object transfer submitted by an honest client either confirms within one honest-quorum round-trip (`2Δ`) or terminates deterministically via fixed recovery (`confirm` or `cancel`) within one bounded recovery window after expiry.
   - **`fastswap-model`:** Bounded swap resolution: every initiated swap reaches either a confirmed effects certificate or a deterministic expiry-triggered safe abort within a proved upper bound on views/timers, preventing permanently frozen liquidity.

### 4.4 Multi-Step Trace Specifications and Formal Ghost-State Erasure

1. **Multi-Step Inductive Trace Invariants & Trace-State Agreement (Verdi DIV-5):**
   - Immediate-post-state-only theorems are prohibited for replay and conservation properties. `execution-ledger` (`transfer_rejects_replay`, `fee_claim_no_replay_with_original_code`), `dex-orderbook` (`cancelOffer_conserves_funds_and_blocks_reuse`), and `bridge-finality` (checkpoint-height preservation) must be proved inductively over arbitrary multi-step reachable traces (`ReachableTrace`).
   - `execution-ledger` must expose a data-structure-independent I/O trace interpreter and prove Verdi-style `trace_state_agreement` and linearizability lemmas over externally observable client and RPC request-response traces. This ties internal state invariants directly to external execution semantics so `crates/state_engine` (and future storage refactors) can prove refinement against the identical specification without rewriting protocol theorems.
2. **Formal Ghost-State Erasure / Indistinguishability (Verdi DIV-6):**
   - Model-only auxiliary accounting fields—specifically `locked` balances in `dex-orderbook`, `burned` totals in `execution-ledger`, and ghost-ledger identities in `pfusdc-vault`—must be factored out of core transition states into a dedicated Verdi-style ghost transformer wrapper (`GhostWrapper State Ghost`).
   - Each package using ghost state must prove a machine-checked **Ghost Erasure Simulation Lemma** showing that for every transition `step_ghost`, the concrete acceptance predicate and concrete post-state depend strictly on `State` and never read `Ghost`: `∀ s g₁ g₂ cmd, project (step_ghost (s, g₁) cmd) = project (step_ghost (s, g₂) cmd)`. This guarantees ghost state cannot silently strengthen preconditions or invalidate real-system safety.

### 4.5 New-Devnet & Mainnet Core Coverage Mandate

Before any testnet or mainnet genesis launch, the following core protocol surfaces must hold checked Lean packages, pinned `[sources]`, and passing differential refinement oracles:

1. **Persistent State Engine (`crates/state_engine`):** Refined against `execution-ledger`'s trace interpreter, covering key-value state roots, block-replay sync, and validator registry height transitions.
2. **Compact Votes & Governed Scheme Switching:** `consensus-v2` (extended in PR #624 on `public/main`) and `fastswap-model` must model ML-DSA-87 compact vote sets, fallback hash-based keys, scheme tags, and governed scheme switching—replacing legacy ML-DSA-65 checks in `crates/ordering_fast/src/consensus_v2/compact.rs`.
3. **Multi-Scheme Root-Key Accounts & Vault Guards:** `crypto-provider`, `execution-ledger`, and `fastpay-v3` (partially extended in PRs #625 and #627 on `public/main`) must cover `SLH-DSA-SHA2-256s` root keys, root-derived addresses, replaceable `ML-DSA-87` everyday keys, opt-in spending guards, and all active signing domain labels (closing the current 4-of-59 label gap in `crypto-provider`).
4. **Branch Unification:** The 14 additional checked packages on `superstructure/manifests` must be merged onto `main` (resolving PR #429) and synchronized with Gates G9–G12 so one unified branch holds all 19 packages (18 standalone + PFSH02 + shared `pf-network-semantics`).

---

## 5. Trusted Computing Base (TCB) and Gate Defense-in-Depth

### 5.1 Three Explicit TCB Layers

A clear TCB boundary prevents conflating mathematical proof soundness with runtime execution trust (Lean 4 Sections 3 and 5; Verdi Section 2.6):

| TCB Layer | Components Trusted | What Depends on It | Mitigations Against Failure |
| --- | --- | --- | --- |
| **1. Proof Kernel TCB** | Lean 4.20.0 kernel, `Init` standard library, `lean4checker` at commit `aeaca0f19e8ff3ab8e0c98a52985cba7dcfb2234`, `scripts/check-lean-formal-proofs`, GitHub CI runner, and human review of theorem statements/hypotheses. | Mathematical soundness of every checked theorem (`propext`, `Classical.choice`, `Quot.sound`). | SHA-256 archive pins (G4), `lean4checker --fresh` replaying `Init` (G8), release-gate independent export checker (`nanoda_lib`), banning `native_decide` so the compiler is never inside the Proof Kernel TCB. |
| **2. Compiled Oracle TCB** | Lean 4 proof-erasure pass, LCNF/IR lowering, Lean-to-C code generator, `Init` C runtime primitives, host C compiler, and the Rust/Foundry differential test harness (`α` projection). | Execution fidelity of `lake exe` differential refinement oracles (G10). | Strictly isolated from Layer 1 (a compiler bug cannot forge a theorem); `[executable_definitions]` fingerprinting (G9) prevents silent harness tampering; `α` projection and deterministic corpus are `CODEOWNERS`-reviewed. |
| **3. Network & IO Shim TCB** | Unverified Rust OS syscalls, TCP/TLS/libp2p wire framing, kernel disk `fsync` implementation, and Solidity EVM/SP1 zkVM verifier runtime outside modeled boundaries. | Mapping physical packets, clocks, and disk persistence onto `pf-network-semantics` (`DELIVER`, `DUPLICATE`, `DROP`, `TIMEOUT`, `CRASH`, `REBOOT`, `H_rbt`). | Explicitly bounded and enumerated per package; wire framing checked separately in `network-framing`; SP1 guest public-value contracts explicitly typed at the `bridge-finality` interface. |

### 5.2 Defense-in-Depth: Overlapping Gates (`SNEAKY_MODULE` and `FP_FIXTURE_MODULE`)

Gates G5, G7, G8, and G9 overlap deliberately so no single bypass compromises proof integrity:

- **Environment-Hacking Defense (`SNEAKY_MODULE`):** The self-test fixture constructs a covert elaborator using `elab` and split strings (`debug.skipKernelTC`) to inject `theorem bad : False := True.intro` without kernel checking, then exposes `theorem everything_false : False := bad`.
  - With all gates active, **G5 (source scan)** rejects it on `import Lean`, `elab`, and `addDecl`.
  - With G5 disabled, **G7 (axiom audit)** rejects it because `bad` has no source position.
  - With G5, G7, and G9 disabled, **G8 (`lean4checker --fresh`)** rejects it with `(kernel) declaration type mismatch`.
- **Fingerprint Tampering Defense (`FP_FIXTURE_MODULE`):** Against `model_safe (s : ModelState) (h : s.limit = 0) : hop1 s = 1`, G9 rejects: weakening the conclusion (`: True := trivial`), adding a vacuous hypothesis (`_h : False`), mutating text after a `U+2028` Unicode line separator, modifying directly referenced `hop1`, modifying `ModelState.tag`, or modifying 2-hop transitive `hop2`, while permitting alpha-renaming of bound variables and proof-body refactoring. Under v2 G9, mutating any function reachable from `Main.lean` in `executables` is similarly rejected via `[executable_definitions]`.

### 5.3 Fingerprinting and Source-Scan Semantics Under Mathlib (PFSH02)

Because Mathlib relies heavily on tabled typeclass resolution (discrimination trees), hygienic macros, and custom notations (Lean 4 Sections 1–2):

- **Canonical Digest Stability:** `AUDIT_TEMPLATE` hashes kernel-elaborated `Expr` terms after stripping binder names and metadata and indexing universe levels positionally. Synthesized typeclass instances appear explicitly in the kernel `Expr`, which guarantees that swapping a typeclass instance (for example, changing a metric or norm instance on a Hilbert space) changes the digest rather than silently altering theorem semantics. Because Mathlib upgrades can legitimately alter synthesized instance terms, Mathlib revisions are pinned by exact git commit in `formal/lean/lake-manifest.json` and upgraded only via the explicit upgrade workflow (Section 6.1).
- **Source-Scan Policy for PFSH02:** Under `--pfsh02` (G11), external imports are restricted strictly to `Init.*`, `Mathlib.*`, and `PFSH02.*`. All 16 forbidden lexical tokens remain banned inside `formal/lean/PFSH02/**` (`allow = []`), while standard Mathlib notations imported from pre-verified `.olean` archives remain usable because G7 audits transitive axioms and G8 replays every declaration through `lean4checker --fresh`.

---

## 6. Operational Procedures and Verification Commands

### 6.1 Standard Workflows

**Adding a Checked Package:**
1. Create `formal/lean/<name>/` with `lakefile.toml` (G3), `lean-toolchain` (`leanprover/lean4:v4.20.0`, G4), Lean modules, `Main.lean` (supporting `--oracle` for core packages), and `README.md` (recording modeled paths, base commit, assumptions, and omissions).
2. Run `lake build --wfail` inside the package directory.
3. Generate `[theorems]`, `[definitions]`, `[executable_definitions]`, and `[sources]` via `scripts/check-lean-formal-proofs --print-theorems formal/lean/<name>` and `--print-sources formal/lean/<name>`, save to `lean-check.toml` with `allow = []` and `executables = [...]`.
4. Add the paired differential refinement oracle (for core packages) and `[[proofs]]` entry in `superstructure/<component>/component.toml` (G14).
5. Run `scripts/check-lean-formal-proofs --strict-sources`, `scripts/check-lean-formal-proofs --self-test`, and `scripts/check-superstructure`.

**Upgrading Lean 4 or Mathlib:**
1. Update `lean-toolchain` across all packages and root, `LEAN_VERSION` in `.github/workflows/lean-formal-verification.yml`, `formal/lean/lean-release.sha256`, `LEAN4CHECKER_TAG`/`LEAN4CHECKER_COMMIT` in `scripts/check-lean-formal-proofs`, and `formal/lean/lean4checker.sha256`.
2. For `PFSH02`, update `formal/lean/lakefile.toml` and pin the matching Mathlib commit in `formal/lean/lake-manifest.json`.
3. Rebuild all packages + `PFSH02`, refresh moved fingerprints preserving `executables` and `allow = []`, run the full differential oracle suite, and submit a single `CODEOWNERS`-reviewed upgrade PR executing an explicit upgrade verification CI run.

### 6.2 Mandatory Four-Point PR Review Checklist (G13 / R25)

Every PR that modifies a theorem statement, a pinned digest, a `[sources]` entry, or a non-TCB `[[allow]]` waiver must include a signed PR checklist attested by a `CODEOWNERS` reviewer:

1. **Non-Weakening Check:** Verify no theorem conclusion was weakened and no unmeetable or circular precondition was added to a hypothesis.
2. **Assumption Reality Check:** Verify every remaining model assumption matches the deployed protocol and network/storage TCB (Section 5.1).
3. **Non-Vacuity Witness Check:** Verify every general theorem has a machine-checked concrete non-vacuity witness showing its hypotheses are simultaneously satisfiable.
4. **Implementation Parity Check:** Verify the updated `[sources]` files match the Lean model semantics and pass the differential refinement oracle without unexplained overflow or error-class remappings.

### 6.3 Reproducible Verification Commands

Run from the repository root with Lean 4.20.0 and pinned `lean4checker` on `PATH` (or `LEAN4CHECKER` set):

```bash
# Gates G1-G10: check every standalone package
scripts/check-lean-formal-proofs

# Gate G11 (on public/main after PR #620): check Mathlib-backed PFSH02 suite
scripts/check-lean-formal-proofs --pfsh02

# Gate G12 (on public/main after PR #620): strict modeled-source drift check
scripts/check-lean-formal-proofs --strict-sources

# Checker self-test suite (negative violation injection)
scripts/check-lean-formal-proofs --self-test

# Print canonical fingerprints for a package
scripts/check-lean-formal-proofs --print-theorems formal/lean/dex-orderbook

# Gate G14 (on superstructure/manifests): verify component manifests and attachments
scripts/check-superstructure
python3 scripts/test-check-superstructure.py

# Existing NAVCoin arithmetic differential test (on superstructure/manifests; un-ignored under v2 G10)
cargo test -p postfiat-execution --lib rust_and_lean_agree -- --ignored --nocapture

# Inspect branch protection status (returns 404/unprotected until G13 is enabled)
gh api repos/postfiatorg/postfiatl1v2/branches/main/protection
```

---

# Part II — Verified Repository Baseline & Complete Package Audit

This part separates **verified repository reality today** from the normative v2 target in Part I. Every file path, commit hash, theorem count, and gap below was verified directly against `public/main` (`42cdd44e0`, 2026-12-09) and `public/superstructure/manifests` (`09894edd2`, 2026-12-09).

## 7. Honest `On main today` vs. `superstructure/manifests` Baseline

Between 2026-12-06 and 2026-12-09, five Lean pull requests landed on `public/main` (`#620`, `#624`, `#625`, `#626`, `#627`) that have not yet been merged into `public/superstructure/manifests`, while 14 standalone packages and `scripts/check-superstructure` remain on `public/superstructure/manifests` awaiting PR #429.

### 7.1 Current Branch Divergence Summary

| Dimension | `public/main` (`42cdd44e0`, 2026-12-09) | `public/superstructure/manifests` (`09894edd2`, 2026-12-09) | Normative v2 Target (Part I) |
| --- | --- | --- | --- |
| **Checked Standalone Packages** | 4 (`bridge-finality`, `consensus-v2`, `fastpay-v3`, `navcoin-vault`): 39 Lean files, 512 theorems, 1,675 defs (after PRs #624–#627). | 18 packages: 88 Lean files, 670 theorems, 1,810 defs (pre-#624–#627). | All 18 standalone packages + `PFSH02` + shared `pf-network-semantics` unified on `main`. |
| **PFSH02 (Mathlib)** | **Implemented in CI (PR #620):** `--pfsh02` Gate 9 builds with pinned `lake-manifest.json` (`c211948581...`), audits axioms, runs `lean4checker`, and pins 112 theorems / 122 defs in `formal/lean/PFSH02/lean-check.toml`. | Excluded by `EXCLUDED` (`scripts/check-lean-formal-proofs`); no CI build or `lean-check.toml`. | Required branch-protected check (`lean-pfsh02-mathlib`, G11) with `--fresh`. |
| **Allowlist Lock & Drift Gate** | **Partially implemented (PR #620):** Gate 10 locks `allow = []`; Gate 12 pins 35 `[sources]` hashes across 5 packages, but CI `lean-source-drift` runs warn-only `--check-sources`. | Neither Gate 10 nor Gate 12 exists yet. | Blocking `--strict-sources` in required CI (G12) + `allow = []` lock (G5). |
| **Differential Oracles in CI** | **Not built.** Zero differential tests exist on `public/main`; all 4 executables test models against themselves. | One `#[ignore]`d arithmetic-only Rust–Lean test (`rust_and_lean_agree_on_floor_capacity_and_settlement`, 16,075 cases); not run in CI. | 5 required CI differential refinement oracles covering full state transitions + >= 10,000 fuzz steps (G10). |
| **Branch Protection & `CODEOWNERS`** | `.github/CODEOWNERS` expanded in PR #620 to cover `/formal/lean/`, `lean-check.toml`, checker, and workflow; **GitHub branch protection still not enforced**. | No branch protection; direct commit `3f241f392` modified `formal/lean/navcoin-vault/README.md` without a PR. | Enforced GitHub rulesets, PR-only merges, required aggregator check, mandatory 4-point checklist (G13). |
| **Crash-Reboot, Composition, Liveness, Trace/Ghost, Linter/Fresh** | **Not built.** `linter.*` values unchecked; `lean4checker` runs without `--fresh`; executable-only defs unpinned; Fault 2 unfixed; no shared `H_rbt` or cross-module theorems; `crates/state_engine` unmodeled. | Same gaps, plus `consensus-v2`, `fastpay-v3`, `bridge-finality`, `navcoin-vault` lack PRs #624–#627 Option D / compact-vote proofs. | Full compliance with Part I Gates G3, G8, G9 and Sections 4.1–4.5. |

### 7.2 As-Built Limits (Until Part I Implementation Completes)

Readers evaluating current repository artifacts before all Part I deliverables merge must account for these current-state limits:

- **L1 (Code-to-Model Gap):** Until Gate G10 differential oracles and Gate G12 `--strict-sources` run in required CI, a green Lean run verifies only the hand-written model, not executing Rust or Solidity code. Prior to PRs #624–#627, 9 of 18 packages' modeled sources drifted on `main` after their base commits (`crypto-provider`: #481/#514/#515/#528; `wallet-proxy-safety`: #441/#482/#497/#505; `consensus-v2`: #367/#371/#547; `execution-ledger`: #481/#517; `bridge-finality`: #368/#530; `fastpay-v3`: #366/#365; `navcoin-reserve-proofs`: #530/#547; `navcoin-vault`: #368; `validator-signer-guard`: #547).
- **L2 (Unenforced Merge Gates):** Until GitHub branch protection (G13) is turned on for `main` and `superstructure/manifests`, checks remain advisory and a single PR can alter a statement and digest together without required `CODEOWNERS` sign-off.
- **L3 (Dated Devnet Observations):** Dated observations of `postfiat-wan-devnet-2` (2026-11-30 height 2059; 2026-12-02 height 2255) identified release `v0.5.0-devnet2` (`9f04bf2a2`, 2026-11-28), which contains PFSH02 sources (PFSH03 activated at height 1910 per the 2026-11-27 network record, building on the 2026-11-25 handoff `docs/status/handoff-2026-11-25.md:92`) and predates PRs #366–#368, the checker, and all 18 checked packages. Later devnet/testnet activations remain outside this static repository audit.
- **L4 (Manifest Assurance vs. Green CI):** On `superstructure/manifests`, `scripts/check-superstructure` passes default mode with 0 errors, 49 gaps, and 0 of 27 components `assured` (while `--strict` exits 1). Plain-English `says` strings are name-checked against `lean-check.toml` keys only; semantic accuracy requires human review.
- **L5 (Unreplayed `Init` & Local Tool Trust):** Until G4 and G8 upgrade `lean4checker` to `--fresh` and enforce local tool SHA-256 checks, `Init` is trusted via the Lean 4.20.0 tarball hash and local runs do not verify binary digests.
- **L6 (Self-Test & Pending PR Hygiene):** On `superstructure/manifests`, 7 of 16 forbidden scan tokens lack dedicated single-token scan cases in `--self-test` (`syntax`, `run_cmd`, `initialize` appear in no case), and PRs #513 (append-only FastPay fence history) and #534 (one FastPay recovery trace comparison) ended `action_required` without a CI package result.

### 7.3 Priority Closure Matrix (As-Built Findings -> Normative v2 Deliverables)

| Priority | Baseline Finding | Normative v2 Closure |
| --- | --- | --- |
| **P0** | **F1 / F4 — Unbridged formality gap, silent drift across 9 packages, and missing advertised `--oracle` suites.** | Gate G10 (5 required CI differential refinement oracles + un-ignoring NAVCoin test), Gate G12 (`--strict-sources`), Section 3.3 public-claim parity. |
| **P1** | **F2 / O3 / O6 — No branch protection, advisory CI, direct pushes, and no mandatory review checklist.** | Gate G13 (branch protection on `main` & `superstructure/manifests`, path-filter fallback aggregator, PR-only merges, `CODEOWNERS` + 4-point checklist). |
| **P1** | **O1 & Fault 2 — Unscheduled genesis activation for Faults 1 and 4–9; Fault 2 kept unbounded; missing end-to-end liveness.** | Section 4.3 (block-one genesis activation including NAVCoin code change, Fault 2 fix closing #375, partial-synchrony `GST` liveness theorems). |
| **P1** | **F3 / O2 — PFSH02 skipped on `superstructure/manifests` (fixed via Gate 9 on `public/main` in PR #620).** | Gate G11 (required `lean-pfsh02-mathlib` CI job with `--fresh` across unified branch). |
| **P1** | **Omitted crash-reboot/network faults & siloed uncomposed micro-models.** | Section 4.1 (`pf-network-semantics` with `CRASH`/`REBOOT`/`H_rbt`) and Section 4.2 (3 cross-module composition contracts). |
| **P2** | **F5 / F6 / F8 — 14 packages not on `main`; 0/27 components `assured`; missing R17/R18 negative tests; `crates/state_engine` & root-key accounts unmodeled.** | Section 4.4 (trace-state agreement for `state_engine`, ghost erasure), Section 4.5 (branch unification + multi-scheme custody proofs), Gate G14 (`model-proof` reviews + negative tests). |
| **P3** | **F7 / F9 / F10 / F11 / F12 — Unchecked `linter.*` values, executable-only defs unpinned, unverified local tools, missing self-test token cases, no `--fresh` replay.** | Gates G3 (`linter.* = true`), G4 (local digest verification), G5 (all 16 token self-test cases + `allow = []`), G8 (`--fresh` + release export verifier), G9 (`[executable_definitions]`). |

---

## 8. Package Inventory and Complete Proof Coverage Matrix

All 19 packages (18 standalone packages plus `PFSH02`) remain in scope. Table counts reconcile both branches honestly: the `manifests` columns reflect `public/superstructure/manifests` (`09894edd2`, matching CI run `47577907515`), and the `public/main` column reflects `42cdd44e0` after PRs #620 and #624–#627. "Attached to" lists `component` (`rules_out` / `found` / `not_covered` manifest entries).

| Package | On `main` (`42cdd44e0`: files / thms / defs / sources) | On `manifests` (`09894edd2`: files / thms / defs) | Executable | Attached to (manifest claims) |
| --- | --- | --- | --- | --- |
| `bridge-finality` | yes (6 / 98 / 539 / 15) | 5 / 59 / 377 | `bridge_finality_check` | `bridge-core` (6/1/8), `execution-and-state` (5/0/6), `solana-bridge` (4/0/7) |
| `consensus-v2` | yes (12 / 183 / 382 / 3) | 11 / 136 / 229 | `consensus_v2_check` | `consensus` (5/2/5), `mempool-and-ordering` (6/2/4) |
| `crypto-provider` | pending #429 | 4 / 21 / 49 | `crypto_provider_check` | `signatures` (5/0/5) |
| `debug-shielded-pool` | pending #429 | 3 / 13 / 40 | `debug_shielded_pool_check` | `orchard` (5/0/5) |
| `dex-orderbook` | pending #429 | 3 / 6 / 30 | `dex_orderbook_check` | `dex` (5/0/5) |
| `execution-ledger` | pending #429 | 5 / 28 / 54 | `execution_ledger_check` | `execution-and-state` (6/0/6) |
| `fastpay-v3` | yes (13 / 130 / 509 / 7) | 12 / 95 / 359 | `fastpay_v3_check` | `execution-and-state` (4/3/4), `fastpay` (5/3/7) |
| `fastswap-model` | pending #429 | 3 / 24 / 80 | `fastswap_model_check` | `fastswap` (5/0/5) |
| `identity-flags` | pending #429 | 3 / 10 / 33 | `identity_flags_check` | `identity` (5/0/4) |
| `message-protocol` | pending #429 | 4 / 14 / 57 | `message_protocol_check` | `message-protocol` (5/0/5) |
| `navcoin-reserve-proofs` | pending #429 | 6 / 39 / 43 | `navcoin_reserve_proofs_check` | `navcoin` (6/0/6) |
| `navcoin-vault` | yes (8 / 101 / 245 / 9) | 8 / 103 / 178 | `navcoin_vault_check` | `execution-and-state` (4/3/3), `navcoin` (7/3/6) |
| `network-framing` | pending #429 | 5 / 34 / 66 | `network_framing_check` | `networking` (5/0/5) |
| `pft-lock` | pending #429 | 3 / 7 / 31 | `pft_lock_check` | `pft-token-bridge` (5/0/5) |
| `pfusdc-vault` | pending #429 | 3 / 13 / 26 | `pfusdc_vault_check` | `pfusdc-bridge` (5/0/5) |
| `validator-signer-guard` | pending #429 | 3 / 23 / 65 | `validator_signer_guard_check` | `validator-service` (5/0/6) |
| `wallet-proxy-safety` | pending #429 | 4 / 33 / 67 | `wallet_proxy_safety_check` | `wallet-proxy` (6/0/6) |
| `weth-vault` | pending #429 | 3 / 12 / 26 | `weth_vault_check` | `shielded-funding` (5/0/6) |
| **Standalone Subtotal (18)** | **4 pkgs: 39 / 512 / 1,675 / 34** | **18 pkgs: 88 / 670 / 1,810** | **18** | **23 entries: 119 / 17 / 124** |
| `PFSH02` (Mathlib root) | yes (10 / 112 / 122 / 1, Gate 9 CI) | 10 / ~112 (skipped) | none | `pq-privacy` (0/0/4) |
| **Total (19 packages)** | **5 checked pkgs: 49 / 624 / 1,797 / 35** | **18 checked + 1 skipped: 98 files** | **18** | **24 entries** |

### 8.1 Core Protocol Packages on `public/main` (Plus `PFSH02`)

Note: In every package summary below, each bullet states an independent machine-checked theorem under its own stated hypotheses, and code-to-model agreement requires the Gate G10 differential oracle (omitted from per-package repetition).

#### `bridge-finality`
- **Scope & Headline:** Models Ethereum receipt verifiers V1/V2, export/refund lifecycle, Solana deposit bridge, and (on `public/main` via PR #626) `OptionDSolanaAndGenesis.lean` (PFSOLRC2 Option D recipients, #586 genesis binding, #608 transition exclusivity). Headline: `v2_inductive_committee_ancestry_soundness` (`BridgeFinality/VerifierV2.lean:855`).
- **Proves / Rules Out (Baseline):**
  - Under `cfg.valid`, `ProofSound`, and `V2Reachable`, every canonical checkpoint has an `AncestryChain` from the anchor and every accepted receipt satisfies `ValidAncestrySegment` (`v2_inductive_committee_ancestry_soundness`).
  - No `V2Trace` accepts the same `receiptIdentifier` or `proofNullifier` twice (`v2_no_receipt_replay`, `v2_no_nullifier_replay`), and verifier tip height is monotone (`v2_tip_height_monotone`).
  - Under `ProofSound` and `CheckpointHeightUnique`, one modeled step preserves already-positive checkpoint heights.
  - Along any `JointTrace`, an export packet cannot transition between `destinationConsumed` and `sourceRefunded` (`l1_export_refund_mutual_exclusion`), and for `BFT_CHECKPOINT` routes with `allowUnverifiedReplay = false`, L1 spendable plus Ethereum wrapped supply never exceeds `initialPftlSupply` (`bft_route_cross_chain_supply_bound`).
  - Under `HandoffProofSound` and `SolanaReachable`, credited deposit IDs stay pairwise distinct (`solana_no_duplicate_deposit_credit`), and `issuedSupply <= navCap` (`solana_batch_cap_bound`, where `depositProofOk` is currently unconstrained).
  - Fault witness (`found`): Fault 10 (`v1_p0_01_forge_checkpoint_and_accept_unauthenticated_committee`, known and fixed before modeling).
- **Current Omissions -> v2 Target:** Baseline `VerifierV2.lean` predates PR #530's parent-checkpoint height/authority binding and receipt-to-mint consumption, omits deployed `PFTLFinalityVerifierV1.sol` and `ops/b24-replacement/contracts`, omits runtime `block.chainid` and contract-code checks, and leaves `depositProofOk` unconstrained. v2 mandates aligning the model and Foundry oracle with deployed V2/B24 contracts, binding `depositProofOk`, upgrading single-step height preservation to multi-step reachability, and composing with the three vault packages (Sections 3.2, 4.2, 4.4).

#### `consensus-v2`
- **Scope & Headline:** Models prepare, precommit, and timeout rules of `crates/ordering_fast/src/consensus_v2.rs`, plus (on `public/main` via PR #624) `CompactVotes.lean` modeling compact consensus votes and BFT safety. Headline: `bft_commit_agreement` (`ConsensusV2/Safety.lean:539`).
- **Proves / Rules Out (Baseline):**
  - In a `SystemExecution` with `2q > n + f`, at most `f` faulty validators, and ordered honest steps, two authentic precommit QCs at one height cannot commit conflicting blocks (`bft_commit_agreement`).
  - Along any `ValidValidatorTrace`, an honest validator signs at most one prepare, precommit, and timeout per round (`honest_prepare_unique`, `honest_precommit_unique`, `honest_timeout_unique`), and `HonestStep` preserves `SafetyInvariant` and `StateMonotone` (`HonestStep.preserves`).
  - For `n >= 1`, two duplicate-free quorums of size >= `floor(2n/3) + 1` share at least one honest validator when faulty count <= `floor((n-1)/3)` (`bft_quorum_intersection_honest`).
  - `highestTimeoutQcFixed` selects the top-ranked block with smallest `certId`, extends the legacy selector, succeeds on authentic prepare QCs, and is permutation-invariant (`highestTimeoutQcFixed_some_spec`, `highestTimeoutQcFixed_extends_strict`, `highestTimeoutQcFixed_ok_of_authentic_prepare_qcs`, `highestTimeoutQcFixed_perm`).
  - Fault witnesses (`found`): Faults 1, 2, and 3 (Section 9).
- **Current Omissions -> v2 Target:** Baseline omits end-to-end liveness, Fault 2 fix, networking, timers, crash-reboot persistence (`H_rbt`), validator-set changes, and composition with `validator-signer-guard` and `execution-ledger`. v2 closes all of these via `pf-network-semantics`, Fault 2 closure + `GST` liveness, cross-module composition, and the Rust differential oracle (Sections 3.2, 4.1–4.3).

#### `fastpay-v3`
- **Scope & Headline:** Models legacy and fixed FastPay recovery in `crates/execution/src/owned_transfer_recovery.rs`, plus (on `public/main` via PR #625) `CompactRecovery.lean` (compact recovery, Option D epochs/guards, fee floor). Headline: `certified_payment_cannot_be_cancelled` (`FastPayV3/Attestation.lean:177`).
- **Proves / Rules Out (Baseline):**
  - Under `2q > n + f`, <= `f` faulty validators, and the honest vote-and-attestation lock, a rival lock cannot cancel a certified payment (`certified_payment_cannot_be_cancelled`); two overlapping verified certificates must certify the same order and digest (`cross_lane_exclusivity_bft`).
  - Fenced inputs reject subsequent transfer/unwrap certificates (`fenced_blocks_transfer_cert`, `fenced_blocks_unwrap_cert`); fixed traces preserve pairwise-disjoint fences (`no_conflicting_fences_for_ref`), and cancellation advances live object versions (`cancelled_fence_advances_version`).
  - Fixed traces conserve total value with nondecreasing burned fees (`traceFixed_conserves`); given eligible ledger and table capacity, `fixed_recovery_confirm_liveness` proves the modeled reveal batch and confirm decision succeed.
  - Fault witnesses (`found`): Faults 4, 5, and 6 (Section 9).
- **Current Omissions -> v2 Target:** Baseline assumes rather than models the validator lock table, omits multi-committee rotation, transition from legacy to fixed rules, and network submission/delivery liveness. v2 mandates block-one activation of fixed rules, end-to-end recovery termination under `GST`, and the CI Rust differential oracle (Sections 3.2, 4.3).

#### `navcoin-vault`
- **Scope & Headline:** Models primary-market arithmetic, route transitions (PR #368), per-source reserve ledger (`superstructure/manifests` PR #478), and (on `public/main` via PR #627) `OptionDAndFeeSchedule.lean` (Option D authority separation and Pillar 07 NAVCoin fee proofs). Headline: `computeBackingCapacityCeil_preserves_invariant` (`NavcoinVault/MarketPolicy.lean:433`).
- **Proves / Rules Out (Baseline):**
  - Under `denom > 0` and `redeemMultiplierBps <= 10000 <= issueMultiplierBps`, split redemptions cannot extract rounding profit (`primary_split_redemption_fixed_with_floor_base_value`).
  - `computeNavFloorWithUnitScale` satisfies the backing invariant (`computeNavFloor_satisfies_backing_invariant`); minting up to `computeBackingCapacityCeilWithUnitScale` preserves backing (`computeBackingCapacityCeil_preserves_invariant`).
  - Modeled route transitions preserve validity (`steps_preserves_valid`); bridge transitions conserve `authorizedValidSupply` (`bridge_transitions_conserve_authorized_supply`); paused or non-live B23 credits are rejected (`b23_credit_v1_refuses_unless_live`, `not_live_b23_credit_v1_blocks_supply_mint`).
  - On `superstructure/manifests`: paused routes refuse live-requiring actions (`paused_route_refuses_live_transitions`), four exit actions remain pause-independent (`exit_step_independent_of_liveness`), and `redeemSource` draws solely from the named source principal (`source_redeem_draws_only_on_named_source`).
  - Fault witnesses (`found`): Faults 7, 8, and 9 (Section 9).
- **Current Omissions -> v2 Target:** Baseline leaves `SourceLedger` uncomposed with the route model, no modeled mint handler enforces `computeBackingCapacityCeil`, and the single Rust–Lean differential test (`rust_and_lean_agree_on_floor_capacity_and_settlement`, 16,075 arithmetic cases) is `#[ignore]`d and absent from `public/main`. v2 mandates un-ignoring and expanding the oracle to full route/mint/reserve transitions, composing reserve–route–mint backing enforcement, and activating NAVCoin vault safety at block one from genesis (Sections 3.2, 4.2, 4.3).

#### `PFSH02` (Root Mathlib Package)
- **Scope & Status:** Ten Lean files (2,856 lines, 112 theorems, 122 pinned definitions on `public/main`) formalizing the post-quantum shielded payment security proofs (`docs/security/peel-binius-shielded-pq-payments.md`), covering PFSH02 compressed-oracle bounds and PFSH03 spend-authorization hybrids (`mode3_forge_dichotomy`, `pfsh03_spend_auth_dichotomy`, `theorem5_global_privacy`).
- **Baseline vs. v2:** Checked in CI on `public/main` via Gate 9 (`scripts/check-lean-formal-proofs --pfsh02`, PR #620) against Mathlib `v4.20.0` pinned at commit `c211948581bde9846a99e32d97a03f0d5307c31e`, still excluded on `superstructure/manifests`. v2 promotes Gate 11 (`lean-pfsh02-mathlib` with `lean4checker --fresh`) to a required branch-protected check across all branches and updates PFSH03 commentary to align with `ML-DSA-87` / root-key spend authorization.

### 8.2 Fourteen Standalone Packages on `superstructure/manifests` (Pending PR #429)

None of the fourteen packages below currently carries a `found` entry (an empty `found` list records no modeled fault witness, not absence of implementation bugs).

- **`crypto-provider`** (`crates/crypto_provider`; headline `preparedVerify_eq_reference`): Proves cached ML-DSA-65 verification matches `referenceVerify` on a sound <= 64-key cache, key preparation preserves cache bounds (`prepareKey_preserves_sound`), four modeled signing labels are pairwise distinct (`signature_contexts_pairwise_distinct`), and canonical `pf` address parsing rejects non-lowercase variants (`parseCanonicalAddress_rejects_noncanonical`). *Omissions -> v2:* Omits 55 of 59 signing labels, `ML-DSA-87`, and `SLH-DSA-SHA2-256s` root-key custody (Section 4.5).
- **`debug-shielded-pool`** (`crates/privacy`; headline `spendNote_rejects_reuse_reachable`): Proves successful spends prevent reuse across reachable states, nullifier sets grow monotonically (`reachable_nullifiers_mono`), and accepted migrations preserve well-formedness while lowering unspent balance (`migrateNote_preserves_wf_and_drops_value`). Gate accepts five dev chain IDs (rejecting `postfiat-wan-devnet-2`). *Omissions -> v2:* Omits production Orchard pool accounting, per-asset separation, and partial-mint failure.
- **`dex-orderbook`** (`crates/execution/src/fees_offer_planning.rs`; headline `fillOffer_preserves_wf_and_price`): Proves accepted fills preserve well-formedness, original quantity bounds, pre-fill remaining price ratio, and model-only maker balances; accepted cancellations conserve model-only `spendable + locked` and block an immediate subsequent fill or cancel (`cancelOffer_conserves_funds_and_blocks_reuse`). *Omissions -> v2:* Upgrade immediate-post-state cancellation check to multi-step reachable traces and factor model-only `locked` balance into a ghost-erasure wrapper (Section 4.4).
- **`execution-ledger`** (`crates/execution`; headline `transfer_conserves_supply`): Proves plain PFT transfers conserve balances plus model-only burned fees, reject under-funded senders (`transfer_rejects_insufficient_funds`), preserve the 10-atom account reserve (historical fee collector at zero reserve), reject immediate transfer/fee-claim replay, and prevent double-claiming `tec_` fees (`fee_claim_tec_never_double_claimed`). *Omissions -> v2:* Upgrade immediate-post-state replay proofs to multi-step traces, prove ghost erasure for `burned`, specify a storage-independent trace interpreter for `crates/state_engine`, and add root-key/guard transitions + CI differential oracle (Sections 3.2, 4.4, 4.5).
- **`fastswap-model`** (`crates/fastswap_model`; headline `fastswap_no_conflicting_effects_qcs`): Proves in a single-committee model (`n >= 4`, <= `faultTolerance n` Byzantine) that competing swaps cannot both obtain effects QCs, a swap cannot hold both confirm and cancel QCs (`fastswap_reachable_no_conflicting_decision_qcs`), and effects QCs require a confirm QC (`fastswap_effects_requires_confirm`). *Omissions -> v2:* Add crash-reboot persistence (`H_rbt`), bounded swap-completion/abort liveness under `GST`, compact vote schemes, and execution-crate parity (Sections 4.1, 4.3, 4.5).
- **`identity-flags`** (`docs/specs/identity-flag-pipeline-spec-20261023.md`; headline `flag_requires_admissible_model_and_strict_profile_failure`): Proves `.flag` output requires a present packet, non-voided round, identical non-empty primary/secondary owner bytes, model class `.flag`, and `strictProfileNotMet = true`; proves divergent/missing/empty owner bytes and met strict profiles yield `.clear`; proves shadow mode and incumbents never trigger seat holds. *Omissions -> v2:* Models the written spec only; pipeline code and four-run replay remain outside scope until pipeline code is pinned in `[sources]`.
- **`message-protocol`** (`docs/specs/message-protocol-v1.md` and `wallet-proxy`; headline `signingPreimage_injective`): Proves `validPointerFlags` enforces mutually exclusive private/public/sealed visibility bits, bounded signing preimages (< 2^32 lengths) are injective, and sealed wraps require an empty recipient-account field (`sealed_wrap_hides_recipient_account`). *Omissions -> v2:* Omits JavaScript recipient-entry size checks, wire encoding, encryption/signatures, and badge rules.
- **`navcoin-reserve-proofs`** (`crates/nav_reserve_protocol`, `crates/pftl_uniswap_proofs`, `crates/ordering_fast`; headline `quorumThresholdNat_gt_two_thirds`): Proves `overlayTotal` nonzero/u64-fit iff characterization (`overlayTotal_eq_some_iff`), rejects excess overlay deductions (`packetProofNetAssets_refuses_excess`), refuses below-quorum vote counts (`qcVoteCountAccepted_below_quorum_refused`), enforces 1–64 committee and <= 64 ancestry bounds (`witnessBoundsOk_bounds`), and characterizes spread bounds (`10000 <= issue <= 10500`, `9500 <= redeem <= 10000`). *Omissions -> v2:* Compose with `navcoin-vault` and `bridge-finality` (Section 4.2) and bind SP1 receipt field equalities.
- **`network-framing`** (`crates/network`; headline `verify_binds_domain_and_payload`): Under `EqualLenPayloadHashInjective`, proves verified frames bind domain and payload, `buildPeers` produces duplicate-free `(host, port)` assignments (`buildPeers_nodup_host_ports`), and `applyFaultPlan` delivers only input messages (`applyFaultPlan_no_fabrication`). *Omissions -> v2:* Explicitly bound SHA3-384 and TCP wire framing inside Layer 3 Shim TCB (Section 5.1).
- **`pft-lock`** (`PFTLockV1.sol`; headline `releaseTokens_preserves_valid_and_marks_consumed`): Proves accepted `releaseTokens` preserves `LockState.Valid` (`totalReleased <= totalLocked`, `tokenBalance >= totalLocked - totalReleased`) and prevents commitment replay across reachable states (`releaseTokens_rejects_replay_reachable`). *Omissions -> v2:* Replace `proofOk : Bool` with typed `VerifiedReceipt` composed with `bridge-finality` (Section 4.2).
- **`pfusdc-vault`** (`ERC20BridgeVaultV2.sol`; headline `depositV2_rejects_replay_reachable`): Proves deposit replay rejection across reachable states, paused deposit blocking (`paused_blocks_deposit`), and owner-only pause control (`setPaused_rejects_non_owner`). *Omissions -> v2:* Factor model-only ghost-ledger identity into a ghost-erasure wrapper (Section 4.4) and compose with `bridge-finality` to bind pfUSDC circulating supply to vault backing (Section 4.2).
- **`validator-signer-guard`** (`crates/node/src/validator_signer_guard.rs`; headline `guard_no_double_sign_reachable`): Proves no conflicting digests are allowed for the same family/height/view across `GuardReachable` states, rejects below-floor heights, regressions, wrong domains, and poisoned states, bounds advance refill (8 steps/sec, cap 28,800), and bounds family-table size (<= 512). *Omissions -> v2:* Add Rust cross-phase checks, `CRASH`/`REBOOT(H_rbt)` durable persistence proofs, and compositional link to `consensus-v2` (Sections 4.1–4.2).
- **`wallet-proxy-safety`** (`wallet-proxy/server.js`; headline `post_unclassified_requires_auth`): Proves unlisted POST paths and JSON-RPC methods require auth, non-loopback exposure requires tokens and allowed origins (`nonloopback_requires_tokens_and_origins`), local sessions require loopback host/remote plus `same-origin`, admission preserves validity (`admission_preserves_valid`), and outbox rejects conflicting pending certificate IDs (`enqueue_rejects_pending_conflict`). *Omissions -> v2:* Add outbox compaction and durable disk persistence under `H_rbt` (Section 4.1).
- **`weth-vault`** (`WETHBridgeVaultL1.sol`; headline `depositAtoms_preserves_valid_and_marks_seen`): Proves accepted deposits and direct transfers preserve `WethVaultState.Valid` (`totalObligations <= u64::MAX`, `wethBalance >= totalObligations * 10^9` wei), paused states block deposits/withdrawals, and pause control is owner-only. *Omissions -> v2:* Replace `proofOk : Bool` with typed `VerifiedReceipt` composed with `bridge-finality` (Section 4.2).

---

## 9. The Ten Modeled Fault Cases, Activation Schedule, and Worked Examples

### 9.1 Ten Modeled Fault Cases

"In `v0.5.0-devnet2`" refers to release tag `9f04bf2a2` (2026-11-28, identified in the dated devnet observations). Fault 3 and Fault 10 were fixed before their Lean models existed; the remaining eight were modeled alongside or prior to PRs #366–#368.

| # | Package | Modeled Fault | Witness Theorem | Implementation Fix & v2 Normative Schedule | In `v0.5.0-devnet2` | Rust / Foundry Regression Test |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `consensus-v2` | Released `Strict` timeout selector stalls on split same-block subset QCs (all 5 quorums in 4-validator example fail) and is vote-order dependent. | `bug1_every_quorum_deadlocks_highestTimeoutQc`, `bug1_highestTimeoutQc_order_dependent` | PR #367 (`consensus_v2_timeout_qc_merge_activation_height`). **v2 Mandatory:** `height = 1` at genesis (matching SP1 guest `MergeSameBlock` from height 1). | Absent (G-H1 live risk on legacy chain) | `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4` |
| 2 | `consensus-v2` | Validator times out and still precommits in the same view, rejecting the next view's fresh proposal and stalling the next view without a general delay bound. | `bug2_timeout_then_precommit_stalls_next_view` | Baseline kept open (Issue #375). **v2 Mandatory:** Prohibit same-view precommit after local timeout and prove bounded post-`GST` progress (Section 4.3). | Behavior present | `timeout_then_same_view_precommit_costs_one_view_then_commits_n4` |
| 3 | `consensus-v2` | Spent view-0 proposer slots (heights 1701, 1707) and next-view reproposal check-order defect blocking required reproposal. | `pre_fix_reproposal_burns_vote_lock` | Commits `eb0981e71`, `f684e216a` (2026-11-20), active unconditionally. | Fixed in release | `a_spent_view_is_reported_before_a_required_reproposal` |
| 4 | `fastpay-v3` | Rival order cancels an already-certified payment without validator cancel attestations. | `live_cross_lock_cancellation_exploit`, `live_cross_lock_cancel_before_reveal_window` | PR #366 (`fastpay_recovery_v2_activation_height`). **v2 Mandatory:** `height = 1` at genesis. | Absent | `timing_attack_shadow_cancel_is_refused_after_activation`, `revealed_certificate_blocks_cross_lock_cancel` |
| 5 | `fastpay-v3` | Two valid signer-subset certificates for one payment freeze recovery (`invalidRecovery`). | `live_multisubset_reveal_deadlock_6v`, `live_multisubset_reveal_deadlock_general` | PR #366 (`fastpay_recovery_v2_activation_height`). **v2 Mandatory:** `height = 1` at genesis. | Absent | `two_quorum_subsets_deadlock_before_activation_and_confirm_after` |
| 6 | `fastpay-v3` | Duplicate reveal rejected when reveal table is at capacity before deduplication. | `live_capacity_check_before_dedup_bug` | PR #366 (`fastpay_recovery_v2_activation_height`). **v2 Mandatory:** `height = 1` at genesis. | Absent | `duplicate_reveal_at_full_table` |
| 7 | `navcoin-vault` | Split 1-atom redemptions extract up to 1 extra settlement atom per redemption via ceiling rounding. | `primary_split_redemption_par_extracts_profit` | PR #368 (`navcoin_vault_safety_v1_activation_height`). **v2 Mandatory:** Code change enabling `height = 1` at genesis without governance amendment (Section 4.3). | Absent | `split_redemption_cannot_extract_rounding_atoms_after_activation` |
| 8 | `navcoin-vault` | Floor-rounded published backing capacity overstates safe mint room by up to ~`unit_scale / nav_floor` atoms. | `computeBackingCapacity_floor_violates_invariant_default_scale` | PR #368 (`navcoin_vault_safety_v1_activation_height`) + v2 mint-handler composition (Section 4.2). **v2 Mandatory:** `height = 1` at genesis. | Absent | `compute_backing_capacity_never_violates_post_mint_invariant` |
| 9 | `navcoin-vault` | Authorized issuer can execute B23 facility credit into a paused route. | `paused_b23_credit_mints_supply_counterexample` | PR #368 (`navcoin_vault_safety_v1_activation_height`). **v2 Mandatory:** `height = 1` at genesis. | Absent | `b23_mint_route_rule_follows_activation_height` |
| 10 | `bridge-finality` | V1 Ethereum receipt verifier (`PFTLReceiptFinalityVerifierV1.sol`) accepts a receipt from an unauthenticated committee. | `v1_p0_01_forge_checkpoint_and_accept_unauthenticated_committee` | V2 contract (`5806f08ad`, 2026-11-11) + PR #530 hardening. **v2 Mandatory:** Deploy audited V2/B24 contracts and bind Foundry oracle (Section 3.2). | V2 source present (audit noted legacy deployed verifier) | `testRejectsMadeUpCommittee` (Foundry) |

### 9.2 Worked Quantitative Examples

**NAVCoin Published Mint Room (Fault 8):** Given assets `A = 100,000,000` (`usd_e8`), supply `S = 999,999,999,999,999,999` atoms, floor `F = 100,000,000`, and unit scale `U = 10^18`:
- `capacity_legacy 100000000 999999999999999999 100000000 1000000000000000000` -> `ok 99999999 1 10000000000` (falsely publishes 10,000,000,000 atoms of room when exact safe room is 1 atom; minting 2 atoms breaks the backing invariant).
- `capacity_ceil 100000000 999999999999999999 100000000 1000000000000000000` -> `ok 100000000 0 0` (conservatively preserves backing). Zero floor (`capacity_ceil 100000000 1000 0 1000000000000000000`) returns `err`.

**NAVCoin Split-Redemption Rounding (Fault 7):** With NAV per unit `1,000,001`, denominator `1,000,000`, and par multipliers (`10,000` bps):
- Subscribing 100 atoms (`base_ceil 100 1000001 1000000`) costs `101`.
- Under the legacy rule (`base_ceil 1 1000001 1000000`), redeeming 1 atom pays `2` (100 single-atom redemptions extract `200` against `101` paid).
- Under the corrected rule (`base_floor 1 1000001 1000000`), redeeming 1 atom pays `1` (100 single-atom redemptions pay `100 <= 101`).
- Baseline arithmetic sweep (`rust_and_lean_agree_on_floor_capacity_and_settlement`, run locally 2026-12-06): **16,075 total cases** (2,005 NAV floor + 4,008 capacity + 6,054 settlement base value + 4,008 multiplier steps) = **14,488 exact matches + 769 intermediate `u128` overflows + 818 result-width refusals above `u64::MAX`** (with 1,470 of the 6,054 settlement cases exercising the legacy NAV alias scale).

**Consensus v2 Quorum & Timeout Merge (Fault 1):** With `q = floor(2n/3) + 1` and `f = floor((n-1)/3)`, `n = 4` gives `q = 3, f = 1` and `n = 6` gives `q = 5, f = 1`; any two quorums intersect in >= `f + 1` validators (at least one honest). When four validators hold two subset prepare QCs `{0,1,2}` and `{0,1,3}` for one block, `consensus_v2_check` step 5 confirms all 5 quorum-sized lists (four 3-of-4 and one 4-of-4) fail under the legacy selector and resolve deterministically to `ref1` under `highestTimeoutQcFixed`.

**FastPay v3 Multi-Subset Recovery (Faults 4–5):** With `n = 6, q = 5`, one payment admits 7 valid quorum signer sets (six 5-of-6 and one 6-of-6). `fastpay_v3_check` demonstrates that legacy rules store 2 reveals for one `lock_id` and abort with `.invalidRecovery`, whereas fixed rules collapse all 7 signer subsets into 1 reveal entry, reject rival-lock cancellation with `.insufficientQuorum 0 5`, and conserve total value (`600`) across the end-to-end trace as burned fees rise from `0` to `3`.

---

## 10. Public Claims Audit and Revision History

### 10.1 Audit of the 2026-11-30 Published Posts

Two blog posts published on 2026-11-30—[Lean Verification on Post Fiat](https://postfiat.org/blog/lean-verification-on-post-fiat/) and [A Hands-On Lean 4 Tutorial for Blockchain Engineers](https://postfiat.org/blog/hands-on-lean-4-tutorial-for-blockchain-engineers/)—correctly describe Lean 4.20.0 zero-dependency compilation and the distinction between models and code, yet diverge from repository reality on six material points that must be corrected or superseded under Section 3.3:

| Published Claim (2026-11-30) | Verified Repository Reality |
| --- | --- |
| Four `--oracle` suites (`lean_navcoin_oracle.rs`, `lean_consensus_v2_oracle.rs`, `lean_fastpay_v3_oracle.rs`, `LeanBridgeFinalityOracle.t.sol`) exist and pass with zero disagreements (repeated in tutorial). | None of the four files exists on `public/main` or `public/superstructure/manifests`; no `Main.lean` implements `--oracle` yet. Only one `#[ignore]`d NAVCoin arithmetic test exists on `superstructure/manifests`. Normative v2 Gate G10 mandates building and running all five suites in CI. |
| CI disallows custom `leanOptions`. | `check_lakefile` allows six named options plus `linter.*` (and currently omits value validation, closed by v2 Gate G3). |
| `lean-check.toml` pins theorem names only. | Since PR #426 (2026-12-01), it pins canonical SHA-256 digests of statements and reachable definitions (extended to executable definitions in v2 Gate G9). |
| Theorem `systemExecution_4v_commit_witness` proves consensus non-vacuity. | That name does not exist; the pinned witnesses are `systemExecution_nonvacuous_commit_f0` and `systemExecution_nonvacuous_commit_f1`. |
| `ProofSound` includes checkpoint-height uniqueness. | Height uniqueness is a separate hypothesis (`CheckpointHeightUnique`) in `bridge-finality`. |
| Checking an overlapping revealed certificate alone stops cancellation. | Cancelling an unrevealed conflicting order requires a quorum of validator attestations. |

### 10.2 Revision History

| Date (UTC) | Milestone | Reference |
| --- | --- | --- |
| 2026-11-11 | V2 Ethereum receipt verifier added with Foundry tests (fixes Fault 10). | `5806f08ad` |
| 2026-11-20 | Spent view-0 proposer lock and next-view reproposal check-order fixed (Fault 3). | `eb0981e71`, `f684e216a` |
| 2026-11-25 | Handoff records local `lake build PFSH02` passing; PFSH02 added to repo 2026-11-27 (PR #280). | `docs/status/handoff-2026-11-25.md`, `b121df606` |
| 2026-11-28 | Release `v0.5.0-devnet2` cut (contains PFSH02; predates checker and PRs #366–#368). | `9f04bf2a2` |
| 2026-11-30 – 12-02 | Checker, workflow, SHA-256 fingerprints (#426), `CODEOWNERS`, 4 `main` packages (#366–#368), and 14 `superstructure/manifests` packages (#429) added. | `816b6fa34`, `b1f5eb74d`, `52a15182a`, `ad33891d7` |
| 2026-12-05 – 12-06 | PRs #530 (`VerifierV2`), #547 (compact votes), #554 (`crates/state_engine`), and #557 (workflow concurrency) land on `main`; Formal Proofs Spec v1 written and fact-checked across three revisions. | `6f5704560`, `f69d2a8cb`, `3e0eeaffd`, PR #563 |
| 2026-12-08 | PR #620 lands Gate 9 (`PFSH02` Mathlib CI), Gate 10 (`allow = []` lock + expanded `CODEOWNERS`), and Gate 12 (`[sources]` drift warn); PRs #624–#627 add compact votes, compact recovery, Option D Solana/genesis, and NAVCoin Option D proofs on `public/main`. | `2d80c1a98`, `4ebc34000`, `fe2dd7efb`, `a731e5a67`, `b8f99db3d` |
| 2026-12-09 | **Formal Proofs Specification v2:** Eliminates deferred founder option menus; commits decisively to CI differential refinement oracles, Verdi-style crash-reboot/network semantics, cross-module composition, block-one genesis activation, Fault 2 closure + `GST` liveness, strict drift/linter/fresh-replay gates, and branch protection; separates normative target (Part I) from verified as-built baseline (Part II). | This document (`docs/formal-proofs-v2-conformance`) |
