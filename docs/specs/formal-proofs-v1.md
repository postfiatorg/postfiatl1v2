# Formal Proofs Specification v2 (Lean 4)

**Component:** `formal-proofs` (`superstructure/formal-proofs/component.toml`)  
**Layout:** Part I defines the normative v2 verification architecture, rules **V1–V15**, and milestone-gated rollout. Part II records the verified repository baseline and complete package audit.  
**Verified Anchors:** `public/main` at `42cdd44e0` (2026-12-09) and `public/superstructure/manifests` at `09894edd2` (2026-12-09).

---

## Executive Summary

Post Fiat's `formal-proofs` component governs the Lean 4 proof packages, automated CI gates, code-to-model verification pipeline, and plain-language assurance claims attached to protocol components.

A Lean theorem proves a property of a hand-written model, not of production Rust or Solidity code. Repository audits identified four structural gaps:

1. No CI check linked Lean models to running code, allowing 9 of 18 packages' modeled sources to drift on `main` while CI stayed green.
2. Distributed-system models omitted crash-reboot persistence, timed network faults, and cross-module composition.
3. One consensus view-stall fault (Fault 2) remained unbounded, and seven other audited fixes lacked genesis activation preconditions.
4. GitHub branch protection was not enabled on `main` or `superstructure/manifests`.

Part I establishes one normative v2 architecture addressing these gaps across four milestone-gated phases, while Part II records verified repository reality separately:

- **Single-Kernel Rust Refinement & Local EVM Verification (V10–V11):** Combine Tier 1 **Differential Conformance Oracles** and multi-node crash-before-fsync simulation across 11 safety-critical packages with Tier 2 **Code-Level Formal Verification**. For the five core Rust kernels, **Aeneas** translates pure safe Rust directly into Lean 4 so refinement proofs run inside the exact same Lean 4 kernel with zero manual spec-translation gap. For the five Solidity bridge contracts, locally pinned **Halmos** performs bounded symbolic EVM verification against shared canonical Spec-IR vectors with no proprietary cloud prover in the trusted base.
- **Hardened Lean Kernel and Isolated Mathlib CI (V1–V9, V12–V13):** Keep standalone protocol packages zero-dependency while verifying `PFSH02` in a required CI job against a commit-pinned `Mathlib` revision with isolated cache builds and clean-container replay. Ban all 23 metaprogramming and syntax-spoofing tokens, require `linter.* = true` and heartbeat caps (including on `PFSH02`), fingerprint `Prop`-typed definitions and executable-reachable code, run `lean4checker --fresh`, and run pinned `nanoda_lib` export checking on every merge to `main`.
- **Shared Operational Semantics, Composition, and Liveness Targets (Section 4):** Standardize `formal/lean/pf-network-semantics/` for parametric ghost-state erasure (`GhostVST`) and timed Byzantine crash-reboot semantics (`H_rbt`). Compose safety guarantees across NAVCoin solvency, Bridge–Vault supply conservation, and Consensus–Execution (linearizable writes plus finalized-height-certified reads), paired with explicit post-`GST` hop-count liveness targets.
- **Milestone-Gated Rollout and Release Gate (V14–V15, Section 2.2):** Sequence delivery across Phases 0, 1 (Pre-Testnet), 2a (Mainnet Safety Gate), and 2b (Post-Mainnet Assurance Track), enforced before any release tag by `scripts/check-release-gate` against `formal/lean/release-gate.toml`.

---

# Part I — Normative Verification Architecture (v2)

## 1. Scope, Terminology, and Core Design Decisions

### 1.1 Scope Boundary

This specification owns:

- Verification rules **V1–V15**, the checker `scripts/check-lean-formal-proofs`, the release gate `scripts/check-release-gate`, CI workflows, and manifest claim validation in `scripts/check-superstructure`.
- The two-tier code-to-model pipeline (Tier 1 conformance oracles and crash simulation; Tier 2 Aeneas Lean refinement for Rust and Halmos symbolic proofs for Solidity).
- Shared Lean operational semantics, cross-module composition contracts, Trusted Computing Base (TCB) layers, and PR review procedures.

Out of scope (owned by their respective component specifications):

- Protocol design and runtime code of consensus, FastPay, FastSwap, NAVCoin, execution, bridge contracts, and wallet proxy. Where Section 4.3 requires block-one activation of audited fixes and closure of Fault 2, those are **verification preconditions** that owning components (`consensus`, `fastpay`, `navcoin`) must implement before `formal-proofs` certifies genesis safety and liveness.
- Mathematical proof content of PFSH02/PFSH03 (`docs/security/peel-binius-shielded-pq-payments.md`).
- Halo2/Orchard circuit soundness and SP1 zkVM guest soundness (modeled as typed interface boundaries in Section 4.2).

### 1.2 Fixed Terminology

- **Model:** Hand-written Lean 4 definitions and theorems specifying a state machine, arithmetic kernel, or cryptographic security game.
- **Theorem:** A proposition checked by the Lean 4 kernel depending solely on `{propext, Classical.choice, Quot.sound}`.
- **Checked Package:** A directory `formal/lean/<name>/` (or `PFSH02` under V12) holding valid `lakefile.toml`, `lean-toolchain`, `lean-check.toml`, `README.md`, and Lean sources passing all applicable rules in one run.
- **Differential Conformance Oracle:** A CI harness executing a compiled Lean binary (`lake exe`) alongside Rust or Solidity code on identical inputs. It provides bounded conformance testing, not a formal refinement proof.
- **Code-Level Formal Verification:** Machine-checked Lean 4 refinement proofs over Aeneas-translated Rust kernels (unbounded over all inputs, verified inside the Lean 4 kernel) and Halmos symbolic EVM proofs over Solidity contracts (bounded by proved contract array caps).
- **Assured Component (`assured`):** A component in `superstructure/` declaring at least one required assurance method where every required method passes freshness and review checks at `HEAD`, zero open reviews contain a finding with `severity ∈ {"critical", "high"}` and `status == "open"`, and no active release-gate waiver applies. Testnet assurance covers model-level verification; mainnet assurance requires code-level verification (Phase 2a).

### 1.3 Committed Architectural Choices and Rejected Alternatives

| Area | Normative Commitment | Failure Modes Prevented | Rejected Alternative & Rationale |
| --- | --- | --- | --- |
| **Model-to-Code Link** | Tier 1 conformance oracles and crash-fsync simulation across 11 packages (V10); Tier 2 **Aeneas -> Lean 4** refinement for 5 pure Rust kernels and locally pinned **Halmos** for 5 Solidity contracts (V11); blocking `--strict-sources` drift gate (V13). | Silent model drift while CI stays green; split-verifier translation gaps between separate proof assistants; unpinned cloud-prover dependencies. | *Full Lean-to-runtime extraction* — incompatible with EVM Solidity, production Rust PQ crypto, and SP1/Halo2 provers. *Separate Rust/Solidity verifier stack with remote cloud prover (Verus + Certora)* — reintroduces a manual Lean-to-Verus spec gap and puts a proprietary remote prover into the release gate. |
| **Network & Crash Semantics** | Shared zero-dependency `formal/lean/pf-network-semantics/` housing `GhostVST` and timed Byzantine crash-reboot semantics (`clock`, `INPUT`, `T`, `H_rbt`, `BYZANTINE_SEND`). | Validator double-signing after crash-restart; ad-hoc Byzantine rules breaking composition; unsound deduplication under crashes. | *Crash-free models* — miss persistence bugs across restarts. *Generic Verdi `SeqNumVST` under Byzantine crashes* — unsound because volatile tables reset on crash and Byzantine senders equivocate sequence numbers. |
| **Cross-Module Composition** | Formal contracts across NAVCoin reserve–route–mint, Bridge Finality–Vaults, and Consensus–SignerGuard–Execution (linearizable writes plus certified reads). | Mint handlers ignoring proved capacity bounds; vaults releasing funds without checkpoint height binding; overstated RPC read guarantees. | *Siloed micro-models* — leave boundary exploits unverified. *Claiming consensus-linearizable local RPC reads* — false for local-replica RPC nodes. |
| **Liveness & Genesis Preconditions** | Block-one activation (`height = 1`) for Faults 1 and 4–9; Fault 2 closure (no same-view precommit after timeout); post-`GST` progress bounds in Phase 2b. | Chain halt under Fault 1 when a halted chain cannot ratify its own fix; adversarial view-stall griefing under unbounded Fault 2. | *Post-genesis governance activation* — leaves known exploits open after launch. *Unbounded stall tolerance* — incompatible with institutional settlement. |
| **PFSH02 & Mathlib** | Dedicated required CI job (`lean-pfsh02-mathlib`, V12) with commit-pinned `Mathlib`, isolated cache builds, and clean-container `lean4checker` replay (`--fresh` nightly/on-merge). | Silent `sorry` or build rot in core PQ privacy proofs; untrusted `.olean` metaprograms running in the trusted verifier container. | *Global Mathlib ban excluding PFSH02* — conflates dependency count with kernel soundness. *Mathlib in all 18 standalone packages* — inflates CI time and audit surface. |
| **Governance & Phasing** | Four milestone-gated phases (Section 2.2), branch protection, fallback aggregator, `allow = []` lock, unified `CODEOWNERS` over Lean + Tier 1 + Tier 2 harnesses (V14), and `release-gate.toml`. | Single-PR statement-plus-digest weakening; unreviewed harness edits; direct branch pushes; ad-hoc launch waivers. | *Advisory CI* — invalidates the TCB. *Bundling every research proof into one monolithic launch gate* — triggers launch-time bypasses. |

---

## 2. Normative Verification Rules (V1–V15) and Milestone Rollout

