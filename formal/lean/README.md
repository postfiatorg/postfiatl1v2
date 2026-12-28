# Post Fiat L1v2 — Canonical Lean 4 Formal Verification Suites

> **Canonical Source of Truth:** `postfiatl1v2/formal/lean/` is the **single canonical home**
> for all Post Fiat L1v2 Lean 4 formal verification models and proofs. Any historical standalone
> snapshots (such as local `/home/postfiat/repos/postfiat-lean` working copies) are non-canonical
> and retired; all new proofs, theorem updates, and manifest pins must land here.

Every Lean 4 suite under `formal/lean/` targets pinned **Lean `v4.20.0`**, compiles with
`lake build --wfail` (zero warnings, zero `sorry`, zero custom `axiom`), depends solely on Lean's
three foundational axioms (`propext`, `Classical.choice`, `Quot.sound`), is independently replayed
through pinned `lean4checker v4.20.0`, and pins every theorem statement and transitively referenced
package-local definition by SHA-256 in `lean-check.toml`.

## Suites in `formal/lean/`

| Suite | Path | Mathlib? | Manifest | CI Job |
| --- | --- | --- | --- | --- |
| **Account governance** | `formal/lean/account-gov-v1/` | No | `account-gov-v1/lean-check.toml` | `lean-models` |
| **Consensus v2** | `formal/lean/consensus-v2/` | No | `consensus-v2/lean-check.toml` | `lean-models` |
| **FastPay v3** | `formal/lean/fastpay-v3/` | No | `fastpay-v3/lean-check.toml` | `lean-models` |
| **Bridge Finality** | `formal/lean/bridge-finality/` | No | `bridge-finality/lean-check.toml` | `lean-models` |
| **NAVCoin Vault** | `formal/lean/navcoin-vault/` | No | `navcoin-vault/lean-check.toml` | `lean-models` |
| **Cobalt core** | `formal/lean/cobalt-v2/` | No | `cobalt-v2/lean-check.toml` | `lean-models` |
| **Cobalt never stuck, XRP example 9** | `formal/lean/cobalt-not-stuck/` | No | `cobalt-not-stuck/lean-check.toml` | `lean-models` |
| **FastPay v2** | `formal/lean/fastpay-epoch/` | No | `fastpay-epoch/lean-check.toml` | `lean-models` |
| **PFSH02 / PFSH03** | `formal/lean/PFSH02/` (root `lakefile.toml`) | Yes (`v4.20.0`) | `PFSH02/lean-check.toml` | `lean-pfsh02-mathlib` (Gate 9) |

## CI Enforcement Gates (`scripts/check-lean-formal-proofs`)

All gates are enforced in `.github/workflows/lean-formal-verification.yml`:

- **Gates 1–8 (Core Model Hygiene):** strict package layout, pinned `lean-toolchain` + tarball
  SHA-256 (`lean-release.sha256`), declarative `lakefile.toml` policy, comment/string-stripped
  source scan (banning `sorry`, `admit`, `axiom`, `native_decide`, `unsafe`, `implemented_by`,
  `extern`, `skipKernelTC`, `debug.*`, metaprogramming, and outside imports), `lake build --wfail`,
  whole-environment axiom audit (`{propext, Classical.choice, Quot.sound}` only), independent kernel
  replay via pinned `lean4checker v4.20.0` (`lean4checker.sha256`), exact `[theorems]` +
  `[definitions]` SHA-256 fingerprints, executable checks, and `--self-test` mutation testing.
- **Gate 9 (`PFSH02` Mathlib CI):** dedicated cached `lean-pfsh02-mathlib` job running
  `lake exe cache get` + `scripts/check-lean-formal-proofs --pfsh02` (pinned `lake-manifest.json`,
  `--wfail`, strict axiom audit, per-module `lean4checker` replay, and `PFSH02/lean-check.toml`
  fingerprint verification). Keeps `lean-models` fast and Mathlib-free.
- **Gate 10 (Zero-Allowlist Lock & `CODEOWNERS`):** `allow = []` is locked by default across all
  `lean-check.toml` manifests (and TCB-critical tokens such as `sorry` and `axiom` can never be
  allowlisted). `.github/CODEOWNERS` guards `/formal/lean/`, `/formal/lean/**/lean-check.toml`,
  `/scripts/check-lean-formal-proofs`, and `/.github/workflows/lean-formal-verification.yml`.
