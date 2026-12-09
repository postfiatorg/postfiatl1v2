# Post-Quantum Private Payments on Post Fiat L1 (PFSH03 / Peel-Binius-Shielded)

**Document Version:** v2.0 (Normative Mainnet Architecture & Release Specification) · **Date:** 2026-12-09
**Codebase Baseline (`On main today`):** `public/superstructure/manifests` (PFSH03 commit `b121df606`; workspace tip `09894edd2`)
**Companion References:** [Crypto Spec (`peel-binius-shielded-pq-payments.md`)](../security/peel-binius-shielded-pq-payments.md) · [Standalone replay tool](../../tools/pft-binius-shielded-pq/README.md) · [M8 external review package](../evidence/pq-private-payments-m8/external-review-package.md) · [M8 rehearsal record](../evidence/pq-private-payments-m8/rehearsal-record.md)

## Status Labels and Normative Conventions

Every section in this specification carries one of three explicit status labels:

- **On `main` today:** Implemented and tested on `public/superstructure/manifests` for the rehearsal and `postfiat-wan-devnet-2` domains. Mainnet activation is absent.
- **Normative Mainnet Activation (M8 Gate):** Mandatory requirement that MUST be implemented, verified, and signed off before any mainnet activation height `H` is scheduled. Non-waivable.
- **Normative v2 Scaling Extension:** Post-launch wire and protocol upgrade (`pq_batch_v2`, viewing keys, institutional delegated proving) whose wire hook MUST be reserved in M8 so later activation requires zero state migration.

The key words `MUST`, `MUST NOT`, `REQUIRED`, `SHALL`, `SHALL NOT`, `SHOULD`, `SHOULD NOT`, `RECOMMENDED`, `MAY`, and `OPTIONAL` are interpreted per RFC 2119. Citations of `Crypto Spec App. A.1–A.4` and `B.1–B.2` refer to the external [Peel-Binius-Shielded specification](../security/peel-binius-shielded-pq-payments.md). This document's supporting records appear in Part II as **Annexes 1–3**.

## Executive Summary