Normative v2 rules use identifiers **V1–V15** (distinct from legacy script labels in `scripts/check-lean-formal-proofs`, where script Gates 9, 10, and 12 correspond to V12, V5, and V13). Phase assignments for every rule are defined once in Section 2.2.

### 2.1 Verification Rules Matrix

For each standalone package, the checker validates V1 once globally, loads `lean-check.toml` (V2), and executes V3–V10 and V13 in order. The first failure stops that package while remaining packages continue; any failure exits non-zero.

| Rule | Name | Normative Requirement | Enforcement |
| --- | --- | --- | --- |
| **V1** | **Package Layout** | Every `.lean` file and lakefile under `formal/lean/` lives in `formal/lean/<name>/`, the Mathlib root (`formal/lean/lakefile.toml`, `lake-manifest.json`, `PFSH02.lean`, `PFSH02/`), or `formal/lean/pf-network-semantics/`. No nested lakefiles or loose `.lean` files. | `check_layout`, `discover` |
| **V2** | **Manifest & README Schema** | Every checked package holds `lakefile.toml`, `lean-toolchain`, `lean-check.toml`, and `README.md`. `lean-check.toml` holds non-empty `[theorems]`, `[definitions]`, `[executable_definitions]` (if `executables` non-empty), `[sources]` (64-hex SHA-256 per file), `executables`, `allow = []`, and optional `[[linter_waiver]]`. | `load_manifest`, `check_readme_metadata` |
| **V3** | **Lakefile, Linter, & Heartbeat Caps** | `lakefile.lean` is forbidden. Standalone packages forbid `[[require]]` except local `../pf-network-semantics` (zero external deps). Permitted `leanOptions`: `warningAsError`, `autoImplicit`, `relaxedAutoImplicit`, `maxHeartbeats` (<= 400,000), `maxRecDepth` (<= 2,048), `synthInstance.maxHeartbeats` (<= 40,000), and `linter.*` (value must be `true`). Inline `set_option linter.* false` and `set_option debug.*` are rejected. Per-file waivers use `[[linter_waiver]]` with `{file, linter, reason, reviewer}`. | `check_lakefile`, `check_sources` |
| **V4** | **Pinned Toolchains & Digests** | `lean --version` matches `lean-toolchain` (`leanprover/lean4:v4.20.0`). CI checks SHA-256 pins for Lean (`lean-release.sha256`), `lean4checker` (`lean4checker.sha256`), `nanoda_lib` (`nanoda.sha256`), Charon/Aeneas (`aeneas.sha256`), and Halmos (`halmos.sha256`). Local runs verify Lean and `lean4checker` digests unless `--unsafe-local-tools` is passed (forbidden in CI). | `check_toolchain`, `verify_tool_digests` |
| **V5** | **Source Scan & Zero-Allowlist Lock** | Outside comments and strings, 23 tokens are forbidden: `sorry`, `admit`, `axiom`, `native_decide`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`, `debug.*`, `elab`, `macro`, `macro_rules`, `syntax`, `notation`, `infix`, `infixl`, `infixr`, `prefix`, `postfix`, `run_cmd` (plus `run_elab`/`run_meta`/`run_tac`), `#eval`, `initialize`, `addDecl` (plus `addAndCompile`). Standalone packages import only `Init.*`, `PfNetworkSemantics.*`, and local modules. `allow = []` is permanently locked. All 23 tokens have negative `--self-test` cases. | `check_sources`, `FORBIDDEN`, `self_test` |
| **V6** | **Warning-Free Build** | `lake build --wfail` exits 0 for default targets and every unimported package module built by name. | `check_build` |
| **V7** | **Three-Axiom Audit** | Every theorem and user declaration may depend only on `{propext, Classical.choice, Quot.sound}`. `sorryAx`, `Lean.ofReduceBool`, and user axioms fail. Compiler auxiliaries and `deriving` instances without source positions must trace to a source-positioned ancestor or Lean-internal name; LCNF internal axioms (`lcProof`, `lcUnreachable`, `lcErased`) are forbidden in theorems and user `def`s. | `audit_axioms`, `AUDIT_TEMPLATE` |
| **V8** | **Fresh Kernel Replay & Export Verifier** | CI runs `lean4checker --fresh` on every standalone package per PR (replaying package declarations and `Init`) and on `PFSH02` on merges to `main` and nightly (bounding PR latency over Mathlib). On every merge to `main` and every release tag, CI exports packages via `lean4export` and verifies them with pinned `nanoda_lib`. | `kernel_replay --fresh`, `lean-export-verify` |
| **V9** | **Statement, Definition, & Executable Fingerprints** | `[theorems]` pins canonical SHA-256 digests of every user-written source-positioned non-projection declaration whose kernel type lives in `Prop` (covering `theorem`, `lemma`, and `Prop`-typed `def`). `[definitions]` pins every local declaration (including `deriving` instances) reached by `[theorems]`. `[executable_definitions]` pins `main` and every local declaration reachable from `executables`. | `check_manifest`, `canonThmType`, `canonDecl` |
| **V10** | **Tier 1 Conformance Oracles & Crash Simulation** | Every listed executable exits 0 under `lake exe` using `Init` standard I/O. All 11 safety-critical packages (Section 3.1) run Rust or Foundry differential conformance oracles over deterministic 100%-transition-coverage suites plus seeded >= 10,000-step fuzzing (< 60s/pkg). Multi-node `sim-crash-fsync` checks write-ahead persistence on `consensus-v2`, `validator-signer-guard`, and `crates/state_engine`. | `run_executables`, `lean-differential-oracles`, `sim-crash-fsync` |
| **V11** | **Tier 2 Code Refinement (Aeneas + Halmos)** | Five pure Rust kernels are translated mechanically via pinned **Aeneas** into Lean 4 and proved by refinement inside the Lean 4 kernel against the protocol models (Section 3.2). Five Solidity bridge contracts are verified locally via pinned **Halmos** symbolic EVM tests bound to `formal/spec-ir/`, with forbidden-assumption scans and V14 `CODEOWNERS` review. | `rust-aeneas-lean-refine`, `solidity-halmos-verify` |
| **V12** | **Pinned-Mathlib PFSH02 CI** | The root Mathlib package (`formal/lean/lakefile.toml`, `PFSH02.lean`, `PFSH02/`, manifest `formal/lean/PFSH02/lean-check.toml`) runs in required CI job `lean-pfsh02-mathlib` with `formal/lean/lake-manifest.json` pinned to Mathlib commit `c211948581bde9846a99e32d97a03f0d5307c31e` (`v4.20.0`). Mathlib caches are SHA-256-verified or built from pinned git source in an isolated cache-builder job, with `lean4checker` running in a clean verification container. Enforces V3–V9 and V13 (`import Mathlib.*` allowed; 23 tokens banned; `allow = []`). | `check_pfsh02`, `lean-pfsh02-mathlib` |
| **V13** | **Strict Modeled-Source Drift Gate** | CI runs `scripts/check-lean-formal-proofs --strict-sources`. Any edit to a `[sources]` file fails CI until the model, oracle, fingerprints, and `[sources]` hash update together, or a `CODEOWNERS`-approved `model-proof` review confirms non-behavioral edits and refreshes `[sources]`. | `check_sources_drift --strict-sources`, `lean-source-drift` |
| **V14** | **Branch Protection, `CODEOWNERS`, & Release Gate** | GitHub rulesets on `main` and `superstructure/manifests` require PR-only merges, `Lean verification gate` aggregator (Section 2.3), `Component manifests are well formed`, and `CODEOWNERS` approval on `formal/lean/**`, checker/workflow scripts, `formal/spec-ir/**`, Tier 1 oracle/`α` harnesses, and Tier 2 Aeneas/Halmos files, with the four-point checklist (Section 6.2). Release workflow `.github/workflows/release-gate.yml` runs `scripts/check-release-gate` against `formal/lean/release-gate.toml`. | GitHub rulesets, `.github/CODEOWNERS`, `scripts/check-release-gate` |
| **V15** | **Superstructure Manifest Integrity** | `scripts/check-superstructure` verifies `[[proofs]]` paths, mutual exclusion with `proof_not_applicable`, pinned-theorem existence for `rules_out` and `found` (blocking positive claims on unchecked packages), and `checked_by` in `{tests, nobody}` for `not_covered`. `test-check-superstructure.py` tests attachment and claim errors negatively. Core components require a passed, non-stale `model-proof` review (and zero active waivers) to claim `assured`. | `scripts/check-superstructure`, `scripts/test-check-superstructure.py` |

### 2.2 Milestone-Gated Rollout, Sizing, and `release-gate.toml`

This table is the single authoritative phase mapping for V1–V15. Scope is sized honestly across four milestones so mainnet safety gates remain achievable without ad-hoc waivers:

| Phase | Milestone, Sizing, & Owners | Rules & Deliverables Activated | Machine-Checked Exit Gate |
| --- | --- | --- | --- |
| **Phase 0: Governance Floor** | Immediate prerequisite (~2 weeks, 1 Verification Lead) | Unify 14 packages + manifests onto `main`; enable branch protection and fallback aggregator (V14); run compatibility dry-run and activate `linter.* = true` + heartbeat caps (V3), 23-token scan + full self-tests (V5), manifest negative tests (V15), and `--strict-sources` on synced packages (V13); add blog errata banners. | Branch protection active on `main` and `superstructure/manifests`; all 19 existing packages green in required CI; 23/23 token self-tests passing. |
| **Phase 1: Pre-Testnet Gate** | Gates testnet tags (~1–2 months, 2 Formal Methods + 2 Protocol Engineers) | Activate `lean4checker --fresh` + pinned `nanoda_lib` (V4, V8), clean-container `PFSH02` (V12), `Prop`-`def` + `[executable_definitions]` + `deriving` audits (V2, V7, V9), `--strict-sources` on all 19 existing packages (V13), and `scripts/check-release-gate` (V14); ship 5 core Tier 1 oracles (V10); land Fault 2 closure and height-1 activation preconditions; model `crates/state_engine` and root-key custody (Section 4.4); publish core model-level `model-proof` reviews. | `scripts/check-release-gate --target testnet` exits 0 against `formal/lean/release-gate.toml`. |
| **Phase 2a: Mainnet Safety Gate** | Gates mainnet genesis (~2–3 quarters, 4–6 Engineers across 3 tracks: Rust Aeneas, Solidity Halmos, Lean Semantics/Composition) | Ship `formal/lean/pf-network-semantics/` (20th directory) with `GhostVST`, `H_rbt` crash-reboot safety proofs for `consensus-v2` and `validator-signer-guard`, and multi-step trace upgrades (Sections 4.1, 4.4); ship Tier 2 Aeneas -> Lean 4 refinement proofs (5 Rust kernels) and Halmos symbolic proofs (5 Solidity contracts) with pinned tools and Spec-IR (V4, V11); ship remaining 6 Tier 1 boundary oracles + `sim-crash-fsync` (V10); ship NAVCoin solvency and Bridge–Vault supply-conservation compositions (Section 4.2); activate V13 across all 20 directories. | `scripts/check-release-gate --target mainnet` exits 0 against `formal/lean/release-gate.toml` with zero waivers on `non_waivable` gates. |
| **Phase 2b: Post-Mainnet Track** | Quarterly upgrades post-mainnet (dedicated Formal Methods Team) | Ship Consensus–SignerGuard–Execution write linearizability and certified-read proofs (Section 4.2); ship timed `WorldStep` liveness proofs for `consensus-v2`, `fastpay-v3`, and `fastswap-model` (Section 4.3); ship authenticated durable deduplication matched in code; formalize validator-set epoch rotation and outbox compaction. | Incremental promotion of each completed theorem into required CI and `[post_mainnet]` entries. |

**Retroactive Compatibility & Waiver Posture:** Before turning on V3 heartbeat caps and the 7 newly banned macro/notation tokens (`macro_rules`, `notation`, `infix`, `infixl`, `infixr`, `prefix`, `postfix`, expanding 16 baseline tokens to 23) in Phase 0, the Verification Lead runs `scripts/check-lean-formal-proofs --dry-run-v2` across all 19 existing packages and remediates or narrowly waives (`[[linter_waiver]]`) any legacy hit. In `release-gate.toml`, core safety gates are strictly `non_waivable`; only entries declared under `waivable_helpers` may receive an emergency waiver, and any active waiver automatically revokes `assured` status on the affected component in `scripts/check-superstructure`.

**`formal/lean/release-gate.toml` Schema & Merge/Waiver Semantics:**
- **`extends` semantics:** Array fields (`required_phases`, `non_waivable_ci_jobs`, `waivable_helpers`, `required_assured_components`, `required_compositions`) are set-unioned with the parent target; scalar fields override the parent.
- **Waiver enforcement:** `scripts/check-release-gate` rejects any waiver targeting a `non_waivable` gate or composition. For eligible `waivable_helpers` entries, each `[[waivers]]` table must specify `{gate, reason, compensating_control, expires_block_height, approvers}` and fails unless (a) at least 2 distinct `approvers` appear in `.github/SECURITY_COUNCIL` and signed the waiver commit, (b) `compensating_control` is non-empty, (c) `current_chain_height < expires_block_height`, and (d) `scripts/check-superstructure` marks the affected component non-`assured` until cleared.

```toml
schema_version = 1

[testnet]
required_phases = ["phase_0", "phase_1"]
non_waivable_ci_jobs = [
  "Lean verification gate",
  "PFSH02 Mathlib proofs build and are axiom-clean",
  "Lean export verification (nanoda_lib)",
  "Lean differential conformance oracles (core-5)",
  "Component manifests are well formed",
]
waivable_helpers = []
required_assured_components = ["consensus", "fastpay", "navcoin", "bridge-core", "execution-and-state"]

[mainnet]
extends = "testnet"
required_phases = ["phase_2a"]
non_waivable_ci_jobs = [
  "Lean differential conformance oracles (all-11)",
  "Multi-node crash-before-fsync simulation",
  "Rust Aeneas-to-Lean refinement verification",
  "Solidity Halmos symbolic verification",
  "Consensus and signer-guard H_rbt crash-reboot safety",
]
required_compositions = ["navcoin_solvency", "bridge_vault_supply_conservation"]
waivable_helpers = ["non_critical_ffi_helpers"]

waivers = []
```

### 2.3 Path-Filter Fallback Aggregator

GitHub path filters skip non-matching workflows and truncate diffs past GitHub's 300-file path-filter limit (and 3,000-file PR display limit). Under V14, `.github/workflows/lean-formal-verification.yml` exposes one always-on required status check (`Lean verification gate`):

1. Compute `git diff --name-only <base>...HEAD` locally against `formal/lean/**`, `formal/spec-ir/**`, `scripts/check-lean-formal-proofs`, workflow files, Tier 1/Tier 2 harness paths, and the union of all `[sources]` paths.
2. If any matching path changed, require all active phase jobs to pass.
3. Otherwise, run `--strict-sources` (< 5 seconds) and pass cleanly.

---

## 3. Two-Tier Implementation Verification Architecture

### 3.1 Tier 1: Differential Conformance Oracles and Crash Simulation (V10)