- **Gate 12 (Modeled-Source Drift Detector):** `[sources]` in each `lean-check.toml` pins the
  SHA-256 content digest of the Rust, Solidity, and spec files each suite models at its modeled
  baseline commit. `scripts/check-lean-formal-proofs --check-sources` runs in `<10s` (no Lean
  needed) to report drift in warn mode by default; pass `--strict-sources` to fail on any drift.

## Reproduce Locally

```bash
# Check all 5 Mathlib-free model suites (Gates 1-8, 10, 12 warn mode)
scripts/check-lean-formal-proofs

# Run checker mutation self-tests (including Gate 10 & Gate 12 tests)
scripts/check-lean-formal-proofs --self-test

# Check the Mathlib-based PFSH02 suite (Gate 9)
(cd formal/lean && lake exe cache get)
scripts/check-lean-formal-proofs --pfsh02

# Fast pure-Python modeled-source drift report (Gate 12)
scripts/check-lean-formal-proofs --check-sources
scripts/check-lean-formal-proofs --check-sources --strict-sources
```

---

## PFSH02 Lean 4 Formal Proofs

For the [Round 34 baseline](../../docs/specs/pq-private-payments-v4-pfsh04.md#round-34-sampling-and-masked-reedsolomon-distance),
`PFSH02/Round34.lean` supplies the parameters to both Mathlib and `pfsh02_check`.
The Rust test independently hashes a successful nonce and its one-bit mutation,
runs `eval_h_c4`, and compares the parameters, prefix decision and all 52 ordered
indices to Lean's integer decoder. Run the same check as Gate 9 from the repository root.

```sh
cargo test --locked --manifest-path tools/pft-binius-shielded-pq/rust-prover/Cargo.toml --test lean_pfsh02_conformance -- --nocapture
```

This compares the PFSH03 sampler on two inputs. It leaves SHA-512, column arithmetic,
the full verifier and the proposed PFSH04 protocol outside the comparison.

Machine-checked Lean 4 (`v4.20.0`) + Mathlib proofs covering the mathematical core of
**Peel-Binius-Shielded (PFSH02)** (`docs/security/peel-binius-shielded-pq-payments.md`).

Every theorem compiles with **zero `sorry`s** and **zero custom axioms**—depending solely on Lean's
standard foundational axioms (`propext`, `Classical.choice`, `Quot.sound`).

### Module Map

| Module | Spec Target | Key Machine-Checked Theorems |
| --- | --- | --- |
| `PFSH02/Params.lean` | `check_math.py`, Tables 1–2 | `L_max_exact` (`⌊√(2/ρ)⌋ = 86`), `johnson_margin_m3` (`7/6 < √2`), `coeff_3652_upper`, `wire_margins_exact`, `pfsh03_wire_margins_exact`, `conservation_66bit_no_overflow`, `p34_lt_inv_2_302`, `eps_curve_sq_lt_inv_2_610`, `theorem2A_Q64_lt_inv_2_170`, `theorem2A_Q80_lt_inv_2_137`, `theorem2A_Q96_lt_inv_2_92` |
| `PFSH02/Proximity.lean` | [PFSH03 column checks and Round 34](../../docs/specs/pq-private-payments-v4-pfsh04.md#round-34-sampling-and-masked-reedsolomon-distance) | `masked_rs_distance`, `unique_pair`, `fixed_challenge_list` (at most 86 pairs for fixed challenges), `unique_radius_sampling`, `round34_count`, `round34_grind_bound` (conditional on agreement) |
| `PFSH02/Peel.lean` | Appendix A.1, Lemma 1 (`Peel(M)`) | `step_sqrt_decrease`, `peel_sqrt_telescoping`, `peel_sqrt_telescoping_strict`, `peel_kD_le`, `peel_kD_lt`, `pfsh02_peel_list_bound` (`k ≤ 86`), `peel_case1_agreement_strict`, `peel_case2_bciks_hypotheses`, `peel_case2_curve_monotone`, `peel_case2_agreement_strict` |
| `PFSH02/DualBinding.lean` | Appendix A.1, Lemmas 2, 3 & 4 | `eq_of_agree_on_finset`, `card_vanishing_le_deg`, `lemma2_bad_pt_union_bound`, `lemma2_dual_binding`, `lemma3_subfield_inheritance` (Lagrange `K_32` subfield inheritance), `lemma4_gamma_soundness`, `lemma4_rho_rs_soundness` |
| `PFSH02/Rank3Op.lean` | Appendix A.3, Lemma A.3.0 & A.3.4(b) | `opO_rank3_identity`, `opO_symmetric`, `entry_norm_bound` (`≤ √(8p)`), `exit_norm_bound` (`≤ √(8p)`), `readout_error_exact` (`2/N - 1/N² < 2/N`) |
| `PFSH02/CompressedOracle.lean` | Appendix A.3, Lemmas A.3.1–A.3.4 & Theorem 2A | `blockDiag_norm_le` (superposition reduction), `pointwise_both_directions_bound`, `preimage_unique_of_no_collision`, `lemmaA31_tree_invariance`, `sum_sqrt_le_two_thirds` (`∑√q ≤ (2/3)(Q+1)^(3/2)`), `amplitude_telescoping`, `theorem2A_telescoped_bound` (telescopes the assumed per-query inequality `hstep` from `h0` and uses nonnegativity to square the result), `three_block_sha512_qro_reduction` (classical query projection and transcript length only) |
| `PFSH02/ZeroKnowledge.lean` | Section 3.4 & Appendix B (Lemmas 1.1–1.2, Theorem 1B) | `lemma11_unopened_leaf_bijection` (exact `5,216`-bit marginal min-entropy), `one_sub_pow_le_exp`, `lemma12_pow_tv_bound` (`TV < 2^-182`), `sim_iop_bijections`, `theorem1B_Q96_bound` |
| `PFSH02/ValueConservation.lean` | Section 4.1, Theorem 3 (3a & 3b) | `genesis_invariant`, `step_preserves_invariant`, `theorem3a_shielded_conservation`, `theorem3b_joint_conservation_burned`, `theorem3b_joint_conservation_credited` |
| `PFSH02/ConjectureA4.lean` | Appendix A.4, Theorem 2B (SE wrapper `B^H`) | `monotone_exit_norm_zero`, `theoremA4_E3_bound` (`≤ 8 Q_eff² p_E3 ≤ 10 Q_eff² p_E3`), `escape_permanence`, `appendixA4_caseA`, `appendixA4_caseB`, `appendixA4_caseC`, `appendixA4_exhaustive_trichotomy` |
| `PFSH02/AuthAndPrivacy.lean` | Sections 4.2–4.3, Theorems 4 & 5 (+ PFSH03) | `mode3_key_pinned_eliminates_160bit`, `mode3_forge_dichotomy`, `theorem4_hybrid_bound`, `symmetric_five_game_hybrid`, `theorem5_global_privacy` (incl. GMP22 sub-hop `(v)`), **`pfsh03_spend_auth_dichotomy`**, **`pfsh03_theorem4_zero_appA4`** (an accounting wrapper that lists the error terms and takes the bound as hypothesis `hBound`), **`pfsh03_theorem5_multitx_hybrid`** (`q_c`-tx adaptive hybrid) |

### Honest Scope Boundary

Theorem 4 leaves the cryptographic extraction and EUF-CMA reduction unproved.
Theorem 2A assumes the per-query inequality for the concrete Binius/SHA-512 circuit.
The three-block projection leaves quantum random oracle simulation and prefix-free
indifferentiability open.

This formalization verifies the algebraic, combinatorial, Hilbert-space operator-norm,
compressed-oracle telescoping, transcript-overlay case split (Cases A/B/C), and ledger-accounting
steps of the specification with Lean's kernel. External cryptographic review is still required for:
1. **Model-to-code fidelity** (confirming Lean definitions match the Rust/Go implementations and full
   68-call transcript/Merkle wiring);
2. **External literature interfaces** (BCIKS20 Theorem 6.2, GHHM21 Theorem 1, AHU19 Theorem 3, and
   connecting real `Sim_BCS` unopened leaves to wrapper `B^H`);
3. **Non-standard primitive assumptions** (`JointPRF`, `PRG`, `Hide`, FIPS-203 `IK-CCA`/`IR-PRF`) and
   extending Theorem 5 beyond its single-transaction challenge model.