Post Fiat L1 provides native, genesis post-quantum shielded payments for native PFT and explicitly enabled governed `pfUSDC` source series using **Peel-Binius-Shielded** (wire format **PFSH03** on `main`, evolved from **PFSH02**). Each payment proves integer value conservation and inclusion in a depth-24 NIST FIPS 202 SHAKE256 Merkle tree using a transparent binary-field polynomial commitment scheme over `GF(2^384)` (adapting Diamond and Posen's Binius). Every spend carries external NIST FIPS 204 ML-DSA-65 authorization, and note openings are delivered non-interactively via NIST FIPS 203 Final ML-KEM-1024 and AES-256-GCM envelopes.

**Built on `main` today:** Milestones M1–M7 run end-to-end on the rehearsal chain and `postfiat-wan-devnet-2`. They ship PFSH03 per-input ML-DSA-65 spend authorization (`b121df606`), L1 Profile 2 payerless issued spends, a two-tier governance circuit breaker (`pq_payment_rehearsal_v1` and `pq_exit_freeze_until_v1`), binary archival storage, Dual-Anchor depth-24 rollover, fail-fast abortable verification, separate consensus and admission semaphores, the local prover daemon (`pftl_pq_walletd`), Python CLI, browser bridge, and isolated Orchard coexistence.

**Six blockers hold mainnet activation today:**

1. **B1 · Unreviewed soundness proofs and shared verifier authorship:** `Crypto Spec App. A.3` (compressed-oracle QROM extraction) and `App. A.4` (multi-proof simulation extractability) lack independent review and formal verification, and the Rust, Go, and Python implementations share authorship.
2. **B2 · Unaggregated 4-tx/block throughput cap:** Individual PFSH03 payments reach 160,000 bytes archived (~148.8 KB median), capping launch blocks at 4 proofs (640,000 bytes) and thinning per-asset anonymity sets. Mainnet M8 launches at 4 proofs/block while reserving a fail-closed wire hook (`outer_version = 0x02`) for post-launch block-level aggregation.
3. **B3 · Failing portable latency, 4-action `pfUSDC` anomaly, and narrow hardware testing:** Portable single-core settlement hit 50.23–55.32 ms on a shared AMD EPYC KVM guest against the 50.0 ms gate, accelerated 4-action `pfUSDC` batches matched portable speeds (~142–148 ms vs. 92 ms for PFT), and Intel x86-64, ARM64, and laptops remain unmeasured.
4. **B4 · Incomplete NIST FIPS 203 Final alignment and side-channel audit:** Address decoding omits FIPS 203 encapsulation-key modulus checks, NIST ACVP/KAT vectors and errata tracking are not gated in CI, the envelope KDF uses custom HMAC-SHA-384 instead of HKDF-SHA-384, and ML-KEM-1024 IK-CCA anonymity plus constant-time execution remain unaudited.
5. **B5 · Operational, privacy, and governance gaps:** On `main`, PFSH03 publishes `pk_in0`/`pk_in1` in the clear without single-use spend keys (linking spends from reused addresses), one rehearsal schedule couples PFT and `pfUSDC` pauses, route expiry can strand exits or collector custody, sealed-epoch dust (`<= F`) can strand, and node receipt RPC exposes records by `intent_id` without capability checks.
6. **B6 · Red workspace CI gate:** Three external-lane fee assertions and the default RPC signer-unit digest failed in the M8 rehearsal candidate.

Part I defines the normative architecture, concrete engineering remediations, formal-verification contingency, and eight non-waivable M8 release gates (G1–G8) covering all six blockers (B1–B6). Part II records the verified `main` inventory, rehearsal benchmarks, and changelog.

## Glossary and Versioning Map

| Term / Symbol | Definition |
| --- | --- |
| **PFSH02 / PFSH03** | Inner shielded wire formats. **PFSH02** (`PFSH02\0\0`, 149,130 B archive cap) lacked per-input spend signatures and is retired. **PFSH03** (`PFSH03\0\0`, 160,000 B archive cap, on `main`) adds per-input external FIPS 204 ML-DSA-65 spend authorization (`pk_in0/1`, `sig_in0/1`). |
| **L1 Profile 1 / Profile 2** | Outer L1 wire profiles. **Profile 1** covers all native PFT actions and issued Shield deposits. **Profile 2** covers issued Internal payments and Exits: pays the inner source-series fee to `collected_private_fees`, sets `public_fee = 0`, and omits outer account authorization. |
| **R0–R6** | Atomic ledger acceptance rules: **R0** (`R0-Auth` depositor signature on Shield; `R0-SpendAuth` per-input ML-DSA-65 signatures on every action); **R1** canonical parse and retained anchor; **R2** `sn0 ≠ sn1`; **R3** global nullifier freshness; **R4** distinct, nonzero, globally fresh output commitments; **R5** disjoint public flow (`v_mint = 0` or `v_unshield = 0`), checked `fee + v_unshield < 2^64`, and valid ZKP; **R6** capacity for two leaves (`count + 2 <= 2^24`) and atomic commit. |
| **Dual-Anchor Rollover** | Depth-24 SHAKE256 tree rollover (`2^24 = 16,777,216` leaves/epoch). Active trees retain a 256-root sliding window; full trees freeze with terminal roots spendable indefinitely while outputs append to an empty successor. Both real inputs share one anchor; cross-epoch migration uses a 1-real + 1-dummy self-payment. |
| **Rehearsal Domain** | Non-production chains enabled by `pq_rehearsal_domain` (`postfiat-pfsh02-m1-disposable` and `postfiat-wan-devnet-2`), strictly isolated from mainnet. |
| **R64** | Retained 1,734-block validator-3 pre-upgrade archive (`genesis ce22ca8c...`) replayed byte-for-byte to verify backward state-root compatibility. |
| **Peel(M), `m'`, `L_max`** | Information-theoretic greedy Reed-Solomon list-decoding peel set (`|L_i| > 2D`) used in Round 33a proximity soundness, with Johnson proximity parameter `m' = 3` and maximum list size `L_max = floor(sqrt(2 / rho)) = 86`. |
| **`H_C4`, `kappa_v`** | `H_C4` is the Round 34 compiler oracle call (`"PFS-C4  "`) grinding a 20-bit PoW nonce to derive `t = 52` column query indices. `kappa_v <= 963` is the maximum total oracle queries made by the verifier per proof (68 transcript calls + 52 leaves + up to 843 internal Merkle nodes). |

**Versioning Map:**

| Layer | Identifier | Current Value (`main`) | Normative M8 / v2 Target |
| --- | --- | --- | --- |
| Specification document | Spec revision | v1 (PFSH02 journal) | **v2.0** (this document) |
| Outer L1 container | `PFPQ` `outer_version` | `0x01` (unaggregated) | `0x01` live at M8; `0x02` reserved (fail-closed) |
| Inner payment wire | Magic & `tx_ctx` tag | `PFSH03\0\0`, `PFT-SH-TXCTX-V3` | Unchanged at M8 |
| Stealth envelope KDF | Domain tag | `V2` (labeled HMAC-SHA-384) | **`V3`** (RFC 5869 HKDF-SHA-384, SP 800-227) |

---

# Part I. Normative Architecture and Mainnet Specification

## 1. Cryptographic Primitives, Security Budget, and Formal Verification

### 1.1 Binary-Field Binius/Peel PCS and EUROCRYPT 2025 Pinning

**Status:** Parameters implemented `On main today`; EUROCRYPT 2025 deviation matrix and audit sign-off are **Normative Mainnet Activation (M8 Gate G2)**.

PFSH03 adapts the binary-field multilinear polynomial commitment scheme of **Diamond and Posen, "Succinct Arguments over Towers of Binary Fields" (IACR ePrint 2023/1784, Revision 4, 2025-04-27, EUROCRYPT 2025, DOI `10.1007/978-3-031-91134-7_4`)**. Because ePrint 2023/1784 defines a non-zero-knowledge SNARK for scaling proofs rather than a shielded payment protocol, pinning Revision 4 separates settled Binius theorems from Post Fiat's custom zero-knowledge and QROM extensions.

**Protocol Overview (Full Proofs in Companion Crypto Spec):** A payment witness encodes two 24-level SHAKE256 Merkle paths, input/output commitments, nullifiers, dummy flags, and a 66-bit exact conservation adder across `447,014` active bit rows in 5 bit-arrays (`B_0..B_4`), using only the five Keccak Chi monomials as quadratic gates. The prover encodes `163` active `K_32` rows (`140` witness + `23` ZK masking rows) and `2` `E = GF(2^384)` blinding rows as degree-`< 565` Reed-Solomon codewords over coset `|L| = 2^21`, commits all columns in one height-21 Merkle tree `MT_1`, and runs a 34-round Fiat-Shamir IOP (`19` Sumcheck-1 rounds, Deg-2 hiding, Ring-Switch, `8` Sumcheck-2 rounds, proximity/opening rounds, and `H_C4` 20-bit PoW selecting `t = 52` openings).

| Component | Normative PFSH03 Parameter | Deviation from Binius (2023/1784 rev. 4) |
| --- | --- | --- |
| Binary field tower | `GF(2) ⊂ K_16 ⊂ K_32 ⊂ E = GF(2^384)`: `K_16 = GF(2)[x]/(x^16+x^5+x^3+x+1)`, `K_32 = K_16[Z]/(Z^2+Z+x^11)`, `E = K_32[Y]/(Y^12+Y^3+Y+0x00010002)` | Standard binary-tower construction; Rabin irreducibility verified for `d in {1,2,3,4,6}` in `check_math.py`. |
| Code & ZK blinding | Witness domain `|H| = k = 512`; evaluation coset `|L| = n = 2^21 = 2,097,152`; degree `D = 565` (`512` + `53` uniform `K_32` randomizers vanishing on `H`); rate `rho = 565/2^21 = 2.69413 × 10^-4` | Adds degree-53 blinding rows for statistical HVZK (standard Binius omits ZK randomizers). |
| Virtual matrix & `MT_1` | 256 virtual rows (`V_SC2 = 8`): `140` witness, `5` ring-switch masks, `2` sumcheck masks, `16` hypercube-edge `MASK2_ROWS` (`m_k = 163` `K_32` rows) + `2` `E` rows (`B_pcs`, `B_prox`) in height-21 `MT_1` (48 B digests) | Custom ZK masking layout (`G_1` Jacobian rank 58/58, SC2 Jacobian rank 17/17 over `K_32`); audited under Gate G2. |
| Circuit arithmetization | `447,014` active rows (`V_SC1 = 19`, 524,288 virtual): `56` single-perm `Keccak-f[1600]`, `9,216` Chi-mux, `6,144` sibling, `448` `is_dummy`, `258` 66-bit conservation rows; `N_C = 2,192,844` constraints batched by single `alpha in E` | Omits HyperPlonk product/permutation checks and Lasso lookups in favor of 5-column Chi-only Keccak gates (Z3 5.4.1 UNSAT + 3-way IR check in `verify_circuit_equivalence.py`). |
| IOP & compiler | 34-round atomic IOP (`C02..C33O`, `H_C4`); Round 33a uses `Peel(M)` (`|L_i| > 2D`, `m' = 3`, `L_max = 86`) + BCIKS20 Thm 6.2; Round 34 uses 20-bit PoW (`M_pow = 2^27` cap) and `t = 52` queries (`kappa_v <= 963`) | Custom `Peel(M)` + single-oracle BCS + PoW layer outside 2023/1784; gated on Gate G1. |
| Disjoint hash families | Compiler QRO `H: {0,1}^* -> {0,1}^{1536}` via `3 × SHA-512` (FIPS 180-4, 512-bit internal state, fixed-length 8-byte tags); in-circuit tree/notes use FIPS 202 `SHAKE256` (`c = 512` bits, all inputs `<= 135` B, 1 perm/call) | Disjoint SHA-2 vs Keccak-f[1600] avoids algebraic hash exposure and cross-layer collisions. |

**Why These Primitives Beat Rejected Alternatives:**
- *SHAKE256 in binary-field Binius vs. Poseidon/Poseidon2 in prime-field STARKs:* Algebraic hashes face active Graeffe root-finding and Grobner basis attacks. Institutional custody requires conservative NIST hashes (FIPS 202 SHAKE256), which arithmetize natively in `GF(2)`.
- *Specialized payment circuit vs. general-purpose zk-STARK VM (Ben-Sasson et al., ePrint 2018/046):* A general AIR VM adds >10× trace overhead for a fixed 2-in/2-out SHAKE256 payment, worsening client proving latency and proof size.
- *Stateless FIPS 204 ML-DSA-65 vs. stateful hash-based XMSS (`leanSig`):* Stateful signatures break catastrophically if a user restores a stale backup and reuses a one-time index. Stateless ML-DSA-65 supports deterministic seed recovery safely.

The M8 external audit package MUST include a line-by-line **Binius EUROCRYPT 2025 Deviation Matrix** mapping `binius_pcs.rs` and `binius_pcs.go` against ePrint 2023/1784 rev. 4.

### 1.2 Concrete Security Budget, Formal Verification Gate, and PCS Decision Record

**Status:** Exact rational bounds mechanized in `check_math.py` (`On main today`); Lean 4 IOP mechanization, external QROM closure, audit, and clean-room verifier are **Normative Mainnet Activation (M8 Gates G1–G3 — Non-Waivable)**.

**Post-Quantum Security Requirement (Derived from NIST PQC Standards):** NIST Post-Quantum Cryptography standards (FIPS 203/204/205) bound realistic quantum adversaries by `MAXDEPTH <= 2^64` sequential depth, with `Q = 2^80` parallel oracle evaluations as a standard conservative upper benchmark for Category 3–5 concrete security. Post Fiat therefore mandates **at least 128-bit post-quantum soundness (`<= 2^-128` extraction error) at `Q = 2^80`**, matching the 384-bit SHAKE256/`MT_1` BHT quantum collision ceiling (`~2^-139` at `Q = 2^80`). At an extreme hypothetical `Q = 2^96`, both the 384-bit BHT floor (`~2^-91`) and PFSH03's conditional extraction target (`2^-92.25`) fall below 128 bits due to the 384-bit hash width.

| Security Term | Pure IOP / Classical | Conditional QROM (`Q = 2^64`) | Conditional QROM (`Q = 2^80`) | Conditional QROM (`Q = 2^96`) | Current Status |
| --- | --- | --- | --- | --- | --- |
| Round 2 circuit batching (`N_C = 2,192,844`) | `<= 2^-356.51` | — | — | — | Exact rational; Lean 4 in G1a |
| Round 33a `Peel(M)` + BCIKS20 Thm 6.2 (`m' = 3`) | `<= 2^-305.79` | — | — | — | Unreviewed (`Crypto Spec App. A.1`); G1a |
| Round 34 queries (`t = 52`, + 20-bit PoW) | `<= 2^-282.31` (PoW: `2^-302.31`) | — | — | — | Exact rational; Lean 4 in G1a |
| Statistical HVZK (`Sim_IOP`, `Crypto Spec App. B.1`) | `<= 133/2^384 = 2^-376.94` | — | — | — | Unreviewed (`Crypto Spec App. B.1`); G1a |
| Multi-proof QROM ZK (`P = 2^32`, Thm 1B) | — | `<= 2^-150.60` | `<= 2^-150.60` | `<= 2^-150.60` | Dominated by `P × TV(Real_capped, Ideal)` |
| Single-oracle QROM extraction (Thm 2A) | Classical `<= 2^-238.31` (`Q = 2^64`) | `<= 2^-170.98` | `<= 2^-137.55` | `<= 2^-92.25` | **UNREVIEWED** (`Crypto Spec App. A.3`); G1b |
| Multi-proof QROM SE (Thm 2B, `P = 2^32, L = 2^16`) | — | `<= 2^-170.97` | `<= 2^-137.55` | `<= 2^-92.25` | **CONJECTURAL** (`Crypto Spec App. A.4`); G1b |
| 384-bit SHAKE256 / `MT_1` BHT collision | — | `~ 2^-187` | `~ 2^-139` | `~ 2^-91` | Ideal sponge / random-function sizing |
| Spend-authority theft (`R0-SpendAuth`) | FIPS 204 ML-DSA-65 EUF-CMA | NIST Level 3 | NIST Level 3 | NIST Level 3 | Enforced `On main today` (`b121df606`) |

**Why `R0-SpendAuth` Narrows—But Does Not Eliminate—the ZKP Blocker:** PFSH03 binds `pk_in0`/`pk_in1` (`pk_hash = SHAKE256(0x04 || pk_dsa)`, `A = SHAKE256(0x00 || pk_hash || r_pk)`) and external FIPS 204 ML-DSA-65 signatures into every spend, reducing note theft directly to ML-DSA-65 EUF-CMA rather than multi-proof simulation extractability (`Crypto Spec App. A.4`). However, **value conservation and Merkle inclusion** still rest entirely on straight-line QROM extraction soundness (`Theorem 2A` / `App. A.3`); an extraction flaw allows undetectable counterfeit minting of PFT or `pfUSDC`.

**PCS Decision Record — Why Peel-Binius Remains the Primary M8 Path Over WHIR/FRI:**

| Criterion | Peel-Binius (`Peel(M)`, Primary Path) | WHIR / FRI Replacement (Abort Contingency Only) |
| --- | --- | --- |
| Implementation & test status | **Built & verified (`On main today`)**: Rust prover/verifier, shared-author Go verifier, Z3 UNSAT + 3-way IR equality, M1–M7 fleet & R64 replay. | **Not built**: zero Rust/Go code or Z3/IR verification for the 447,014-row Keccak Chi circuit. |
| Proof size & verify time | **Measured:** 148.8 KB median (160 KB cap); 20.9 ms accelerated / 36.4–55.3 ms portable on EPYC. | **Unmeasured** for this ZK circuit; WHIR requires new ZK blinding rounds whose wire size and portable cost are unknown until built. |
| Audit & proof obligations | Requires auditing `Peel(M)` (`App. A.1`), ZK masking (`App. B.1`), and QROM BCS extraction (`App. A.3`). | Removes ONLY `App. A.1` (`Peel(M)`); **still requires** designing and auditing a brand-new ZK masking layer plus identical QROM BCS extraction bounds (`DFMS22a/b` / `CMS19`). |
| Schedule impact | Preserves M1–M7 code; critical path is G1a/G1b verification (target 6 months). | Resets M1–M8 completely (multi-quarter PCS rewrite, new ZK proofs, new vector suite, new audit). |

Because WHIR is neither built nor zero-knowledge out of the box—and still requires auditing custom ZK masking and QROM BCS extraction—Post Fiat commits decisively to **Peel-Binius as the primary M8 architecture** and gates activation on four non-waivable assurance deliverables (Gates G1–G3):

1. **G1a — Lean 4 Mechanization of the Finite-Field and IOP Layer (`T0` to `T0 + 6 months`):** Zero-`sorry` Lean 4 formalization (following Lean Ethereum / ArkLib blueprints) of tower irreducibility, `Peel(M)` stopping guard (`|L_i| > 2D`) and 4-line telescoping reduction to BCIKS20 Thm 6.2 (`Crypto Spec App. A.1`), the 34-round RBR state function and `Ext_IOP` (`App. A.2`), and `Sim_IOP` statistical HVZK (`App. B.1`). Only verbatim published BCIKS20 Thm 6.2 may be imported as an axiom.
2. **G1b — Independent Cryptographic Proof Closure of QROM Extraction (`App. A.3`) and `App. A.4` Scoping (`T0 + 2m` to `T0 + 6m`):** Independently peer-reviewed proof (plus Lean 4 verification of the operator-norm inequalities in Lemmas A.3.0–A.3.4) establishing straight-line QROM extraction error `<= 2^-128` at `Q = 2^80`, AND formal confirmation that PFSH03's external `R0-SpendAuth` eliminates consensus-critical reliance on conjectural `App. A.4` (or independent proof of `App. A.4` at `<= 2^-128`, `Q = 2^80`).
3. **G2 — Independent External Cryptographic Audit:** Unaffiliated external audit firm sign-off covering G1a/G1b, the Binius EUROCRYPT 2025 Deviation Matrix, `3 × SHA-512` QRO instantiation, `PFT-SH-L1-CONTEXT-V1`, the 160-bit Shield address boundary (below), PFSH03 spend-key unlinkability (§5.3.1), and ML-KEM-1024 IK-CCA anonymity (§1.3).
   *160-Bit Shield Address Boundary:* Current L1 account addresses truncate `SHA3-384("postfiat.address.v1" || 0x00 || ml_dsa_65_pk)` to 20 bytes (160 bits), giving `O(Q^2 / 2^160) ≈ 2^-32` ideal quantum targeted second-preimage advantage at `Q = 2^64` on unbound addresses (`external-review-package.md`), mitigated after first spend by on-chain key pinning and raised to ~128 bits once 256-bit v2 addresses activate.
4. **G3 — Independent Clean-Room Verifier:** Because the Rust, Go, and Python implementations share authorship, a separate external team MUST build a third clean-room verifier (Zig, C, or independent Rust) solely from the frozen spec, passing 100% differential agreement with Rust and Go on all PFSH03, L1 profile 1/2, rollover, and adversarial vectors.

**Complete Gate G1 Failure-Mode Contingency (`T0 + 6 months` Go/No-Go Review):** Gate G1 is never waived. At the 6-month review, one of three concrete rules governs any shortfall:

| Failure Mode at `T0 + 6m` | Committed Action | Schedule & Protocol Impact |
| --- | --- | --- |
| **1. Proofs hold on peer review, but Lean 4 mechanization (`G1a`) is unfinished** | Hold mainnet activation height `H` until `G1a` reaches zero `sorry`. | Zero wire or parameter change; launch date shifts until formal build is green. |
| **2. `Peel(M)` holds, but `App. A.3` constants loosen by `1–35` bits** (dropping `Q = 2^80` below 128 bits) | Tighten parameters in-place: raise `t` from `52` to `68` and `w_pow` from `20` to `24` bits (`~+89` bits IOP/PoW margin). | Wire grows by `~+23,600` B (`ARCHIVE_LIMIT` raised `160,000 -> 184,000` B; 4-proof block = `736,000` B); verify adds `~+6–8 ms` (re-qualified under G5); prover PoW adds `~1.5 s`. No circuit rewrite. |
| **3. `Peel(M)` (`App. A.1`) is refuted OR `App. A.3` loses `> 35` bits** | Abort Peel-Binius M8 candidate (`T0` schedule resets completely). | Launch a dedicated multi-quarter PCS replacement program (WHIR/FRI over `GF(2^384)` with newly audited ZK masking and QROM BCS bounds) and re-run full M1–M8 qualification before scheduling `H`. |

### 1.3 NIST FIPS 203 Final (ML-KEM-1024), FIPS 204, Envelope `V3`, and Side-Channel Gate

**Status:** `fips203 = 0.4.3`, `fips204 = 0.4.6`, and `V2` HMAC-SHA-384 KDF are `On main today`; ACVP/KAT CI, §7.2/§7.3 key checks, Envelope `V3` HKDF-SHA-384, IK-CCA review, and CT audit are **Normative Mainnet Activation (M8 Gates G2 and G6)**.

1. **Exact NIST Standards Pinning:**
   - **ML-KEM-1024** MUST conform strictly to **NIST FIPS 203 Final (August 13, 2024)** (`ek = 1,568` B, `dk = 3,168` B, `ct = 1,568` B, `ss = 32` B). FIPS 203 Draft (August 24, 2023) and pre-standard Kyber are forbidden. Pairing ML-KEM-1024 (Category 5) with ML-DSA-65 (Category 3) protects permanent on-chain ciphertexts against multi-decade harvest-now-decrypt-later attacks at only 2.0% of the 160,000 B archive cap.
   - **ML-DSA-65** MUST conform strictly to **NIST FIPS 204 Final (August 13, 2024)** pure mode with context `postfiat-l1-v2/tx/v1`.
   - **Supporting Standards:** FIPS 202 (SHAKE256), FIPS 180-4 (SHA-384, SHA-512), NIST SP 800-38D (AES-256-GCM), NIST SP 800-227 and RFC 5869 (KEM composition and HKDF-SHA-384).
2. **NIST ACVP / KAT CI Gate and Errata Audit:**
   - Cross-language CI (`crates/privacy_binius_wallet`, `go-verifier`, `crates/wallet_wasm`) MUST run official **NIST ACVP FIPS 203 Final ML-KEM-1024** vectors (deterministic KeyGen/Encaps, valid Decaps, implicit rejection, invalid encoding rejection) and **NIST ACVP FIPS 204 ML-DSA-65** vectors on every commit.
   - Before scheduling `H`, release engineering MUST publish a signed **NIST FIPS 203 Errata Verification Record** checking all pinned ML-KEM-1024 libraries against the active NIST CSRC FIPS 203 Errata spreadsheet (including the November 17, 2025 Planning Note).
3. **Standardized Envelope `V3` KDF (RFC 5869 HKDF-SHA-384):**
   - *On `main` today:* `payment.rs::derive_aead_key_nonce` already replaced the legacy key-in-middle SHA-384 hash with labeled `HMAC-SHA-384(ss, label || ct_kem || Coin_out)` (`V2`).
   - *Normative M8 Rule (Envelope `V3`):* Before mainnet activation, envelope derivation MUST migrate to standard **RFC 5869 HKDF-SHA-384** aligned with **NIST SP 800-227**, reusing the wallet's existing HKDF-SHA-384 code:
     ```text
     PRK    = HKDF-Extract-SHA384(salt = "PFT-SH-ENV-V3" || Coin_out[48], IKM = ss[32])
     OKM    = HKDF-Expand-SHA384(PRK, info = "PFT-SH-AEAD-V3" || ct_kem[1568] || Coin_out[48], L = 44)
     K_aead = OKM[0..32];  N_aead = OKM[32..44]
     ct_aead = AES-256-GCM-Encrypt(K_aead, N_aead, aad = Coin_out[48], pt = v_out_le64[8] || R_out[78])
     env    = ct_kem[1568] || ct_aead[102]   # 1,670 bytes total (unchanged)
     ```
   - *Rejected Alternative:* Retaining bespoke single-step HMAC-SHA-384 (`V2`), which widens audit scope and departs from SP 800-227 with zero performance or wire benefit.
4. **FIPS 203 Key Input Validation (`§7.2` and `§7.3`):**
   - *Gap on `main`:* `crates/types/src/pq_address.rs::decode` and `crates/wallet_wasm::pq_check_address` verify prefix (`pfpq1`), length (2,241 chars / 1,677 raw B), version (`0x01`), network SHA-384 digest, and 12-byte checksum, without checking ML-KEM modulus validity.
   - *Normative M8 Rule:* `pq_address::decode`, `pq_check_address`, and pre-encapsulation paths MUST execute the full **FIPS 203 §7.2 Encapsulation Key Check** (`ByteEncode_12(ByteDecode_12(ek[0..1536])) == ek[0..1536]`, rejecting any 12-bit coefficient `>= q = 3329`). Wallet restore MUST execute the **FIPS 203 §7.3 Decapsulation Key Check** (`H(ek) == dk[3104..3136]` plus `(d, z)` regeneration match). CI MUST include negative tests with out-of-range `ek` coefficients inside validly checksummed `pfpq1` addresses.
5. **Deterministic `(d, z)` Derivation and Zeroization:**
   - Master wallet seeds MUST contain at least 384 bits from `OsRng` (SP 800-90A/B). Deterministic derivation of the 64-byte `(d, z)` ML-KEM-1024 seed via HKDF-SHA-384 (`salt = "postfiat/pq-wallet/v1/hkdf-salt"`) is REQUIRED for deterministic backup recovery. Every secret buffer (`seed`, `PRK`, `spend_secret`, `r_pk`, `(d, z)`, `dk_bytes`, `ss`, `K_aead`, `N_aead`, note openings) MUST implement `ZeroizeOnDrop` or explicit `Zeroize`.
6. **IK-CCA Recipient Anonymity and Constant-Time Audit (Gates G2 and G6):**
   - FIPS 203 standardizes IND-CCA2 confidentiality, NOT IK-CCA recipient anonymity under active scanning. Before mainnet activation: (a) Gate G2 MUST formally evaluate IK-CCA anonymity of FIPS 203 Final ML-KEM-1024 + Envelope `V3` under active scanning (`O_Scan`) and corruption (`O_Corrupt`); and (b) trial decryption MUST rely strictly on FIPS 203 implicit rejection without branching before AES-256-GCM tag verification, audited via `dudect` / `ctgrind` CI and an external side-channel review covering `fips203` decapsulation, `pftl_pq_walletd` field arithmetic (specifically eliminating `field.rs::kmul_portable`'s 512 KiB secret-indexed table lookups on portable prover builds), and SHAKE256 witness generation (Gate G6).
7. **Counterparty Delivery Receipts (M8) and Viewing Keys (v2 Extension):**
   - *Delivery Receipts (M8):* Because the ZKP binds `env0`/`env1` bytes without proving in-circuit decryptability, institutional wallets MUST support out-of-band signed delivery receipts (`{tx_digest, output_index, v_out, R_out, coin_out}`) verified locally against `H_Coin(A_recipient, v_out, R_out) == coin_out`.
   - *Viewing Keys (v2):* Regulated `pfUSDC` series requiring disclosure remain refused in M8. In v2, derivation label `postfiat/pq-wallet/v2/fvk` defines a protocol Full Viewing Key `(dk_scan, r_pk, pk_hash)` that scans outputs and derives spent nullifiers without holding `spend_dsa_seed`, paired with an auditable payment-disclosure proof.

---

## 2. Canonical Wire Format, L1 Profiles, and Versioned Aggregation Hook

### 2.1 Canonical `pq_payment_v1` Outer Wire and PFSH03 Inner Record (`outer_version = 0x01`)

**Status:** `On main today` (`crates/types/src/pq_payment.rs`, `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs`, `crates/privacy_binius/src/lib.rs`).

Every payment uses the binary `PFPQ` outer container encoded as padded standard base64 inside strict JSON (`#[serde(deny_unknown_fields)]`, `REQUEST_LIMIT = 1,048,576` B enforced before decoding). Multi-byte integers are little-endian. Decoders MUST check every length cap before allocating and require exact byte exhaustion with zero trailing bytes.

| Offset (Size) | Field | Normative Rule (`outer_version = 0x01`) |
| --- | --- | --- |
| `0..4` (4 B) | `magic` | Exact ASCII `"PFPQ"`. |
| `4` (1 B) | `outer_version` | `0x01` (unaggregated PFSH03). `0x02` reserved (§2.2). Unknown versions MUST fail closed. |
| `5` (1 B) | `profile` | `0x01` (all native PFT modes, or issued Shield); `0x02` (issued Internal or Exit). Issued Internal/Exit with `profile = 0x01` MUST be rejected. |
| `6` (1 B) | `mode` | `0x00` = `Internal` (`v_mint = 0, v_unshield = 0`); `0x01` = `Shield` (`v_mint > 0`); `0x02` = `Exit` (`v_unshield > 0`). |
| `7..55` (48 B) | `asset` | `0x00 * 48` for native PFT; exact 48-byte `pfusdc_source_series_id` for an enabled issued series. |
| `55..63` (8 B) | `epoch` | `u64` LE input tree epoch for `anchor`. Output epoch is derived strictly from finalized chain state. |
| `63..71` (8 B) | `public_fee` | `u64` LE public PFT fee. Nonzero iff `asset ≠ 0^48` and `mode == Shield`; MUST be `0` otherwise (including native PFT Shield). |
| `71` (1 B) | `auth_flag` | `0x01` iff `mode == Shield`; `0x00` otherwise. |
| `72..5,361` (5,289 B, opt.) | `deposit_auth` | Present iff `auth_flag == 0x01`: `payer_id` (20 B, nonzero), `sequence` (`u64` LE, `> 0`), `ml_dsa_65_pk` (1,952 B), `ml_dsa_65_sig` (3,309 B). |
| Remainder | `inner` | Exact `PFSH03\0\0` inner record (`14,170 <= len <= 150,998` B). |

**Inner `PFSH03\0\0` Record (14,170 B Fixed Prefix + Proof):**
`"PFSH03\0\0"` (8 B) `|| anchor` (48 B) `|| v_mint` (8 B) `|| v_unshield` (8 B) `|| unshield_dest` (32 B: `0^32` unless `Exit`, else `0^12 || account_id[20]`) `|| fee` (8 B, inner asset fee; `0` on issued Shield, `>= active_min_fee` on native Shield/Internal/Exit) `|| sn0` (48 B) `|| sn1` (48 B) `|| coin0` (48 B) `|| coin1` (48 B) `|| env0` (1,670 B) `|| env1` (1,670 B) `|| pk_in0` (1,952 B) `|| pk_in1` (1,952 B) `|| sig_in0` (3,309 B) `|| sig_in1` (3,309 B) `|| proof_len` (`u32` LE, `> 0`) `|| proof[proof_len]`.

**Exact Size Budget (`On main today`, PFSH03):**
- Unsigned inner header (`ENVELOPES_END 3,644 + 2 × 1,952`): `7,548` B.
- Inner fixed prefix (`7,548 + 2 × 3,309 + 4`): `14,170` B.
- Worst-case Peel-Binius proof (`59,916` fixed + `38,896` opened cols + `38,016` Merkle siblings): `136,828` B.
- `INNER_LIMIT`: `14,170 + 136,828 = 150,998` B.
- Worst-case signed L1 Shield (`72 + 5,289 + 150,998`): `156,359` B, leaving `3,641` B headroom inside **`ARCHIVE_LIMIT = 160,000` B** for batch framing and `PQ_REHEARSAL_ARCHIVE_OVERHEAD = 334` B.

**Transcript and Signature Domain Separation:**
1. Raw inner digest: `tx_ctx = SHA-384("PFT-SH-TXCTX-V3" || unsigned_header[0..7548])` (48 B).
2. L1 statement context absorbed before Round 1 (`PFS-STMT`): `SHA-384("PFT-SH-L1-CONTEXT-V1" || u64_le(len(chain_id)) || chain_id || genesis[48] || u32_le(protocol) || "PFT-PQ-SHIELDED-POOL-V1" || outer_unsigned_prefix || tx_ctx)`. Raw standalone fixture proofs MUST fail block validation on all non-fixture chains.
3. Per-input spend authorization (`R0-SpendAuth`, `slot in {0, 1}`): ML-DSA-65 over `SHA-384("PFT-SH-SPEND-AUTH-V3" || u8(slot) || SHAKE256(0x04 || pk_in) || statement_context)`.
4. Shield deposit authorization (`R0-Auth`, `mode == Shield` only): ML-DSA-65 over `"PFT-SH-MINT-AUTH-V2" || payer_id[20] || tx_ctx || u32_le(48) || statement_context`. Before signing (`sign_l1_shield`), the wallet MUST recompute both `coin_c` commitments and verify both locally sealed envelopes match `tx.env0/1`.

**Authenticated Binary Archival Storage (`On main today`):** `crates/storage/src/transactional.rs` and `crates/node/src/{storage_commit,batch_snapshot}.rs` store immutable binary payment bodies keyed by `postfiat.pq_payment.body.v1` digest rather than text JSON. Validators MUST possess and verify the body before voting, commit body and reference atomically (`redb` single transaction; file-backed store fsyncs body before reference), and export both in snapshots.

### 2.2 Reserved Aggregation Hook (`outer_version = 0x02`) and Post-Launch Scaling Path

**Status:** Fail-closed 2-byte wire hook reservation is **Normative Mainnet Activation (M8 Gate G4)**; the `pq_batch_v2` prover, verifier, and frozen batch schema are **Normative v2 Scaling Extension** (to be designed, audited, and benchmarked before governance height `H_agg`).

**What M8 Reserves (and What Stays Unfrozen Until v2):** Unaggregated PFSH03 payments cap M8 launch blocks at 4 proofs (`4 × 160,000 = 640,000` B). M8 reserves ONLY the fail-closed dispatch hook—byte 4 (`outer_version = 0x02`) followed by a 1-byte `verifier_id` slot (`0x02` = folded/recursive payment batch; `0x03` = future PQ signature-folded batch)—so validators reject `outer_version = 0x02` cleanly until `H_agg`, while guaranteeing that M3 depth-24 trees, `PqPair` deltas, nullifier/commitment indexes, and `state_commitment.rs` roots remain 100% unchanged across the upgrade.

**Post-Launch Decoupled Aggregation Direction (Unbuilt v2 Engineering Targets):** Aligned with Lean Ethereum's `pq-devnet-3/4/5` decoupled aggregator role, stateless untrusted aggregators collect valid `outer_version = 0x01` payments off the block-production critical path, fold or recursively prove their statements into one aggregate proof, and submit the batch to the proposer. Because `R0-SpendAuth` and `tx_ctx` bind every output commitment and envelope, aggregators cannot forge spends or alter outputs.

- **Illustrative Capacity Inside the Existing 640,000 B Block Cap (Stage v2a, Explicit ML-DSA-65 `SpendAuth`):** Stripping the `136,828` B individual Binius proof leaves `14,242` B per Internal/Exit (`72 + 14,170`) and `19,531` B per Shield (`14,242 + 5,289` deposit auth). If the unbuilt v2a folding/recursive verifier achieves an illustrative target budget of `<= 180,000` B per aggregate proof (verifying single-core in `<= 50 ms`, with explicit FIPS 204 ML-DSA-65 signatures verified natively in parallel), the existing 640,000 B block cap fits up to **32 Internal/Exit payments** (`32 × 14,242 + 180,000 = 635,744` B) or **23 Shield deposits** (`23 × 19,531 + 180,000 = 629,213` B), governed by the byte meter on mixed blocks. Exact v2a proof sizes, verification latency, and soundness proofs will be frozen in a dedicated v2 specification prior to `H_agg`.
- **Rejected Alternatives:** (1) Raising the unaggregated `0x01` cap to 16–32 proofs/block (rejected: 2.56–5.12 MB/block and >640 ms portable verification); (2) optimistic fraud-proof shielded batches (rejected: breaks instant BFT finality required for institutional `pfUSDC` custody).

---

## 3. Pool State, Asset Isolation, Accounting, and Consensus Rules

**Status:** `On main today` (`crates/node/src/{pq_pool_state,pq_payment_actions,state_commitment}.rs`, `crates/types/src/pq_tree.rs`, `crates/privacy_orchard`).

### 3.1 Per-Asset Trees, Reserve Accounting, and Supply Conservation

Because PFSH03 proves 66-bit integer conservation without an in-circuit asset tag, native PFT (`0x00 * 48`) and each enabled governed `pfUSDC` source series (`pfusdc_source_series_id`) operate in isolated depth-24 Merkle trees and reserve ledgers.

- **Justification:** Per-series trees guarantee strict supply conservation, enable inclusion-height enforcement of issuer pause, freeze, trustline authorization, and NAV-family issuance caps, and prevent cross-backing contamination. Trade-off: the public `asset` selector reveals which series moved, motivating mandatory per-issue thin-pool warnings (§5.3).
- **Atomic Reserve & Fee Accounting:** Each accepted action updates `reserve' = reserve + v_mint − v_unshield − inner_fee` using checked 128-bit intermediates.
  - **Native PFT (Profile 1 across all modes):** `Shield` debits the signed depositor by `v_mint`, sets `public_fee = 0`, pays `inner_fee >= active_min_fee` from the deposited/input value (`reserve` increases by `v_mint − inner_fee`), burns `inner_fee` once, and advances account sequence. `Internal` and `Exit` pay `inner_fee >= active_min_fee` from private notes (burned once) with no outer auth; `Exit` credits `unshield_dest` enforcing recipient-creation reserve rules.
  - **Governed `pfUSDC`:** `Shield` (Profile 1) debits public `pfUSDC` by `v_mint` (`inner_fee = 0`, full `v_mint` enters the pool), burns `public_fee` in PFT, and advances account sequence. `Internal` and `Exit` (Profile 2) set `public_fee = 0`, omit outer auth, leave account sequences untouched, and move `inner_fee` from private reserve to `collected_private_fees` of that exact source series. `Exit` requires an eligible existing account and authorized, unfrozen trustline; exits MUST NOT mint as issuer or widen limits.
  - **Global Supply Conservation:** `state_commitment.rs` includes both live PQ reserve and `collected_private_fees` in `global_issued_asset_supply`, NAV-family cap checks, and custody inventory (counted once). For native PFT across the live ledger, `public_pft + orchard_pft_reserve + fastlane_pft_reserve + pq_live_reserve + cumulative_burned_fees == genesis_supply` holds at every certified block (in isolated M4 tests where Orchard and FastLane start empty, this reduces to `public + pq + burned == 1,000,000,000`). Issues whose policy requires unsupported disclosure are refused for both `Shield` and `Exit` until v2 viewing keys activate.

### 3.2 Depth-24 Tree, Dual-Anchor Rollover, State Commitments, and Orchard Isolation

- **Tree & R1–R6 Execution:** Depth-24 FIPS 202 SHAKE256 tree (`48`-byte nodes, `EMPTY[0] = 0^48`, capacity `16,777,216` leaves = `8,388,608` tx; ~97.1 days at 1 tx/s or ~12.1 days at 8 tx/s). Validators verify R1–R6 against the ordered execution overlay before publishing any delta: retained anchor in `(asset, read_epoch)`, distinct globally fresh nullifiers (including dummies), distinct nonzero globally fresh output commitments, valid flows/proof/signatures, and room for two leaves (`count + 2 <= 2^24`). Both outputs append in wire order; only the post-pair root enters the 256-root sliding window.
- **Dual-Anchor Rollover:** At `16,777,216` leaves, consensus freezes the tree (keeping its terminal root spendable indefinitely) and opens an empty successor (`epoch + 1`). Inputs MAY use any retained historical root while outputs ALWAYS append to the writable epoch. Cross-epoch consolidation uses a 1-real + 1-dummy self-payment. Rollover never resets nullifiers, commitment uniqueness, or reserves.
- **State Commitments & Snapshots:** `state_commitment.rs` commits tagged per-tree frontiers/counts, retained roots, `serial_index_root`, `commitment_index_root`, `output_index_root` (covering `ciphertext_digest`), reserves, and cumulative flows without full-history rehashing. Snapshot import stages data, rebuilds derived indexes from immutable `PqPair` pages, and verifies all roots against a certified snapshot point. Arbitrary JSON anchors or occupancy overrides MUST be rejected.
- **Orchard Coexistence:** `ShieldedState.orchard` and `ShieldedState.pq` remain strictly isolated across pool IDs, roots, keys, and scan routes. Migration requires two explicit user-authorized transactions (`Orchard exit -> finality -> PQ Shield`) with visible linkability warnings and zero automatic re-shield retry after uncertain finality.

---

## 4. Governance, Two-Tier Circuit Breaker, and Wind-Down State Machine

### 4.1 Two-Tier Circuit Breaker and Per-Asset Independence

**Status:** Two-tier breaker is `On main today` (`crates/types/src/shielded_bridge_governance.rs`); per-asset schedule isolation and `MAX_PQ_INNER_FEE` bound are **Normative Mainnet Activation (M8 Gate G7)**.

- **Tier 1 — Standard Pool Pause (`value = 0`):** Immediately halts `Mode::Shield` and `Mode::Internal` while keeping **`Mode::Exit` OPEN**, guaranteeing holders can redeem during operational pauses.
- **Tier 2 — Bounded Emergency Exit Freeze (`pq_exit_freeze_until_v1`):** Halts `Mode::Exit` through inclusive height `value` (`0` lifts early). Protocol-enforced bounds: (1) `value <= inclusion_height + MAX_PQ_EXIT_FREEZE_BLOCKS` (`604,800` blocks, ~7.0 days at 1 s blocks), making indefinite exit freezes protocol-impossible; and (2) elevated supermajority `pq_exit_freeze_quorum(n) = min(floor(5n / 6) + 1, n)` (6/6 on 6 validators; 14/16 on 16 validators).
- **Per-Asset Schedule Isolation (M8 Gate G7):** On `main`, `pq_payment_rehearsal_v1` shares one activation value across PFT and the rehearsal `pfUSDC` series. Mainnet consensus MUST key schedules per asset (`pq_pool_schedule_v2:<asset_id>[:fee:<atoms>]`) so pausing one `pfUSDC` series NEVER pauses PFT or unrelated `pfUSDC` issues.
- **Governance Floor & Fee Bounds:** Fee-carrying schedules, collector withdrawals, exit freezes, and pauses during active priced schedules MUST carry validator signatures meeting the historical registry threshold at inclusion (verified over certified history). Mainnet governance MUST enforce `0 <= F <= MAX_PQ_INNER_FEE` (`10^9` atoms) at amendment validation, eliminating pathological `u64::MAX` stranding. While a priced schedule is active, every PQ body MUST execute inside an atomic batch across proposal, vote, and replay.

### 4.2 Consensus-Enforced Route-Expiry and Collector Wind-Down State Machine

**Status:** Operator constraint `On main today`; consensus-enforced state machine is **Normative Mainnet Activation (M8 Gate G7)**.

On `main`, the bridge route selector inspects only governance and block height (`H_expire`), allowing an expiring route to strand exits or collector custody and allowing positive fee `F` to strand sealed-epoch dust (`<= F`). Mainnet consensus MUST enforce a four-phase wind-down state machine for every governed `pfUSDC` source series:

1. **Phase 1 — Ingress Close (`H_close`):** Governance schedules `pq_pool_winddown_v2:<series_id>` guaranteeing at least `W_drain = 604,800` open-exit blocks (~7 days) before retirement `H_expire`. At `H_close`, `Mode::Shield` closes permanently for that series while `Mode::Internal`, `Mode::Exit`, and collector withdrawals remain open.
2. **Phase 2 — Zero-Fee Exit Window & Exit-Freeze Clock Pause:** During wind-down, consensus sets the series `Mode::Exit` inner fee to `F_exit = 0`, making every note `>= 1` atom individually exitable even from sealed epochs. Any active `pq_exit_freeze_until_v1` pauses the `W_drain` countdown block-for-block; consensus MUST extend `H_expire` so holders receive at least `604,800` blocks with `Mode::Exit` open before retirement can proceed.
3. **Phase 3 — Collector Drain (`pq_private_fee_withdraw_v2:<series_id>:<recipient>`):** Governance withdraws `collected_private_fees` to an eligible trustline using a full `u64` amount (replacing rehearsal's `u32` chunking limit).
4. **Phase 4 — Route-Retirement Lock and Funded Claim Escrow (`UnclaimedSeriesClaim`):** Consensus MUST preserve redemption-only route validity past `H_expire` (including across empty blocks) while `reserve > 0` or `collected_private_fees > 0`. A route retires only when:
   - *Clean drain:* `reserve == 0` and `collected_private_fees == 0` at a finalized tip; OR
   - *Funded forced-reclaim decree (strictly after `>= 604,800` open-exit wind-down blocks):* An elevated supermajority (`pq_exit_freeze_quorum`) submits `pq_series_reclaim_escrow_v1(series_id, funding_account, settlement_asset, num, den)`. Consensus atomically verifies `funding_account` holds at least `required = ceil(reserve * num / den)` of `settlement_asset` (either the active successor `pfUSDC` series or native PFT), debits `required` into the consensus-owned `UnclaimedSeriesClaim[series_id]` escrow (failing atomically if underfunded), retires the old backing route, and preserves the frozen depth-24 roots and global `SpentSN` indefinitely. Returning holders submit a standard zero-fee `Mode::Exit` against the frozen root; consensus verifies R1–R6, inserts `sn0`/`sn1` into `SpentSN` (preventing double claims), debits `UnclaimedSeriesClaim[series_id]`, and credits `floor(v_unshield * num / den)` of `settlement_asset` to `unshield_dest`.

### 4.3 Upgrade Compatibility

**Status:** Fail-closed upgrade behavior verified `On main today` (M8 rehearsal record); final two-binary verification on release commit is **Normative Mainnet Activation (M8 Gate G8)**.

Governance amendment kinds are a closed list in `crates/consensus_cobalt/src/internal_validation.rs`; older binaries halt cleanly (`unsupported governance amendment kind`) rather than diverging. Validators MUST install the M8-qualified binary and confirm identical historical replay before governance signs `H`. Before `H`, validators MUST reject any entire block carrying a `pq_payment_v1` action. Retired profile-1 rehearsal archives stay restricted to their original decoders and MUST NOT enter mainnet genesis.

---

## 5. Admission Control, Wallet Operations, and Privacy Threat Model

### 5.1 Admission Control, Capability-Gated Receipts, and Bounded Relay Storage

**Status:** Semaphores, abortable verification, and statement reservations are `On main today`; capability-gated node receipts and bounded relay stores are **Normative Mainnet Activation (M8 Gate G7)**.

- **DoS Isolation (`On main today`):** `crates/node/src/pq_payment_actions.rs` separates `CONSENSUS_VERIFIERS` (`PQ_REHEARSAL_PROOFS` slots) from `ADMISSION_VERIFIERS` (`max(1, PQ_REHEARSAL_PROOFS / 2)` slots) so RPC traffic cannot starve block voting. `verify_l1_abortable` checks ML-DSA-65 signatures and 20-bit PoW before Binius proof evaluation and supports cooperative `AtomicBool` cancellation.
- **Statement Reservation (`On main today`):** Admission reserves a hash of the canonical unsigned statement (independent of proof/signature randomness or JSON spelling), both nullifiers, both output commitments, and Shield `(account, sequence)`. Queue TTL is 64 blocks. Every RPC, gateway, peer, CLI, and legacy route shares one consensus verifier and allowlist.
- **Capability-Gated Node Receipt RPC (M8 Gate G7):** On `main`, any caller with admission RPC access and an `intent_id` can read the full node record. For mainnet, `private_action_submit` MUST bind a 48-byte `capability_hash = SHA-384("postfiat.pq.receipt-cap.v1" || cap[32])` registered via `authorize`, and `private_action_receipt` MUST require the matching 32-byte `cap` to return stored wire bytes or metadata. Unauthenticated lookups MAY return only `{finalized: bool, height: Option<u64>}`.
- **Bounded Relay Store (M8 Gate G7):** Gateway and node stores for unfinished `authorize` registrations MUST cap pending entries at 10,000 rows with a 24-hour TTL for unsubmitted registrations, reclaiming expired unsubmitted rows deterministically while NEVER evicting admitted or chain-uncertain bindings.

### 5.2 Wallet State Machine, Single-Writer Handoff, and Unconfirmed Payments

**Status:** Encrypted storage, pending phases, shared-input replacement, and browser bridge are `On main today`; exclusive `flock` locking and journal epoch fencing are **Normative Mainnet Activation (M8 Gate G7)**.

- **Storage & Sync (`On main today`):** Wallet files live in owner-only directories (`0700`, `O_NOFOLLOW`, `nlink == 1`), AES-256-GCM encrypted under an external 32-byte wrapping key. Secrets, witnesses, note indexes, and scan/spend keys MUST NOT be sent to any gateway or validator. Wallets pin finalized output pages to one certified `(height, block_hash, state_root)`, rebuild the tree locally, and accept an output iff FIPS 203 decapsulation + AES-256-GCM (AAD = `coin`) succeeds AND `H_Coin(A_self, v, R) == coin`.
- **Unconfirmed Payments & Replacement:** Payments follow `Prepared -> Submitted -> Final | Replaced`, saving proof bytes and reservations before first send. Repeating `(recipient, asset, amount)` defaults to identical-byte retry or explicit shared-input replacement (`--replace HASH`, or `--replace HASH --also-replace HASH` to jointly recover two reservations, retaining one real input per parent so consensus nullifier rules settle at most one attempt). Independent same-asset orders require `--different-payment`. `Shield` retries identical bytes only. Retired profile-1 pending spends open under `LegacyPending` quarantine without resubmission.
- **Single-Writer Handoff (M8 Gate G7):** Seed-only recovery reconstructs finalized notes across rollovers but cannot recover in-flight proofs. `pftl_pq_walletd` MUST acquire an exclusive `flock` lock on the wallet directory and store a monotonic `journal_epoch` in encrypted backups; restoring a stale full backup MUST force a finalized chain resync before permitting new spends.

### 5.3 Observer Threat Model, Spend-Key Linkability, and Institutional Proving

| Party | Residual Observable Surface | Normative Mitigation |
| --- | --- | --- |
| **Chain observer** | Depositor account/amount (`Shield`), exit recipient/amount (`Exit`), `asset` selector, fee, height, epoch, `sn0`/`sn1`, `coin0`/`coin1`, and **`pk_in0`/`pk_in1`** (1,952 B ML-DSA-65 spend public keys in the clear on every PFSH03 spend). Sparse per-issue traffic enables timing/amount linkage. | Mandatory per-issue thin-pool warning (`"hidden, small pool"`) per [observer model](../privacy/observer-inference-model.md) and [privacy floors](../privacy/floor-calibration.md); randomized output slot order; latest finalized anchor default; **single-use `A_i` & two-mode KEM derivation (§5.3.1)**. |
| **Gateway operator** | Authenticated login, client IP, timing, exact action during request, depositor identity on `Shield`. | Independent random 32-byte receipt capability per payerless spend; no seed or witness leaves device. |
| **Connected validator** | Immediate peer IP, timing, pool/receipt reads. | Wallets fetch full public output ranges for all recipients; M8 capability-gated receipt RPC (§5.1). |

#### 5.3.1 PFSH03 Spend-Key Linkability Analysis and Two-Mode Wallet Derivation

**Status:** Linkability gap exists `On main today` (`payment.rs:305`); two-mode single-use `A_i` derivation is **Normative Mainnet Activation (M8 Gate G7)** and audited under **Gate G2**.

**Exact Leakage on `main` Today:** PFSH03 publishes `pk_in0` and `pk_in1` (1,952 B each) in the clear on every spend. On `main` (`payment.rs:305`), `spend_keypair_from_secret(&spend_secret)` derives one deterministic ML-DSA-65 public key per `(account, index)` receive address. Although `A = SHAKE256(0x00 || pk_hash || r_pk)` hides `pk_hash` at receive time (so spends do not link back to their earlier output commitments), **spending two notes received at the same address publishes the identical 1,952-byte `pk_in` twice, publicly linking those two spend transactions on-chain** (whereas dummy inputs generate fresh random keys).

**Normative M8 Mitigation (Zero Circuit Change, Explicit Privacy/Scan Trade-Off):** `crates/privacy_binius_wallet` MUST decouple the ML-KEM-1024 scanning key index (`kem_index`) from the per-note spend key index (`spend_index = 0, 1, 2, ...` under `"postfiat/pq-wallet/v1/spend"`), minting a fresh single-use `A_i` for **every invoice and every change output**, with two explicit wallet modes:

1. **Standard Mode (Default — On-Chain Spend Unlinkability, Fast Scanning):** All receive addresses in an epoch share one per-epoch ML-KEM key `ek_epoch` (`K = 1` scan key/epoch) paired with a fresh single-use `A_i`. Because `K = 1`, trial decryption runs ML-KEM-1024 + HKDF + AES-256-GCM **once per on-chain output** (preserving 4,722–6,683 outputs/s/core); `H_Coin(A_i, v_out, R_out) == coin_out` runs across the local `A_i` set ONLY after AES-256-GCM succeeds (`~1 µs`/check -> `< 1 ms` per 1,000 addresses). **Explicit Off-Chain Trade-Off:** Because `pfpq1(A_i, ek_epoch)` embeds the same 1,568-byte `ek_epoch` across invoices in that epoch, **two colluding payers who compare invoices off-chain can tell they paid the same recipient**.
2. **Counterparty-Isolated Mode (Institutional / Anti-Collusion):** Derives BOTH a fresh `A_i` AND a fresh `ek_i` per counterparty or desk (`K` active scan keys; linear scan cost `K × 26–37 s/core/day` at 1 tx/s—e.g., `K = 10` desks = `~4.3–6.2 min/core/day` on 1 core, or `< 32 s/day` across 12 cores). Colluding counterparties see statistically independent `A_i` and `ek_i` values and cannot correlate addresses off-chain or spends on-chain.
3. **Residual Static-Reuse Warning:** If a payer sends two payments to the exact same static `pfpq1` address without requesting a new invoice, spending both notes WILL publish the same `pk_in` and link those two spends. Wallets MUST display a static-reuse warning when any address receives `> 1` note, MUST NOT reuse a change `A_i`, and SHOULD sweep reused-address notes together in one 2-input spend when feasible.

**Institutional Delegated Proving (Normative v2 Extension):** Single-core PFSH03 proving takes ~24.6–28.2 s (`584,608 KiB` ≈ 571 MiB RSS) on EPYC (2.71 s on 16 threads), so `v1` runs `pftl_pq_walletd` locally while `crates/wallet_wasm` handles address checks and review. For enterprise treasury desks unable to install local native daemons, `v2` defines an opt-in private mTLS delegated prover: because PFSH03 separates `R0-SpendAuth` (ML-DSA-65) from Binius proof generation, the client HSM retains exclusive custody of spend private keys and signs `statement_context` only after verifying the returned proof and commitments locally (trusting the internal prover with note-value confidentiality, never spend authority).

---

## 6. Cross-Hardware Verification Gate and Performance Remediation Plan

**Status:** **Normative Mainnet Activation (M8 Gate G5 — Non-Waivable)**. Currently **OPEN / BLOCKING**.

### 6.1 Concrete Profiling and Remediation Plan for `< 50 ms` Portable Verification

All M5–M8 measurements on `main` ran on one shared AMD EPYC KVM guest. On warm single-action EPYC runs, portable Rust trailed accelerated Rust by **~11.7–13.0 ms** (`36.38` vs. `24.73` ms for PFT; `37.07` vs. `24.10` ms for `pfUSDC`), while M7/M8 shared-host portable reruns reached **50.23–55.32 ms** (5.3 ms over the 50.0 ms gate and 10.3 ms over the 45.0 ms CI headroom target). Closing Gate G5 requires two targeted engineering investigations before re-benchmarking:

1. **Profile and Optimize Portable `K_32`/`E_384` Arithmetic (`field.rs::kmul_portable`):** On `main` (`tools/pft-binius-shielded-pq/rust-prover/src/field.rs:27–30, 196–211`), `kmul_portable` indexes three L2-cache tables (`exp16` 256 KiB, `log16` 128 KiB, `mul_c32` 128 KiB = **512 KiB total**, 16× larger than a 32 KiB L1d cache), executing 9 lookups per `K_32` multiply and ~486 lookups per `E_384::mul`. Gate G5 MUST benchmark L1-resident branchless SWAR / bit-sliced `K_16`/`K_32` carryless multiplication and hoisted verifier scalar expansions against the current table implementation on isolated bare-metal x86-64 and ARM64 CPUs, adopting whichever portable path clears `<= 45.0 ms` p99 (while simultaneously eliminating secret-indexed table lookups on portable prover builds for Gate G6).
2. **Isolate the 4-Action Accelerated `pfUSDC` Anomaly (141–148 ms vs. 92 ms PFT):** In Annex A2.2, portable 4-action `pfUSDC` (`149.25` ms) nearly matched portable 4-action PFT (`142.56` ms, only a 6.7 ms difference), whereas accelerated 4-action `pfUSDC` (`141.92–147.94` ms across all four cells) jumped straight to portable latency rather than staying near accelerated PFT (`92.08` ms). Because a 45–50 ms state-layer overhead would have appeared in portable `pfUSDC` too (~188 ms), this pattern indicates either PCLMULQDQ dispatch failure or a KVM vCPU frequency/host artifact during the accelerated `pfUSDC` 4-action run. Gate G5 MUST assert hardware `pclmulqdq`/`pmull` dispatch explicitly in benchmark telemetry and confirm 4-action accelerated `pfUSDC` tracks 4-action PFT within 10% (`<= 105 ms` warm) on isolated bare metal.

### 6.2 Statistically Valid Cross-Hardware Benchmark Matrix and Zero-Flake CI

Before scheduling `H`, single-core full settlement verification (parse + ML-DSA-65 auth + Binius proof + state lookup + pair append + replicated root update against `>= 1,024` historical pairs, verifier cache cleared, 128 MiB cold eviction sweep) MUST pass **`N >= 1,000` samples per cell** (so p99 is the 10th-highest sample rather than a noisy maximum) on **dedicated bare-metal / isolated pinned cores** (`isolcpus` + `taskset`, fixed P-state, zero co-scheduled workloads):

| Target Platform (Isolated Core, `N >= 1,000`) | Consensus Runtime / Build | Single-Core Full Verify Gate | Client Proving / Scanning Gate | Status on `main` |
| --- | --- | --- | --- | --- |
| **AMD EPYC (x86-64, bare-metal)** | Rust accelerated (PCLMULQDQ) | `<= 35.0 ms` p99 / `<= 40.0 ms` max | `<= 4.0 s` multi-core / `<= 1 GiB` RSS | Shared KVM only |
| **AMD EPYC (x86-64, bare-metal)** | Rust **portable** (`--features portable`) | **`<= 50.0 ms` p99** / `<= 55.0 ms` max | N/A | **FAILING** (50.23–55.32 ms) |
| **Intel Xeon / Core (x86-64, bare-metal)** | Rust accelerated AND **portable** | **`<= 50.0 ms` p99** (both builds) | `<= 8.0 s` laptop multi-core / `<= 1 GiB` RSS | **UNMEASURED** |
| **ARM64 (Graviton3/4) & Apple Silicon (M1/M4)** | Rust NEON/PMULL AND **portable** | **`<= 50.0 ms` p99** (both builds) | `<= 8.0 s` laptop multi-core / `<= 1 GiB` RSS | **UNMEASURED** |
| **Shared-Author Go & Clean-Room Verifiers** | Accelerated (x86-64 / ARM64) | **`<= 50.0 ms` p99** (accelerated) | `>= 4,000` nonmatching outputs/s/core scan | Go ASM 36.32 ms (PFSH02); clean-room **NOT BUILT** |

*Reference Note on Go `-tags purego`:* Pure-Go is a non-consensus differential reference build (currently 71.50 ms median on PFSH02); Rust accelerated and Rust portable are the consensus validator runtimes bound to the hard `<= 50.0 ms` p99 gate. Wall-clock timing is never a consensus validity rule; deterministic block meters (`4` unaggregated proofs / `640,000` archived bytes in `outer_version = 0x01`) govern block validity.

**Zero-Flake Continuous Regression Harness (`pq-bench`):** Analogous to Lean Ethereum's `leanBench`, CI splits performance gating across two tiers so shared cloud runners never flake:
- **Shared PR Runners (Deterministic, Zero-Flake):** Run instruction-count regression checks (`iai-callgrind` / `perf stat`) on every PR touching `crates/privacy_binius`, `tools/pft-binius-shielded-pq`, or `crates/node/src/pq_*`, failing on `> 3%` instruction regression.
- **Dedicated Bare-Metal Release Runners (x86-64 + ARM64, Isolated Cores):** Run nightly and pre-merge release benchmarks (`N = 1,000` samples warm/cold), failing if portable Rust single-core p99 exceeds **`45.0 ms`** (10% headroom below the 50.0 ms gate).

---

## 7. Non-Waivable Mainnet Activation Gates (M8 Release Checklist)

Mainnet activation height `H` MUST NOT be proposed or signed until all eight gates below pass on the exact release commit. No gate is waivable. `T0` marks M8 Phase 1 engineering and formal-verification kickoff; individual DRI names are bound in the M8 release ticket at `T0`.

| Gate | Covers Blocker | DRI Role & Target Window | Non-Waivable Requirement & Verification Artifact | Status |
| --- | --- | --- | --- | --- |
| **G1 · Formal Soundness (G1a Lean 4 + G1b QROM)** | B1 | Cryptography Lead (`T0` to `T0 + 6m` Go/No-Go) | G1a: Zero-`sorry` Lean 4 proofs of `Peel(M)` (`App. A.1`), RBR (`App. A.2`), and HVZK (`App. B.1`). G1b: Independently peer-reviewed closure of `App. A.3` (`<= 2^-128` at `Q = 2^80`) and `App. A.4` scoping. Shortfall at `T0 + 6m` triggers the §1.2 contingency table (hold, parameter lift, or full PCS replacement reset). | **BLOCKING** |
| **G2 · External Crypto & IK-CCA Audit** | B1, B4, B5 | External Audit Lead (`T0 + 2m` to `T0 + 6m`) | Written sign-off with zero unresolved Critical/High findings covering G1a/G1b, Binius EUROCRYPT 2025 Deviation Matrix, `3 × SHA-512` QRO, `PFT-SH-L1-CONTEXT-V1`, 160-bit Shield address boundary, §5.3.1 spend-key unlinkability, and ML-KEM-1024 IK-CCA anonymity. | **BLOCKING** |
| **G3 · Clean-Room Third-Team Verifier** | B1 | External Verifier Contractor (`T0 + 2m` to `T0 + 5m`) | Third verifier built solely from frozen spec (Zig/C/independent Rust) passing 100% 3-way differential agreement with Rust and Go on all PFSH03, L1 profile 1/2, rollover, and adversarial vectors. | **BLOCKING** |
| **G4 · Aggregation Wire Hook Reservation** | B2 | Core L1 Lead (`T0` to `T0 + 1m`) | Fail-closed parser enforcement for reserved `outer_version = 0x02` and `verifier_id in {0x02, 0x03}` in Rust and Go (`l1_vectors.rs`, `l1_profile_test.go`). | **BLOCKING** |
| **G5 · Portable `<= 50 ms` p99 & 4-Action `pfUSDC` Fix** | B3 | Performance & Infra Lead (`T0` to `T0 + 3m`) | Benchmark and optimize `kmul_portable`; isolate and resolve the 141–148 ms accelerated 4-action `pfUSDC` anomaly; pass `N >= 1,000` bare-metal matrix (`<= 50.0 ms` p99 across AMD, Intel, ARM64, Apple Silicon) + laptop proving `<= 8.0 s` + bare-metal `pq-bench` CI (`<= 45.0 ms` p99). | **BLOCKING** |
| **G6 · FIPS 203 Final, Envelope `V3` & CT Audit** | B4 | Wallet Security Lead + External CT Auditor (`T0 + 1m` to `T0 + 5m`) | Official NIST ACVP/KAT ML-KEM-1024 & ML-DSA-65 vectors in Rust/Go/WASM CI; FIPS 203 §7.2/§7.3 key checks in `pq_address::decode` and restore + malformed-`ek` negative tests; Envelope `V3` HKDF-SHA-384 migration; signed NIST FIPS 203 Errata Record; `dudect`/`ctgrind` CI + external CT audit of `fips203`, `pftl_pq_walletd`, and `Zeroize`. | **BLOCKING** |
| **G7 · Governance, Wind-Down & Privacy Hardening** | B5 | Core L1 Lead + Wallet Lead (`T0` to `T0 + 3m`) | Per-asset schedules (`pq_pool_schedule_v2:<asset_id>`) + `MAX_PQ_INNER_FEE`; 4-phase consensus wind-down / route-expiry lock + `F_exit = 0` + exit-freeze clock pause + funded `UnclaimedSeriesClaim` escrow (§4.2); capability-gated `private_action_receipt` + bounded 10,000-entry relay store (§5.1); single-writer `flock`/`journal_epoch` (§5.2); two-mode single-use `A_i` derivation (§5.3.1). | **BLOCKING** |
| **G8 · Green Workspace CI & Final Rehearsal** | B6 | Release Manager (`T0 + 6m`+, after G1–G7 pass) | Green `cargo test --workspace --release --locked` (fixing the 3 external-lane fee assertions and default RPC signer-unit digest); two-binary fail-closed upgrade rehearsal; exact 1,734-block R64 replay (`c28eb872...`) and 6-validator fresh chain rehearsal on final release commit. | **BLOCKING** (rehearsal passed; workspace CI red) |

---

# Part II. Implementation Baseline, Benchmarks, and Historical Changelog

## Annex 1. Completed `main` Implementation Inventory (M1–M7)

All code below is implemented and tested on `public/superstructure/manifests` (rehearsal and `postfiat-wan-devnet-2` domains only).

| Milestone | Scope Built on `main` | Key Source Files | Primary Merge Tests |
| --- | --- | --- | --- |
| **M1 · Disposable Finality** | Deterministic single-threaded Rust verifier (`postfiat-privacy-binius`), precomputed field tables, portable/PCLMULQDQ backends, fixture voting and replay. | `crates/privacy_binius/src/lib.rs`, `tools/pft-binius-shielded-pq/{rust-prover,go-verifier}/` | `pq_payment_local_chain_tests.rs`, 7-stage `verify.sh` |
| **M2 · Wire & Binary Archive** | `pq_payment_v1` outer framing (`PFPQ`), PFSH03 inner reader, L1 transcript (`PFT-SH-L1-CONTEXT-V1`), binary payload storage (`redb` + file-backed fsync). | `crates/types/src/pq_payment.rs`, `crates/storage/src/transactional.rs`, `crates/node/src/{storage_commit,batch_snapshot}.rs` | `crates/privacy_binius/tests/l1_vectors.rs`, `go-verifier/l1_profile_test.go`, [l1-vectors](../../tools/pft-binius-shielded-pq/l1-vectors) |
| **M3 · Pool & Rollover** | Depth-24 SHAKE256 tree, R1–R6 execution, 256-root window, Dual-Anchor rollover at `16,777,216` leaves, incremental commitments, snapshot rebuild, R64 replay. | `crates/types/src/pq_tree.rs`, `crates/node/src/{pq_pool_state,state_commitment}.rs`, `crates/storage/src/pq_pool.rs` | `crates/node/src/tests/pq_pool_state.rs`, `tests/snapshot_deployment.rs`, 1,734-block R64 replay |
| **M4 · Multi-Asset Settlement** | Native PFT and governed `pfUSDC` Shield/Internal/Exit, Profile 2 payerless issued spends, `collected_private_fees`, NAV family cap accounting, `sign_l1_shield`. | `crates/node/src/pq_payment_actions.rs`, `crates/execution/src/{entrypoints,issued_asset_ledger_helpers}.rs` | `crates/node/src/tests/pq_payment_accounting.rs` (8-block conservation: PFT `1,000,000,000`; `pfUSDC` family `110` = `100` enabled series + `10` sibling series) |
| **M5 · Governance & Admission** | Height-gated activation, two-tier circuit breaker (`pq_payment_rehearsal_v1`, `pq_exit_freeze_until_v1`), deterministic proof/byte meters, separate consensus/admission semaphores, fail-fast `verify_l1_abortable`, statement reservations. | `crates/types/src/shielded_bridge_governance.rs`, `crates/node/src/{private_action_admission,private_action_rpc,pq_payment_actions}.rs` | `crates/node/src/tests/pq_payment_activation.rs`, `private_action_admission_tests.rs`, `tests/private_actions_gateway.rs` |
| **M6 · Native Prover & CLI** | Local prover daemon (`pftl_pq_walletd`), HKDF-SHA-384 derivation, `pfpq1` codec, AES-256-GCM wallet store, checkpointed scanning across rollovers, CLI. | `crates/node/src/bin/pftl_pq_walletd.rs`, [wallet guide](../../crates/privacy_binius_wallet/README.md), `crates/types/src/pq_address.rs`, `python/postfiat_rpc/pq_wallet.py` | [test_pq_wallet_cli.py](../../python/tests/test_pq_wallet_cli.py) (rollover restore, 89-request secret-leak check) |
| **M7 · Browser & Orchard** | Browser-to-daemon bridge, WASM address/review helper, thin-pool warnings, Orchard isolation and two-step public migration (`exit -> finality -> shield`). | `wallet-proxy/{private-actions,server}.js`, `crates/wallet_wasm/src/lib.rs`, `wallet-web/src/components/PqPayments.jsx`, `python/postfiat_rpc/pq_browser.py` | [test-pq-payments.mjs](../../wallet-web/scripts/test-pq-payments.mjs) ([thin-pool](../evidence/pq-private-payments-m7/thin-pool.png), [pending shield](../evidence/pq-private-payments-m7/migration-04b-await-shield-finality.png)) |

## Annex 2. Measured Rehearsal Benchmarks and Known Anomalies

### A2.1 PFSH03 Standalone Replay (`main`, commit `b121df606`)

Measured on the pinned Linux x86-64 AMD EPYC KVM host (`tools/pft-binius-shielded-pq/{bench_results.json,rust_1core_bench.json}`):

| Workload (PFSH03) | Threads | Median | p95 | Max | Wire / Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| Rust prove (10 trials) | 16 | 2,711.07 ms | 2,807.35 ms | 2,807.35 ms | 148,502–149,414 B (160,000 B cap) |
| Rust prove (10 trials) | 1 | 24,618.41 ms | 26,813.82 ms | 26,813.82 ms | Single-core daemon baseline |
| Rust verify (accelerated, 10 trials) | 1 | 20.89 ms | 31.98 ms | 31.98 ms | Standalone proof + `R0-SpendAuth` |

*Historical PFSH02 Go reference logs (`go_bench.log`, `go_purego_bench.log`, 138,508 B PFSH02 wire):* Shared-author Go PCLMULQDQ ASM measured 36.32 ms median / 38.78 ms p95 / 40.40 ms max (50 trials); Go `-tags purego` measured 71.50 ms median / 73.17 ms max (10 trials). PFSH03 Go re-qualification runs under Gate G5.

### A2.2 Historical M5–M8 Validator Settlement Measurements (Profile-1 Rehearsal Era)

Recorded on the shared AMD EPYC x86-64 KVM guest (32 MiB L3, Rust 1.95.0, 21 single-core samples/cell, 1,024 historical pairs, cache cleared, 128 MiB cold eviction sweep). Issued spends during M5 used superseded Profile 1 (public PFT payer). Full PFSH03 Profile 2 re-qualification on isolated bare-metal hardware (`N >= 1,000`) is required by Gate G5.

| Asset | Actions | Outcome | Accelerated warm (med / p95 / max ms) | Accelerated cold (med / p95 / max ms) | Portable warm (med / p95 / max ms) | Portable cold (med / p95 / max ms) |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| PFT | 1 | Accepted | 24.73 / 28.94 / 29.85 | 24.08 / 30.38 / 31.25 | 36.38 / 37.13 / 37.31 | 36.50 / 37.23 / 37.43 |
| PFT | 1 | Rejected | 23.84 / 24.21 / 24.23 | 24.96 / 33.75 / 35.98 | 36.21 / 37.15 / 37.38 | 36.55 / 38.11 / 41.87 |
| PFT | 4 | Accepted | 92.08 / 104.62 / 110.53 | 92.37 / 103.66 / 116.60 | 142.56 / 144.88 / 145.20 | 144.14 / 160.44 / 172.26 |
| PFT | 4 | Rejected | 92.42 / 96.56 / 102.21 | 92.67 / 104.29 / 109.64 | 147.39 / 154.24 / 154.77 | 147.49 / 154.02 / 155.19 |
| pfUSDC | 1 | Accepted | 24.10 / 27.90 / 27.98 | 24.44 / 28.26 / 28.40 | 37.07 / 42.77 / 44.60 | 38.17 / 44.51 / 45.31 |
| pfUSDC | 1 | Rejected | 23.92 / 27.67 / 27.79 | 29.64 / 40.11 / 40.25 | 36.62 / 42.10 / 43.95 | 37.29 / 42.64 / 44.31 |
| pfUSDC | 4 | Accepted | 141.92 / 144.69 / 147.18 | 141.35 / 156.30 / 156.74 | 149.25 / 155.12 / 155.47 | 151.80 / 158.13 / 160.37 |
| pfUSDC | 4 | Rejected | 146.27 / 169.02 / 169.61 | 147.94 / 156.79 / 157.29 | 151.60 / 155.30 / 155.46 | 143.58 / 151.75 / 152.27 |

- **Accelerated 4-Action `pfUSDC` Anomaly (141–148 ms vs. PFT 92–93 ms):** Portable 4-action `pfUSDC` (`149.25` ms) differs from portable PFT (`142.56` ms) by only 6.7 ms, whereas accelerated 4-action `pfUSDC` (`141.92–147.94` ms across all four cells) sits directly on top of portable latency. This rules out a 45 ms state-layer bottleneck and points to accelerated SIMD dispatch not engaging or a KVM vCPU frequency artifact during that sub-run; Gate G5 mandates explicit SIMD-dispatch telemetry on bare metal (§6.1).
- **Persistence, Memory, and Consensus Rounds:** Eight durable commits took 45.45 / 48.89 / 48.89 ms accelerated and 44.87 / 48.65 / 48.65 ms portable. Fresh `shield-batch-simulate` peak RSS was 16,532 KiB (1 action) and 18,196 KiB (4 actions). Six-validator rounds took 305.82 ms (ordinary) and 1,034.87 ms (4-proof block, within the 20,000 ms vote phase).
- **Failing Portable Latency Runs:** M7/M8 portable reruns on the shared host reached 54.28 ms p95 (M7), 50.23 ms and 55.32 ms per action (M8), and 129.47 ms max under load (M5 CPU 3), failing the 50.0 ms gate.
- **M6 Proving & Scanning:** Eight 1-core `pftl_pq_walletd` proofs took 25.783 s median / 28.222 s max (`584,608 KiB` ≈ 571 MiB peak worker RSS). Trial decryption ran at 4,722–6,683 nonmatching outputs/s/core (~26–37 s/core/day for 172,800 outputs at 1 tx/s, 2 outputs/tx, 1 scan key).
- **M7 Orchard Migration Record:** Chromium tests ([test-pq-payments.mjs](../../wallet-web/scripts/test-pq-payments.mjs)) finalized 10 actions across two validator stores. The 100 atoms of the enabled `pfUSDC` source series moved across public / PQ / Orchard (`31 / 60 / 9 -> 40 / 60 / 0 -> 31 / 69 / 0`, summing to `100` at every step), while the untouched 10-atom sibling `pfUSDC` series kept total `pfUSDC` family supply conserved at `110` (`max_supply = 110`). See the [browser wallet guide](../wallets/shielded-wallet.md#pfsh02-browser-wallet).

## Annex 3. Superseded Wire and Profile Changelog

| Era / Commit | Wire / Profile | Summary of Changes |
| --- | --- | --- |
| **M1–M7 Rehearsal** (`071b6dc461` – `f0a44680e6`) | `PFSH02\0\0`, Profile 1 (`ARCHIVE_LIMIT = 149,130` B, `INNER_LIMIT = 140,476` B, 4 proofs = `596,520` B) | Initial integration without per-input spend signatures; issued spends used public PFT fee payers; legacy SHA-384 envelope KDF; single-tier pool-wide pause. Retired for new submissions; historical archives require original decoders. |
| **`main` Today** (`b121df606`, 2026-11-26) | `PFSH03\0\0`, Profile 2 (`ARCHIVE_LIMIT = 160,000` B, `INNER_LIMIT = 150,998` B, 4 proofs = `640,000` B) | Added external FIPS 204 ML-DSA-65 `R0-SpendAuth` (`PFT-SH-SPEND-AUTH-V3`, `PFT-SH-TXCTX-V3`); moved issued Internal/Exit to payerless Profile 2 with `collected_private_fees`; upgraded envelope KDF to labeled `HMAC-SHA-384` (`V2`); added two-tier circuit breaker (`pq_exit_freeze_until_v1`, 7-day cap, `5n/6 + 1` quorum), fail-fast `verify_l1_abortable`, and separate consensus/admission semaphores. |
| **Normative M8 Target** (This spec, v2.0) | `PFSH03\0\0` + Envelope `V3` (HKDF-SHA-384) + reserved `outer_version = 0x02` | Hard-gates mainnet activation on 6-month Lean 4 IOP mechanization + QROM closure with full 3-case contingency (G1), external crypto/IK-CCA audit (G2), clean-room verifier (G3), `outer_version = 0x02` hook reservation (G4), portable `kmul_portable` profiling + 4-action `pfUSDC` SIMD check + `N >= 1,000` bare-metal matrix (G5), FIPS 203 Final ACVP/KAT + §7.2/§7.3 checks + Envelope `V3` + CT audit (G6), per-asset schedules + consensus wind-down / funded `UnclaimedSeriesClaim` escrow + capability receipts + two-mode single-use `A_i` spend keys (G7), and green workspace CI / final rehearsal (G8). |