Tier 1 runs in CI across **11 safety-critical packages** (the 9 modules in Section 4.2's compositions plus `fastpay-v3` and `fastswap-model`):

1. **Pure Step Interface, `Init`-Only Oracle I/O, & Projection (`α`) Audit:** Production Rust crates expose a pure deterministic transition function `step_impl(σ, cmd)` separated from async networking and disk I/O. Compiled Lean `--oracle` executables parse line-oriented traces over stdin/stdout using Lean 4's `Init` library (`IO.getStdin`, `IO.getStdout`, `String`) with zero external dependencies (matching the existing `--differential` harness in `formal/lean/navcoin-vault/Main.lean`). Every serializer `α(σ)` and command mapper `β(cmd)` has an automated round-trip field-completeness test verifying no security-relevant concrete field is dropped.
2. **Deterministic 100%-Coverage Corpus + Compact Kernel-Checked Witnesses:** Each oracle maintains a deterministic corpus covering **100% of modeled transition kinds and semantic error variants** so CI never flakes on random walks. Canonical fault-witness traces (Section 9) stay compact (<= 20 steps per witness, well inside V3's 400,000-heartbeat cap) and are proved via kernel `decide`/`rfl` theorems in Lean (TCB Layer 1); CI checks that both `lake exe` and `step_impl` match those kernel-verified vectors bit-for-bit.
3. **Seeded Randomized Fuzzing & Performance Budget:** Each oracle runs >= 10,000 seeded randomized transition steps with failure-seed replay, threading state linearly in `--oracle` loops so Lean 4's Functional But In-Place (FBIP) runtime meets a **< 60-second CI wall-clock budget per package**.
4. **Three-Class Arithmetic Width Mapping:** Where Lean uses unbounded `Nat` and Rust/Solidity use fixed-width integers (`u64`/`u128`/`uint256`), every arithmetic step falls in one of three explicit classes: exact match, checked intermediate overflow in code with Lean intermediate exceeding intermediate width, or checked result-width overflow in code with Lean result exceeding result width.
5. **Multi-Node Crash-Before-Fsync Simulation (`sim-crash-fsync`):** A seeded multi-node deterministic simulator intercepts real storage and network shims for `consensus-v2`, `validator-signer-guard`, and `crates/state_engine`, injecting `CRASH`, `REBOOT`, `DROP`, `DUPLICATE`, and crash-between-`fsync`-and-`send` schedules to assert strict write-ahead `fsync`-before-send ordering.

| Tier 1 Scope | Packages (11 Total) | Harness Locations |
| --- | --- | --- |
| **Core Protocol (5)** | `consensus-v2`, `fastpay-v3`, `navcoin-vault` (un-ignored arithmetic + full route/mint/reserve transitions), `execution-ledger` (against `crates/state_engine`), `bridge-finality` (Foundry FFI against deployed V2 + B24 contracts) | `crates/ordering_fast/tests/lean_consensus_v2_oracle.rs`, `crates/execution/tests/lean_{fastpay_v3,navcoin,execution_ledger}_oracle.rs`, `crates/ethereum-contracts/test/LeanBridgeFinalityOracle.t.sol` |
| **Boundary Modules (6)** | `validator-signer-guard`, `navcoin-reserve-proofs`, `fastswap-model`, `pft-lock`, `pfusdc-vault`, `weth-vault` | Paired Rust `cargo test` harnesses (`lean_*_oracle.rs`) and Foundry FFI suites (`Lean{PftLock,PfUsdcVault,WethVault}Oracle.t.sol`) |

### 3.2 Tier 2: Single-Kernel Aeneas Refinement (Rust) & Local Halmos Verification (Solidity) (V11)

- **Rust Production Kernels — Aeneas -> Lean 4 Refinement (`rust-aeneas-lean-refine`):** Rather than maintaining a second proof assistant with hand-translated Rust specifications, pure safe-Rust transition kernels are extracted from Rust MIR via pinned `charon` and translated into pure functional Lean 4 via pinned `aeneas` (`aeneas.sha256`). Refinement theorems (`refines_rust_to_model`) are then proved **inside the exact same Lean 4.20.0 kernel** (subject to V5–V9, `lean4checker --fresh`, and `nanoda_lib`) for five kernels: (1) `consensus_v2` vote validation, quorum intersection, and `highestTimeoutQcFixed`; (2) `validator_signer_guard` non-equivocation and cross-phase monotonicity; (3) `navcoin_vault` floor, capacity ceiling, rounding, and mint-handler backing enforcement; (4) `owned_transfer_recovery` fixed recovery decision rules; and (5) `crates/state_engine` deterministic block-apply and balance-conservation kernel. This eliminates the manual Lean-to-Rust spec-translation seam while isolating Aeneas/Charon translation in TCB Layer 2.
- **Solidity Bridge Contracts — Local Pinned Halmos (`solidity-halmos-verify`):** Because Solidity/EVM cannot be extracted via Aeneas, five EVM contracts (`VerifierV2`, B24 replacement verifier under `ops/b24-replacement/contracts`, `PFTLockV1`, `ERC20BridgeVaultV2`, `WETHBridgeVaultL1`) are verified locally in CI using open-source, SHA-256-pinned **Halmos** (`halmos.sha256`, zero proprietary cloud prover). Every Halmos loop bound (`--loop`) must equal or exceed an explicit contract array cap proved in the contract, and CI scans Halmos suites to forbid `vm.assume(false)` or vacuous assertions.

**Shared Spec-IR Manifest (`formal/spec-ir/<pkg>.toml`):** For cross-runtime Solidity/Rust constants, error codes, invariant expressions, and compact golden fault-witness vectors, one TOML manifest feeds Lean `decide`/`rfl` witnesses, Tier 1 oracles, and Halmos symbolic test assertions, governed under V14 `CODEOWNERS`:

```toml
package = "navcoin-vault"
spec_version = 1

[constants]
unit_scale = 1000000000000000000
par_bps = 10000

[error_codes]
route_paused = "pftl_uniswap_route_paused"
insufficient_backing = "navcoin_backing_invariant_violated"

[invariants]
backing_preserved = "assets * unit_scale >= supply * nav_floor"

[[golden_vectors]]
id = "fault8_exact_room_one_atom"
op = "capacity_ceil"
args = [100000000, 999999999999999999, 100000000, 1000000000000000000]
expected = ["ok", 100000000, 0, 0]
```

### 3.3 Public Claims Parity Rule

External posts and documentation may claim oracle or code-verification coverage only for suites merged on `main` and passing in required CI. The six discrepancies in the 2026-11-30 posts (Section 10.1) require an explicit errata banner.

---

## 4. Operational Semantics, Composition, Liveness, and Trace Discipline

### 4.1 Shared Operational Library (`formal/lean/pf-network-semantics/`)

`formal/lean/pf-network-semantics/` (the 20th directory under `formal/lean/`) provides two reusable zero-dependency Lean modules:

**1. Parametric Ghost-State Transformer (`GhostVST.lean`):** Separates model-only accounting fields (`locked` balances in `dex-orderbook`, `burned` totals in `execution-ledger`, ghost-ledger identity in `pfusdc-vault`) from concrete transition functions so concrete handlers cannot read ghost state by construction:

```lean
structure GhostSystem (S G Cmd Out Pkt : Type) where
  concreteStep : S -> Cmd -> (S × List Out × List Pkt)
  ghostUpdate  : S -> G -> Cmd -> G

def GhostSystem.step (sys : GhostSystem S G Cmd Out Pkt) (st : S × G) (c : Cmd) :
    (S × G) × List Out × List Pkt :=
  let (s', outs, pkts) := sys.concreteStep st.1 c
  ((s', sys.ghostUpdate st.1 st.2 c), outs, pkts)
```

Because `concreteStep` takes only `S` and `Cmd`, projection `((s', _), outs, pkts) ↦ (s', outs, pkts)` is independent of `G` by construction across every wrapped package, preventing any future transition edit from reading ghost state.

**2. Timed Byzantine Crash-Reboot Semantics (`TimedNetwork.lean`):** Defines one canonical world state `(clock : Nat, nodes : NodeId -> NodeRuntime V D, net : List (TimedPacket Msg), B : NodeId -> Prop, T : List IOEvent)` with `|B| <= f`, where `TimedPacket` carries `(src, dst, payload, sent_at, deliver_by : Option Nat)` with `deliver_by = some (sent_at + Δ)` iff `sent_at >= GST` and `src, dst ∉ B` (and `none` otherwise). Its nine small-step transitions are:

| Rule | Precondition | State Effect |
| --- | --- | --- |
| `INPUT` | `¬(nodes i).crashed` | Applies client input to `(V, D)`, appends `IOEvent` to `T`, emits packets into `net`. |
| `DELIVER` | `¬(nodes p.dst).crashed`, `p ∈ net` | Removes `p`, runs handler on `(V, D)`, appends outputs to `T`, emits packets into `net`. |
| `DUPLICATE` | `p ∈ net` | Inserts a copy of `p` into `net`. |
| `DROP` | `p ∈ net`, `p.deliver_by = none` | Removes `p` from `net` (permitted only pre-`GST` or for faulty endpoints). |
| `TIMEOUT` | `¬(nodes i).crashed` | Fires local timer at `clock`, updates `(V, D)`, emits packets into `net`. |
| `TICK` | `∀ p ∈ net, ¬(nodes p.dst).crashed -> p.deliver_by ≠ some clock` | Advances `clock := clock + 1` without deadlocking on crashed destinations. |
| `BYZANTINE_SEND` | `B i` | Injects arbitrary packet signed by `i` with `deliver_by := none`. |
| `CRASH` | `¬(nodes i).crashed` | Resets `volatile` on `i`, preserves `durable.fsynced`, sets `crashed := true`. |
| `REBOOT` | `(nodes i).crashed` | Sets `(volatile, durable) := H_rbt durable.fsynced`, sets `crashed := false`. |

Key design rules:
- **Direct Byzantine Crash-Reboot Proofs:** Verdi's crash-free `SeqNum` transformer is unsound under crashes and Byzantine senders. Therefore, `consensus-v2` (persisting `locked_qc`, `highest_voted_round`, and last signed prepare/precommit/timeout via `H_rbt`) and `validator-signer-guard` (persisting the <= 512-entry family table, min-height floor, and poison bit with cross-phase checks) prove safety directly under these rules. `TimedNetwork` models atomic handler+persist steps; physical `fsync`-before-send ordering is verified at runtime by `sim-crash-fsync` (V10). Higher-level protocols needing deduplication (`fastswap-model`, `wallet-proxy-safety`) must use authenticated, crash-persisted, epoch-bounded deduplication keyed on `(src, epoch, seqnum, payload_hash)` stored in `DurableState` and mirrored 1-to-1 in code.
- **Epoch Rotation & Compaction Transparency:** Validator-set epoch rotation (`validator registry height transitions`) and outbox compaction (`wallet-proxy-safety` 7-day / 1,024-record retention) remain explicitly flagged under `not_covered` in `component.toml` until formalized in Phase 2b.

### 4.2 Cross-Module Compositional Contracts

1. **NAVCoin Reserve–Route–Mint Solvency (`navcoin-vault` + `navcoin-reserve-proofs`):** Compose `SourceLedger` directly into the route state machine so source redemptions debit route supply and source principal atomically, and require every modeled mint entrypoint (`subscribe`, `issue`, `b23Credit`) to invoke `computeBackingCapacityCeilWithUnitScale` and enforce post-mint backing as a guard. Proves **End-to-End Solvency Conservation** across all reachable traces.
2. **Bridge Finality–Vault Supply Conservation (`bridge-finality` + `pft-lock` + `pfusdc-vault` + `weth-vault` + `navcoin-reserve-proofs`):** Replace unconstrained `proofOk : Bool` in the three vaults and unconstrained `depositProofOk` in `bridge-finality` with a shared typed receipt contract bound to `bridge-finality`'s V2/B24 verifier state (including parent-height and authority binding):

```lean
structure VerifiedReceipt where
  chainId          : Nat
  checkpointHeight : Nat
  committeeHash    : Bytes32
  receiptId        : Bytes32
  proofNullifier   : Bytes32
  amount           : Nat
  recipient        : Bytes32
  parentBound      : Bool
```

   Proves **Cross-Chain Supply Conservation** across L1, Ethereum, and Solana traces.
3. **Consensus–SignerGuard–Execution Write Linearizability & Certified Reads (`consensus-v2` + `validator-signer-guard` + `execution-ledger`):** Discharge `consensus-v2`'s `HonestStep` non-equivocation hypotheses from `validator-signer-guard`'s durable `guard_no_double_sign_reachable`, and compose finalized block commits with `execution-ledger` over external `ClientRequest`/`ClientResponse` traces `T`:
   - *Writes:* Full Herlihy-Wing linearizability (sequential validity, no commit response before finalized block apply, real-time ordering across honest replicas).
   - *Read-Only RPC Queries:* Explicitly separated from writes to match local-replica L1 RPC nodes—proving **finalized-height-certified monotonic reads** (every RPC read response is certified against a finalized checkpoint height `h` and monotonically non-decreasing per client session).

### 4.3 Liveness Verification Preconditions and Post-`GST` Progress Targets

1. **Genesis Activation Precondition:** Owning components (`consensus`, `fastpay`, `navcoin`) must activate Faults 1 and 4–9 at **block one (`height = 1`) from genesis** (including the `navcoin` genesis-config change removing the governance-amendment requirement).
2. **Fault 2 Closure Precondition:** `consensus` must prohibit emitting a same-view precommit after a local view timeout (closing Issue #375); `consensus-v2` verifies `bug2_timeout_then_precommit_stalls_next_view` is eliminated.
3. **Target Post-`GST` Progress Bounds (Phase 2b Proof Obligations):** Under `TimedNetwork` (`n >= 3f + 1`, `|B| <= f`, weak fairness of `DELIVER`/`TIMEOUT`/`TICK`, and assuming honest nodes remain up after `GST`), pre-`GST` drops delay progress without violating safety; once `clock >= GST`, `DROP` is disabled for honest-to-honest traffic (`deliver_by = some (sent_at + Δ)`) and timeout-driven retransmission restarts view synchronization. Phase 2b targets three formal hop-count progress theorems:
   - **`consensus-v2` (`4Δ` after honest leader enters view):** Rotating leaders reach an honest leader within at most `f + 1` view changes after `GST`; from that view's start, four sequential message hops (propose, prepare QC, precommit QC, commit) target a `4Δ` commit bound.
   - **`fastpay-v3` (`2Δ` happy path; `T_reveal + 2Δ` recovery):** An uncontended transfer takes two hops (`2Δ`); after `expiry_height`, recovery targets completion within the reveal window plus two hops (`T_reveal + 2Δ`).
   - **`fastswap-model` (`3Δ` happy path; `T_swap_expiry + 2Δ` abort):** Confirmed swaps target `3Δ`; stalled swaps fire the expiry timer at `T_swap_expiry`, followed by two hops to certify safe abort (`T_swap_expiry + 2Δ`).

### 4.4 Multi-Step Trace Invariants and Core New-Chain Coverage

- **Multi-Step Traces:** Immediate-post-state-only theorems for replay and conservation in `execution-ledger` (`transfer_rejects_replay`, `fee_claim_no_replay_with_original_code`), `dex-orderbook` (`cancelOffer_conserves_funds_and_blocks_reuse`), and `bridge-finality` (checkpoint-height preservation) are upgraded to inductive multi-step `ReachableTrace` proofs. Stateful boundary modules (`execution-ledger`, `navcoin-vault`, `bridge-finality`, `dex-orderbook`, and the three bridge vaults) expose external I/O trace specifications paired with `trace_state_agreement` so storage refactors preserve external specs.
- **New-Chain Core Coverage:** `crates/state_engine` is modeled against `execution-ledger`'s trace interpreter and refined via Aeneas; `consensus-v2` and `fastswap-model` cover `ML-DSA-87` compact vote sets, fallback hash-based keys, and governed scheme switching; `crypto-provider`, `execution-ledger`, and `fastpay-v3` cover `SLH-DSA-SHA2-256s` root keys, replaceable `ML-DSA-87` everyday keys, opt-in spending guards (Option D authority model), and all 59 active signing domain labels.

---

## 5. Trusted Computing Base (TCB) and Defense-in-Depth

### 5.1 Three Explicit TCB Layers

| TCB Layer | Trusted Components | What Relies on This Layer | Mitigations |
| --- | --- | --- | --- |
| **1. Proof Kernel TCB** | Lean 4.20.0 kernel, `Init`, pinned `lean4checker`, pinned `nanoda_lib`, `scripts/check-lean-formal-proofs`, clean CI verifier container, human statement review. | Mathematical soundness of every checked Lean theorem (including Aeneas Rust refinement proofs). | SHA-256 pins (V4), `lean4checker --fresh` + `nanoda_lib` on every merge to `main` (V8), `native_decide` banned, isolated Mathlib cache container (V12), 23-token syntax ban (V5). |
| **2. Implementation-Link TCB** | Lean proof-erasure/C codegen, `α` projection, Charon/Aeneas Rust-to-Lean translator (`aeneas.sha256`), local Halmos SMT verifier (`halmos.sha256`), Spec-IR manifest. | Tier 1 fuzzing fidelity (V10) and Tier 2 Rust extraction / Solidity symbolic proofs (V11). | Isolated from Layer 1; compact golden fault witnesses proved by Lean kernel `decide`/`rfl`; `[executable_definitions]` fingerprinted (V9); `α` round-trip tests; zero remote cloud provers; Halmos assumption scans and `CODEOWNERS` review (V14). |
| **3. Network & Storage Shim TCB** | Unverified Rust OS syscalls, TCP/TLS/libp2p wire framing, kernel `fsync`, EVM execution runtime, SP1 zkVM guest soundness outside `VerifiedReceipt`. | Mapping physical packets, clocks, and disk writes onto `TimedNetwork` (`H_rbt`) and `VerifiedReceipt`. | Bounded per package; write-ahead `fsync`-before-send checked by multi-node `sim-crash-fsync` (Section 3.1); wire framing checked in `network-framing`. |

### 5.2 Defense-in-Depth Fixtures and Mathlib Canonicalization

- **Environment-Hacking Fixture (`SNEAKY_MODULE`, live in `--self-test`):** Uses `elab` and split strings (`debug.skipKernelTC`) to inject `theorem bad : False := True.intro`. Today, V5 rejects it on `import Lean`, `elab`, and `addDecl`; with V5 off, V7 rejects `bad` lacking a source position; with V5, V7, and V9 off, `lean4checker` (upgraded to `--fresh` in Phase 1) rejects it with `(kernel) declaration type mismatch`.
- **Fingerprint Fixture (`FP_FIXTURE_MODULE`, live in `--self-test`):** Against `model_safe (s : ModelState) (h : s.limit = 0) : hop1 s = 1`, V9 today rejects conclusion weakening (`: True := trivial`), vacuous hypotheses (`_h : False`), mutations after `U+2028`, direct `hop1` edits, `ModelState.tag` edits, and 2-hop `hop2` edits, while permitting binder alpha-renaming and proof refactoring. Phase 1 V9 extends this fixture with negative tests for `Prop`-typed `def` edits and `Main.lean`-reachable edits (`[executable_definitions]`).
- **Mathlib Typeclass Canonicalization (`PFSH02`, live on `public/main`):** `AUDIT_TEMPLATE` hashes kernel-elaborated `Expr` terms with binder names and metadata stripped and universe levels numbered positionally. Synthesized Mathlib typeclass instances appear explicitly in kernel `Expr`, so replacing a metric or norm instance changes the digest; Mathlib is pinned by commit in `formal/lean/lake-manifest.json` and upgraded only via Section 6.1.

---

## 6. Operational Procedures and Verification Commands

### 6.1 Adding a Package and Upgrading Toolchains

**Add a Checked Package:**
1. Create `formal/lean/<name>/` with `lakefile.toml` (V3), `lean-toolchain` (`leanprover/lean4:v4.20.0`), Lean sources, `Main.lean` (`--oracle` for Tier 1 packages), and `README.md`.
2. Run `lake build --wfail`.
3. Generate `[theorems]`, `[definitions]`, `[executable_definitions]`, and `[sources]` via `scripts/check-lean-formal-proofs --print-theorems` and `--print-sources`, saving to `lean-check.toml` with `allow = []` and `executables = [...]`.
4. Add any paired Tier 1 oracle / Tier 2 Aeneas or Halmos harness, Spec-IR manifest, and `[[proofs]]` entry in `superstructure/<component>/component.toml`.
5. Run `scripts/check-lean-formal-proofs --strict-sources`, `--self-test`, and `scripts/check-superstructure`.

**Upgrade Lean 4, Mathlib, Aeneas, or Halmos:**
1. Update `lean-toolchain` across all packages and root, `LEAN_VERSION` in workflows, and SHA-256 pin files (`lean-release.sha256`, `lean4checker.sha256`, `nanoda.sha256`, `aeneas.sha256`, `halmos.sha256`).
2. For Mathlib, update root `lakefile.toml` and pin the matching commit in `formal/lean/lake-manifest.json`.
3. Rebuild all packages + `PFSH02`, refresh moved fingerprints preserving `executables` and `allow = []`, run all Tier 1 and Tier 2 suites, and submit one `CODEOWNERS`-reviewed PR.

### 6.2 Mandatory Four-Point PR Review Checklist (V14)

Every PR modifying a theorem statement, pinned digest, `[sources]` hash, `[[linter_waiver]]`, Spec-IR manifest, Tier 1 oracle/`α` harness, or Tier 2 Aeneas/Halmos file requires `CODEOWNERS` sign-off attesting four checks:

1. **Non-Weakening:** No conclusion was weakened and no unmeetable precondition or `vm.assume(false)` was added.
2. **Assumption Reality:** Every remaining assumption matches deployed protocol behavior and TCB Layer 3 boundaries.
3. **Non-Vacuity Witness:** Every newly added or modified general theorem carries a machine-checked concrete witness showing its hypotheses are simultaneously satisfiable (the 670 baseline theorems are audited incrementally under Phase 1).
4. **Implementation Parity:** Updated `[sources]` files match Lean model semantics and pass active Tier 1 and Tier 2 checks with no unexplained overflow or error-class remappings.

### 6.3 Reproducible Verification Commands (Live Today vs. Target)

Run from the repository root with Lean 4.20.0 and pinned `lean4checker` on `PATH` (or `LEAN4CHECKER` set):

```bash
# Live today (both branches): check every standalone package
scripts/check-lean-formal-proofs

# Live today (public/main): check Mathlib-backed PFSH02 suite
scripts/check-lean-formal-proofs --pfsh02

# Live today (public/main): strict modeled-source drift check
scripts/check-lean-formal-proofs --strict-sources

# Live today (both branches): checker negative self-test suite
scripts/check-lean-formal-proofs --self-test

# Live today (both branches): print canonical fingerprints for a package
scripts/check-lean-formal-proofs --print-theorems formal/lean/dex-orderbook

# Live today (superstructure/manifests): verify component manifests and tests
scripts/check-superstructure
python3 scripts/test-check-superstructure.py

# Live today (superstructure/manifests; un-ignored in Phase 1): NAVCoin arithmetic test
cargo test -p postfiat-execution --lib rust_and_lean_agree -- --ignored --nocapture

# Live today: inspect branch protection (returns 404/unprotected until Phase 0 enables V14)
gh api repos/postfiatorg/postfiatl1v2/branches/main/protection

# Target (Phase 1+): evaluate release-gate manifest before cutting testnet/mainnet tags
scripts/check-release-gate --target testnet
```

---

# Part II — Verified Repository Baseline & Complete Package Audit

This part records verified repository reality as of 2026-12-09 at `public/main` (`42cdd44e0`) and `public/superstructure/manifests` (`09894edd2`).

## 7. As-Built Repository Baseline vs. Normative v2 Target

Five Lean PRs landed on `public/main` on 2026-12-08 (`#620`, `#624`, `#625`, `#626`, `#627`) and are not yet merged into `public/superstructure/manifests`, while 14 standalone packages and `scripts/check-superstructure` remain on `public/superstructure/manifests` pending PR #429.

### 7.1 Branch Divergence Summary

| Dimension | `public/main` (`42cdd44e0`) | `public/superstructure/manifests` (`09894edd2`) | v2 Target (Part I) |
| --- | --- | --- | --- |
| **Standalone Packages** | 4 (`bridge-finality`, `consensus-v2`, `fastpay-v3`, `navcoin-vault`): 39 files, 512 theorems, 1,675 defs (post-#624–#627). | 18 packages: 88 files, 670 theorems, 1,810 defs (pre-#624–#627). | 18 standalone + `PFSH02` + `pf-network-semantics` (20 directories) unified on `main`. |
| **PFSH02 (Mathlib)** | Live in CI (PR #620 script Gate 9): `--pfsh02` pins `lake-manifest.json` (`c211948581...`), audits axioms, runs `lean4checker`, pins 112 thms / 122 defs. | Excluded by `EXCLUDED`; no CI build or `lean-check.toml`. | Required branch-protected check (V12) with clean-container replay and V3 enforcement. |
| **Allowlist & Drift Gate** | PR #620 script Gate 10 locks `allow = []`; Gate 12 pins 35 `[sources]` hashes, but CI runs warn-only `--check-sources`. | Neither script gate present. | Blocking `--strict-sources` (V13) + permanent `allow = []` + 23-token scan (V5). |
| **Implementation Link (V10–V11)** | Zero differential oracles and zero code-refinement proofs; all 4 executables test models against themselves. | One `#[ignore]`d NAVCoin arithmetic Rust–Lean test (16,075 cases); not run in CI. | Tier 1 conformance oracles (11 pkgs) + crash-fsync sim; Tier 2 Aeneas Lean refinement + Halmos EVM proofs. |
| **Branch Protection & `CODEOWNERS`** | `CODEOWNERS` expanded in PR #620; GitHub branch protection still not enforced. | No branch protection; direct commit `3f241f392` altered `navcoin-vault/README.md` without a PR. | Enforced rulesets, PR-only merges, fallback aggregator, unified `CODEOWNERS` (V14). |
| **Semantics, Composition, Liveness, Replay** | Unbuilt: `linter.*` values unchecked, no `--fresh`, no `nanoda_lib`, executable defs unpinned, Fault 2 unfixed, no `H_rbt`/composition/liveness, `crates/state_engine` unmodeled. | Same gaps, plus missing PRs #624–#627 Option D / compact-vote proofs. | Delivered across Phases 0, 1, 2a, and 2b via `release-gate.toml`. |

### 7.2 Current-State Limits (Active Until Corresponding Phases Complete)

- **Code-to-Model Gap:** Until V10–V11 and `--strict-sources` run in required CI, a green Lean run checks only the model. Prior to PRs #624–#627, 9 of 18 packages' modeled sources changed on `main` after their model base commits (`crypto-provider`: #481/#514/#515/#528; `wallet-proxy-safety`: #441/#482/#497/#505; `consensus-v2`: #367/#371/#547; `execution-ledger`: #481/#517; `bridge-finality`: #368/#530; `fastpay-v3`: #366/#365; `navcoin-reserve-proofs`: #530/#547; `navcoin-vault`: #368; `validator-signer-guard`: #547). Separately, PR #554 introduced `crates/state_engine`, which has no Lean model yet.
- **Advisory CI & Unprotected Branches:** Until GitHub rulesets (V14) are enabled on `main` and `superstructure/manifests`, checks are not merge-blocking and one PR can alter a statement and digest without required `CODEOWNERS` review.
- **Dated Devnet Records:** Repository observations of `postfiat-wan-devnet-2` (2026-11-30 height 2059; 2026-12-02 height 2255) identified release `v0.5.0-devnet2` (`9f04bf2a2`, 2026-11-28), which contains PFSH02 sources (PFSH03 activated at height 1910 per the 2026-11-27 network record, following the 2026-11-25 local build handoff `docs/status/handoff-2026-11-25.md:92`) and predates PRs #366–#368, the checker, and all 18 checked packages. Later deployments remain unverified in this static audit.
- **Manifest Green vs. Assured Status:** On `superstructure/manifests`, default `scripts/check-superstructure` exits 0 with 0 errors, 49 gaps, and 0 of 27 components `assured` (`--strict` exits 1). Manifest checks validate theorem names only, not semantic prose accuracy.
- **Unreplayed `Init`, Local Tool Trust, and Self-Test Gaps:** Currently `lean4checker` omits `--fresh` (trusting `Init` via the Lean tarball hash), local runs skip binary digest verification, 7 of the 16 baseline forbidden tokens lack dedicated scan self-test cases (`syntax`, `run_cmd`, `initialize` appear in no case), and PRs #513 (append-only FastPay fence history) and #534 (one FastPay recovery trace test) ended `action_required` without CI results.

---

## 8. Package Inventory and Proof Coverage Matrix

All 19 existing packages remain in scope, joined by `formal/lean/pf-network-semantics/` (20 directories total). Counts reconcile both branches: `manifests` columns reflect `09894edd2` (CI run `47577907515`); `public/main` reflects `42cdd44e0` (post-PRs #620/#624–#627). "Attached to" shows `component` (`rules_out` / `found` / `not_covered`).

| Package | `public/main` (`42cdd44e0`: files/thms/defs/sources) | `manifests` (`09894edd2`: files/thms/defs) | Executable | Attached to (manifest claims) |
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
| **Existing Total (19)** | **5 checked: 49 / 624 / 1,797 / 35** | **18 checked + 1 skipped: 98 files** | **18** | **24 entries** |

### 8.1 Core Protocol Packages on `public/main` (Plus `PFSH02`)

Each bullet summarizes independent theorems under their stated hypotheses; implementation parity requires V10–V11.

- **`bridge-finality`** (`v2_inductive_committee_ancestry_soundness`, `BridgeFinality/VerifierV2.lean:855`; expanded on `public/main` via PR #626 `OptionDSolanaAndGenesis.lean` covering Solana Option D root/everyday recipients, #586 genesis binding, and #608 transition exclusivity):
  - *Proves:* Canonical checkpoint ancestry from anchor under `cfg.valid`, `ProofSound`, `V2Reachable`; receipt and nullifier replay rejection (`v2_no_receipt_replay`, `v2_no_nullifier_replay`); monotone tip height (`v2_tip_height_monotone`); single-step positive checkpoint-height preservation under `CheckpointHeightUnique`; export/refund mutual exclusion (`l1_export_refund_mutual_exclusion`); `BFT_CHECKPOINT` cross-chain supply bound (`allowUnverifiedReplay = false`); Solana deposit-ID uniqueness (`solana_no_duplicate_deposit_credit`) and post-credit cap bound (`solana_batch_cap_bound`, where `depositProofOk` is currently unconstrained). Fault witness: Fault 10 (`PFTLReceiptFinalityVerifierV1.sol`, fixed before modeling).
  - *Baseline Omissions -> v2 Target:* Baseline `VerifierV2.lean` lags PR #530 parent-height/authority binding and receipt-to-mint consumption, omits the separately deployed USDC finality verifier (`PFTLFinalityVerifierV1.sol`) and B24 replacement contracts (`ops/b24-replacement/contracts`), and omits `block.chainid` and contract-code checks. Addressed by V10 Foundry oracle, V11 Halmos proofs, multi-step height preservation, and Section 4.2 vault composition.
- **`consensus-v2`** (`bft_commit_agreement`, `ConsensusV2/Safety.lean:539`; expanded on `public/main` via PR #624 `CompactVotes.lean` modeling compact consensus votes and BFT safety):
  - *Proves:* No conflicting commits at one height in `SystemExecution` (`2q > n + f`, <= `f` faulty); unique prepare/precommit/timeout per honest round (`honest_prepare_unique`, `honest_precommit_unique`, `honest_timeout_unique`); `SafetyInvariant` and `StateMonotone` preservation (`HonestStep.preserves`); BFT quorum intersection (`bft_quorum_intersection_honest`); merged timeout-QC selection, extension, liveness on authentic prepare QCs, and permutation invariance (`highestTimeoutQcFixed_*`). Fault witnesses: Faults 1–3.
  - *Baseline Omissions -> v2 Target:* Omits end-to-end liveness, Fault 2 fix, crash-reboot persistence (`H_rbt`), validator-set rotation, and composition with `validator-signer-guard` and `execution-ledger`. Addressed by V10–V11 (`sim-crash-fsync`, Aeneas refinement) and Section 4 (`TimedNetwork`, linearizability, `4Δ` post-`GST` liveness).
- **`fastpay-v3`** (`certified_payment_cannot_be_cancelled`, `FastPayV3/Attestation.lean:177`; expanded on `public/main` via PR #625 `CompactRecovery.lean` modeling compact recovery, Option D authority epochs/guards, and fee floor):
  - *Proves:* Rival locks cannot cancel certified payments (`certified_payment_cannot_be_cancelled`); overlapping verified certificates match order and digest (`cross_lane_exclusivity_bft`); fenced inputs block transfer/unwrap certs (`fenced_blocks_transfer_cert`, `fenced_blocks_unwrap_cert`); disjoint fences (`no_conflicting_fences_for_ref`) and version advance on cancellation (`cancelled_fence_advances_version`); value conservation with nondecreasing burned fees (`traceFixed_conserves`); local reveal-batch confirmation under eligible ledger/capacity (`fixed_recovery_confirm_liveness`). Fault witnesses: Faults 4–6.
  - *Baseline Omissions -> v2 Target:* Assumes validator lock table, omits multi-committee rotation and network delivery liveness. Addressed by V10 oracle, V11 Aeneas refinement, and Section 4.3 `T_reveal + 2Δ` liveness target.
- **`navcoin-vault`** (`computeBackingCapacityCeil_preserves_invariant`, `NavcoinVault/MarketPolicy.lean:433`; expanded on `manifests` via PR #478 per-source reserve ledger, and on `public/main` via PR #627 `OptionDAndFeeSchedule.lean` covering Option D authority separation and Pillar 07 NAVCoin fee schedules):
  - *Proves:* No split-redemption rounding extraction under corrected floor base-value (`primary_split_redemption_fixed_with_floor_base_value`); NAV floor satisfies backing (`computeNavFloor_satisfies_backing_invariant`); minting within ceiling room preserves backing (`computeBackingCapacityCeil_preserves_invariant`); route validity (`steps_preserves_valid`); bridge authorized-supply conservation (`bridge_transitions_conserve_authorized_supply`); refusal of B23 facility credits (issuer-authorized reserve-backed mints) when paused or non-live (`b23_credit_v1_refuses_unless_live`, `not_live_b23_credit_v1_blocks_supply_mint`); plus on `manifests`, live-transition pause refusal (`paused_route_refuses_live_transitions`), pause-independent exits (`exit_step_independent_of_liveness`), and single-source redemption draws (`source_redeem_draws_only_on_named_source`). Fault witnesses: Faults 7–9.
  - *Baseline Omissions -> v2 Target:* `SourceLedger` is uncomposed with routes, no modeled mint handler enforces `computeBackingCapacityCeil`, and the 16,075-case arithmetic Rust–Lean test is `#[ignore]`d and absent from `main`. Addressed by V10 full oracle, V11 Aeneas refinement, and Section 4.2 solvency composition.
- **`PFSH02`** (Mathlib root, 10 files, 2,856 lines, 112 pinned theorems / 122 defs on `public/main`): Formalizes post-quantum shielded payment security games (`docs/security/peel-binius-shielded-pq-payments.md`), covering compressed-oracle bounds and PFSH03 spend-authorization hybrids (`mode3_forge_dichotomy`, `pfsh03_spend_auth_dichotomy`, `theorem5_global_privacy`). Verified in CI on `public/main` (PR #620 script Gate 9), still excluded on `superstructure/manifests`; upgraded to clean-container V12 with V3 enforcement.

### 8.2 Fourteen Standalone Packages on `superstructure/manifests` (Pending PR #429)

None currently carries a `found` entry (indicating no modeled fault witness, not absence of code defects).

- **`crypto-provider`** (`crates/crypto_provider`; `preparedVerify_eq_reference`): Proves cached ML-DSA-65 verification equals `referenceVerify` on a sound <= 64-key cache, cache preservation, pairwise distinctness of 4 signing labels, and rejection of non-lowercase `pf` addresses. *v2 Target:* Cover remaining 55 of 59 labels, `ML-DSA-87`, and `SLH-DSA-SHA2-256s` root-key custody (Section 4.4).
- **`debug-shielded-pool`** (`crates/privacy`; `spendNote_rejects_reuse_reachable`): Proves no note reuse after spend across reachable states, monotone nullifier sets, and well-formed migration lowering unspent balance. Gate accepts five dev chain IDs (rejecting `postfiat-wan-devnet-2`). *v2 Target:* Orchard pool accounting and per-asset separation remain out of scope unless attached separately.
- **`dex-orderbook`** (`crates/execution/src/fees_offer_planning.rs`; `fillOffer_preserves_wf_and_price`): Proves accepted fills preserve well-formedness, original quantity bounds, pre-fill remaining price ratio, and model-only maker balances; cancellations conserve model-only `spendable + locked` and block immediate fill/cancel. *v2 Target:* Multi-step cancellation trace proof and `GhostVST` erasure for `locked`.
- **`execution-ledger`** (`crates/execution`; `transfer_conserves_supply`): Proves plain PFT transfers conserve balances plus model-only burned fees, reject insufficient funds, preserve 10-atom reserves (historical fee collector at zero reserve), reject immediate transfer/fee-claim replay, and prevent double-claiming `tec_` fees. *v2 Target:* `crates/state_engine` trace model + V10 oracle, multi-step replay proofs, `GhostVST` erasure for `burned`, and V11 Aeneas block-apply refinement.
- **`fastswap-model`** (`crates/fastswap_model`; `fastswap_no_conflicting_effects_qcs`): Proves in a single-committee model (`n >= 4`, <= `faultTolerance n` Byzantine) that competing swaps cannot both obtain effects QCs, no swap holds both confirm and cancel QCs, and effects QCs require a confirm QC. *v2 Target:* V10 differential oracle, durable crash-reboot proofs with authenticated deduplication matched in code, and `T_swap_expiry + 2Δ` liveness.
- **`identity-flags`** (`docs/specs/identity-flag-pipeline-spec-20261023.md`; `flag_requires_admissible_model_and_strict_profile_failure`): Proves `.flag` requires present packet, non-voided round, identical non-empty primary/secondary owner bytes, model class `.flag`, and `strictProfileNotMet = true`; divergent/missing/empty owner bytes or met strict profile yield `.clear`; shadow mode and incumbents never trigger seat holds. *v2 Target:* Pin pipeline code in `[sources]` when code modeling begins.
- **`message-protocol`** (`docs/specs/message-protocol-v1.md`, `wallet-proxy`; `signingPreimage_injective`): Proves `validPointerFlags` enforces mutually exclusive private/public/sealed bits, bounded signing preimages (< 2^32 lengths) are injective, and sealed wraps hide recipient accounts. *v2 Target:* Pin JS envelope validation paths in `[sources]`.
- **`navcoin-reserve-proofs`** (`crates/nav_reserve_protocol`, `crates/pftl_uniswap_proofs`, `crates/ordering_fast`; `quorumThresholdNat_gt_two_thirds`): Proves `overlayTotal` nonzero/u64-fit iff characterization, rejects excess overlay deductions, refuses below-quorum vote counts, enforces 1–64 committee and <= 64 ancestry bounds, and bounds spreads (`10000 <= issue <= 10500`, `9500 <= redeem <= 10000`). *v2 Target:* V10 oracle and Section 4.2 composition with `navcoin-vault` and `bridge-finality`.
- **`network-framing`** (`crates/network`; `verify_binds_domain_and_payload`): Under `EqualLenPayloadHashInjective`, proves verified frames bind domain and payload, `buildPeers` assigns duplicate-free `(host, port)` pairs, and `applyFaultPlan` fabricates no messages. *v2 Target:* Bound SHA3-384 and TCP wire encoding explicitly in TCB Layer 3.
- **`pft-lock`** (`PFTLockV1.sol`; `releaseTokens_preserves_valid_and_marks_consumed`): Proves accepted `releaseTokens` preserves `LockState.Valid` (`totalReleased <= totalLocked`, `tokenBalance >= totalLocked - totalReleased`) and rejects commitment replay across reachable states. *v2 Target:* `VerifiedReceipt` composition, V10 Foundry oracle, and V11 Halmos proof.
- **`pfusdc-vault`** (`ERC20BridgeVaultV2.sol`; `depositV2_rejects_replay_reachable`): Proves deposit replay rejection across reachable states, paused deposit blocking, and owner-only pause changes. *v2 Target:* `GhostVST` erasure for ghost-ledger identity, `VerifiedReceipt` composition, V10 Foundry oracle, and V11 Halmos proof.
- **`validator-signer-guard`** (`crates/node/src/validator_signer_guard.rs`; `guard_no_double_sign_reachable`): Proves no conflicting digests for the same family/height/view across `GuardReachable` states, rejects below-floor heights, regressions, wrong domains, and poisoned states, bounds advance refill (8 steps/sec, cap 28,800), and caps family table at 512 entries. *v2 Target:* V10 Rust oracle + `sim-crash-fsync`, V11 Aeneas refinement, cross-phase checks, `H_rbt` crash-reboot proofs, and Consensus composition.
- **`wallet-proxy-safety`** (`wallet-proxy/server.js`; `post_unclassified_requires_auth`): Proves unlisted POST paths and JSON-RPC methods require auth, non-loopback exposure requires tokens and allowed origins, local sessions require loopback host/remote + `same-origin`, admission preserves validity, and outbox rejects conflicting pending certificate IDs. *v2 Target:* Model outbox compaction and durable persistence under `H_rbt`.
- **`weth-vault`** (`WETHBridgeVaultL1.sol`; `depositAtoms_preserves_valid_and_marks_seen`): Proves accepted deposits and direct transfers preserve `WethVaultState.Valid` (`totalObligations <= u64::MAX`, `wethBalance >= totalObligations * 10^9` wei), paused states block deposits/withdrawals, and pause control is owner-only. *v2 Target:* `VerifiedReceipt` composition, V10 Foundry oracle, and V11 Halmos proof.

---

## 9. The Ten Modeled Fault Cases and Worked Quantitative Examples

### 9.1 Ten Modeled Fault Cases

"Fix in `v0.5.0-devnet2`" refers to release tag `9f04bf2a2` (2026-11-28). Faults 3 and 10 were fixed before modeling; the remaining eight were modeled alongside or prior to PRs #366–#368.

| # | Package | Modeled Fault | Witness Theorem | Fix & Verification Precondition | Fix in `v0.5.0-devnet2` | Regression Test |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `consensus-v2` | Released `Strict` timeout selector stalls on split same-block subset QCs (all 5 quorums in 4-validator example fail) and is vote-order dependent. | `bug1_every_quorum_deadlocks_highestTimeoutQc`, `bug1_highestTimeoutQc_order_dependent` | PR #367 (`consensus_v2_timeout_qc_merge_activation_height`). Precondition: `height = 1` at genesis (matching SP1 guest `MergeSameBlock`). | No (legacy halt risk) | `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4` |
| 2 | `consensus-v2` | Validator times out then still precommits in the same view, rejecting the next view's fresh proposal with no proved delay bound. | `bug2_timeout_then_precommit_stalls_next_view` | Baseline open (Issue #375). Precondition: prohibit same-view precommit after timeout; prove `4Δ` post-`GST` commit target. | No (stall present) | `timeout_then_same_view_precommit_costs_one_view_then_commits_n4` |
| 3 | `consensus-v2` | Spent view-0 proposer slots (heights 1701, 1707) and next-view reproposal check-order defect blocking required reproposal. | `pre_fix_reproposal_burns_vote_lock` | Commits `eb0981e71`, `f684e216a` (2026-11-20), active unconditionally. | Yes | `a_spent_view_is_reported_before_a_required_reproposal` |
| 4 | `fastpay-v3` | Rival order cancels an already-certified payment without validator cancel attestations. | `live_cross_lock_cancellation_exploit`, `live_cross_lock_cancel_before_reveal_window` | PR #366 (`fastpay_recovery_v2_activation_height`). Precondition: `height = 1` at genesis. | No | `timing_attack_shadow_cancel_is_refused_after_activation`, `revealed_certificate_blocks_cross_lock_cancel` |
| 5 | `fastpay-v3` | Two valid signer-subset certificates for one payment freeze recovery (`invalidRecovery`). | `live_multisubset_reveal_deadlock_6v`, `live_multisubset_reveal_deadlock_general` | PR #366 (`fastpay_recovery_v2_activation_height`). Precondition: `height = 1` at genesis. | No | `two_quorum_subsets_deadlock_before_activation_and_confirm_after` |
| 6 | `fastpay-v3` | Duplicate reveal rejected when reveal table is at capacity before deduplication. | `live_capacity_check_before_dedup_bug` | PR #366 (`fastpay_recovery_v2_activation_height`). Precondition: `height = 1` at genesis. | No | `duplicate_reveal_at_full_table` |
| 7 | `navcoin-vault` | Split 1-atom redemptions extract up to 1 extra settlement atom per redemption via ceiling rounding. | `primary_split_redemption_par_extracts_profit` | PR #368 (`navcoin_vault_safety_v1_activation_height`). Precondition: genesis `height = 1` activation without governance amendment. | No | `split_redemption_cannot_extract_rounding_atoms_after_activation` |
| 8 | `navcoin-vault` | Floor-rounded published backing capacity overstates safe mint room by up to ~`unit_scale / nav_floor` atoms. | `computeBackingCapacity_floor_violates_invariant_default_scale` | PR #368 + mint-handler backing composition. Precondition: `height = 1` at genesis. | No | `compute_backing_capacity_never_violates_post_mint_invariant` |
| 9 | `navcoin-vault` | Authorized issuer executes B23 facility credit into a paused route. | `paused_b23_credit_mints_supply_counterexample` | PR #368 (`navcoin_vault_safety_v1_activation_height`). Precondition: `height = 1` at genesis. | No | `b23_mint_route_rule_follows_activation_height` |
| 10 | `bridge-finality` | V1 Ethereum receipt verifier (`PFTLReceiptFinalityVerifierV1.sol`) accepts a receipt from an unauthenticated committee. | `v1_p0_01_forge_checkpoint_and_accept_unauthenticated_committee` | V2 contract (`5806f08ad`, 2026-11-11) + PR #530 hardening. Precondition: bind Foundry oracle to deployed V2/B24 contracts. | Yes (V2 source present; audit noted separate `PFTLFinalityVerifierV1.sol` deployed for USDC) | `testRejectsMadeUpCommittee` (Foundry) |

### 9.2 Worked Quantitative Examples

- **NAVCoin Published Mint Room (Fault 8):** Output tuple is `(required_backing_usd_e8, room_usd_e8, room_atoms)`. With assets `A = 100,000,000` (`usd_e8`), supply `S = 999,999,999,999,999,999` atoms, floor `F = 100,000,000`, and unit scale `U = 10^18`: `capacity_legacy` returns `ok (99999999, 1, 10000000000)`—falsely publishing 10,000,000,000 atoms when exact safe room is 1 atom (minting 2 atoms breaks backing). By contrast, `capacity_ceil` returns `ok (100000000, 0, 0)`—rounding required backing up by 1 `usd_e8` unit so published room is conservatively `0` rather than risking an underbacked mint. Zero floor (`F = 0`) returns `err`.
- **NAVCoin Split-Redemption Rounding (Fault 7):** With NAV per unit `1,000,001`, denominator `1,000,000`, and par multipliers (`10,000` bps): subscribing 100 atoms (`base_ceil`) costs `101`. Under legacy `base_ceil`, redeeming 1 atom pays `2` (100 redemptions extract `200 > 101`); under corrected `base_floor`, redeeming 1 atom pays `1` (100 redemptions pay `100 <= 101`). Local baseline sweep (`rust_and_lean_agree_on_floor_capacity_and_settlement`, 2026-12-06): **16,075 cases** (2,005 NAV floor + 4,008 capacity + 6,054 settlement base value + 4,008 multiplier steps) = **14,488 exact matches + 769 intermediate `u128` overflows + 818 result-width refusals above `u64::MAX`** (with 1,470 of the 6,054 settlement cases using the legacy NAV alias scale).
- **Consensus v2 Quorum & Timeout Merge (Fault 1):** With `q = floor(2n/3) + 1` and `f = floor((n-1)/3)`, `n = 4` gives `q = 3, f = 1` and `n = 6` gives `q = 5, f = 1`; any two quorums intersect in >= `f + 1` validators (at least one honest). With four validators holding subset prepare QCs `{0,1,2}` and `{0,1,3}` for one block, `consensus_v2_check` step 5 confirms all 5 quorums fail under the legacy selector and resolve to `ref1` under `highestTimeoutQcFixed`.
- **FastPay v3 Multi-Subset Recovery (Faults 4–5):** With `n = 6, q = 5`, one payment admits 7 quorum signer sets (six 5-of-6 and one 6-of-6). `fastpay_v3_check` shows legacy rules store 2 reveals for one `lock_id` and abort with `.invalidRecovery`, while fixed rules collapse all 7 subsets into 1 reveal entry, reject rival-lock cancellation with `.insufficientQuorum 0 5`, and conserve total value (`600`) as burned fees rise from `0` to `3`.

---

## 10. Public Claims Audit and Revision History

### 10.1 Audit of the 2026-11-30 Published Posts

Two blog posts published on 2026-11-30—[Lean Verification on Post Fiat](https://postfiat.org/blog/lean-verification-on-post-fiat/) and [A Hands-On Lean 4 Tutorial for Blockchain Engineers](https://postfiat.org/blog/hands-on-lean-4-tutorial-for-blockchain-engineers/)—correctly describe Lean 4.20.0 zero-dependency compilation and the model-vs-code boundary, yet diverge from the repository on six points requiring an errata banner (Section 3.3):

| Published Claim (2026-11-30) | Verified Repository Reality |
| --- | --- |
| Four `--oracle` suites (`lean_navcoin_oracle.rs`, `lean_consensus_v2_oracle.rs`, `lean_fastpay_v3_oracle.rs`, `LeanBridgeFinalityOracle.t.sol`) exist and pass with zero disagreements (repeated in tutorial). | None of the four files exists on `public/main` or `public/superstructure/manifests`; no `Main.lean` implements `--oracle` yet. Only one `#[ignore]`d NAVCoin arithmetic test exists on `superstructure/manifests`. V10 mandates building and running all core suites in CI. |
| CI disallows custom `leanOptions`. | `check_lakefile` allows six named options plus `linter.*` (tightened to `linter.* = true` with heartbeat caps under V3). |
| `lean-check.toml` pins theorem names only. | Since PR #426 (2026-12-01), it pins canonical SHA-256 digests of statements and reachable definitions (extended to `Prop`-`def`s and `[executable_definitions]` under V9). |
| Theorem `systemExecution_4v_commit_witness` proves consensus non-vacuity. | That name does not exist; pinned witnesses are `systemExecution_nonvacuous_commit_f0` and `systemExecution_nonvacuous_commit_f1`. |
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
| 2026-12-08 | PR #620 lands script Gates 9 (`PFSH02` Mathlib CI), 10 (`allow = []` + expanded `CODEOWNERS`), and 12 (`[sources]` drift warn); PRs #624–#627 add compact votes, compact recovery, Option D Solana/genesis, and NAVCoin Option D proofs on `public/main`. | `2d80c1a98`, `4ebc34000`, `fe2dd7efb`, `a731e5a67`, `b8f99db3d` |
| 2026-12-09 | **Formal Proofs Specification v2:** Establishes rules V1–V15 across four milestone-gated phases (0, 1, 2a, 2b) enforced by `scripts/check-release-gate` against `release-gate.toml`; pairs Tier 1 differential conformance oracles and crash-before-fsync simulation across 11 modules with Tier 2 single-kernel Aeneas -> Lean 4 refinement (5 Rust kernels) and locally pinned Halmos symbolic EVM verification (5 Solidity contracts, zero cloud prover); defines `formal/lean/pf-network-semantics/` (`GhostVST` and `TimedNetwork` with `H_rbt`), cross-module solvency/supply/linearizability contracts, hop-count post-`GST` liveness targets, 23-token macro-tower scan, clean-container `PFSH02`, and pinned `nanoda_lib` export checking. | This document (`docs/formal-proofs-v2-conformance`) |
