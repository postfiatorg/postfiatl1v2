# Post-Quantum Private Payments on Post Fiat L1 (PFSH03 / Binius-Shielded)

**Document Version:** v2.0 (Normative Mainnet Architecture & Release Specification) · **Date:** 2026-12-09
**Codebase Baseline (`On main today`):** `public/superstructure/manifests` (PFSH03 commit `b121df606`; workspace tip `09894edd2`)
**Companion References:** [Crypto Spec (`peel-binius-shielded-pq-payments.md`)](../security/peel-binius-shielded-pq-payments.md) · [Standalone replay tool](../../tools/pft-binius-shielded-pq/README.md) · [M8 external review package](../evidence/pq-private-payments-m8/external-review-package.md) · [M8 rehearsal record](../evidence/pq-private-payments-m8/rehearsal-record.md) · [Account roots spec](signatures-multischeme-v1.md)

## Status Labels and Normative Conventions

Every section in Part I carries one of three explicit status labels:

- **On `main` today:** Implemented and tested on `public/superstructure/manifests` for the rehearsal and `postfiat-wan-devnet-2` domains. Mainnet activation is absent.
- **Normative Mainnet Activation (M8 Gate):** Mandatory requirement that MUST be implemented, verified, and signed off before scheduling mainnet activation height `H`. Non-waivable.
- **Normative v2 Scaling Extension:** Post-launch wire and protocol upgrade (`pq_batch_v2`, viewing keys, institutional delegated proving) whose wire hook MUST be reserved in M8 so later activation requires zero state migration.

The key words `MUST`, `MUST NOT`, `REQUIRED`, `SHALL`, `SHALL NOT`, `SHOULD`, `SHOULD NOT`, `RECOMMENDED`, `MAY`, and `OPTIONAL` are interpreted per RFC 2119. Citations of `Crypto Spec App. A.1–A.4` and `B.1–B.2` refer to [peel-binius-shielded-pq-payments.md](../security/peel-binius-shielded-pq-payments.md). Supporting implementation records appear in Part II as **Annexes 1–3**.

## Executive Summary

Post Fiat L1 provides native, genesis post-quantum shielded payments for native PFT and explicitly enabled governed `pfUSDC` source series. Each payment proves integer value conservation and membership in a depth-24 NIST FIPS 202 SHAKE256 Merkle tree using a transparent binary-field multilinear polynomial commitment scheme over `GF(2^384)` adapting **Binius (Diamond & Posen, IACR ePrint 2023/1784, Rev. 4, EUROCRYPT 2025)**. Every spend carries external NIST FIPS 204 ML-DSA-65 authorization (`PFSH03`), and note openings are delivered non-interactively via NIST FIPS 203 Final ML-KEM-1024 and AES-256-GCM envelopes.

**Built on `main` today (Rehearsal & Devnet-2 Only):** Milestones M1–M7 run end-to-end on the disposable rehearsal chain and `postfiat-wan-devnet-2`, shipping PFSH03 per-input ML-DSA-65 spend authorization (`b121df606`), Profile 2 payerless issued spends, a two-tier governance circuit breaker (`pq_payment_rehearsal_v1`, `pq_exit_freeze_until_v1`), authenticated binary archival storage, Dual-Anchor depth-24 rollover, fail-fast abortable verification, separate consensus and admission semaphores, the local prover daemon (`pftl_pq_walletd`), Python CLI, browser bridge, and isolated Orchard coexistence.

**Normative Mainnet PCS Rule:** Mainnet consensus MUST NOT activate unreviewed or conjectural cryptographic proofs (`Peel(M)` `App. A.1`, unreviewed `App. A.3`, or conjectural `App. A.4`). The normative mainnet-eligible PCS baseline is **peer-reviewed Binius Rev. 4 Brakedown-RS proximity** (`t = 68` column openings, `ARCHIVE_LIMIT = 184,000` B, reducing proximity directly to published BCIKS20 Theorem 6.2 and ePrint 2023/1784 Rev. 4 without custom `Peel(M)` list-decoding; §1.2.1). The `Peel(M)` proximity optimization on `main` (`t = 52`, `ARCHIVE_LIMIT = 160,000` B) stays strictly quarantined to rehearsal and enters mainnet ONLY if an immediate 60-day external peer review (`Gate G0`) and Lean 4 IOP formalization (`Gate G1a`) validate it prior to activation.

**Six blockers currently hold mainnet activation:**

1. **B1 · Unreviewed soundness proofs & shared verifier authorship:** Rehearsal `Peel(M)` (`App. A.1`), custom ZK masking (`App. B.1`), QROM extraction (`App. A.3`), and multi-proof SE (`App. A.4`) lack external peer review and formal verification, and Rust, Go, and Python implementations share authorship.
2. **B2 · Unaggregated throughput & archive growth:** Individual payments occupy 148–184 KB archived, capping launch blocks at 3–4 proofs (`<= 640` KB) and producing up to 55.3 GB/day of raw proof bodies at sustained 4 tx/s unless proof-body pruning is enforced. M8 reserves the fail-closed `outer_version = 0x02` hook for post-launch decoupled aggregation.
3. **B3 · Failing portable latency, 4-action `pfUSDC` anomaly, and narrow hardware testing:** Portable single-core verification reached 50.23–55.32 ms on one shared AMD EPYC KVM guest against the 50.0 ms consensus release gate, accelerated 4-action `pfUSDC` matched portable timings (`141.35–147.94` ms vs. `92` ms PFT), and Intel x86-64, ARM64, and laptops remain unmeasured.
4. **B4 · Incomplete FIPS 203 Final alignment & side-channel audit:** Address decoding omits FIPS 203 modulus checks, NIST ACVP/KAT vectors and errata tracking are not gated in CI, the envelope KDF uses custom `HMAC-SHA-384` instead of `HKDF-SHA-384`, and ML-KEM-1024 IK-CCA anonymity plus constant-time execution remain unaudited.
5. **B5 · Operational, privacy, and governance gaps:** On `main`, PFSH03 publishes `pk_in0`/`pk_in1` without single-use spend keys (linking spends from reused addresses), one rehearsal schedule couples PFT and `pfUSDC` pauses, route expiry can strand exits or collector custody, sealed-epoch dust (`<= F`) can strand, and node receipt RPC exposes records by `intent_id` without capability checks.
6. **B6 · Red workspace CI gate:** Three external-lane fee assertions and the default RPC signer-unit digest failed in the M8 rehearsal candidate.

Part I defines the normative architecture, inline Binius Rev. 4 deviation matrix, concrete mainnet PCS parameters, and dependency-ordered release gates (`G0`, `Spec Freeze`, `G1–G8`). Part II records the verified `main` inventory, rehearsal benchmarks, and changelog.

## Glossary and Versioning Map

| Term / Symbol | Definition |
| --- | --- |
| **PFSH02 / PFSH03** | Inner shielded wire formats. PFSH02 (`PFSH02\0\0`, 149,130 B archive cap) lacked per-input spend signatures and is retired. PFSH03 (`PFSH03\0\0`, 160,000 B cap on `main`) adds per-input external FIPS 204 ML-DSA-65 spend authorization (`pk_in0/1`, `sig_in0/1`). |
| **L1 Profile 1 / Profile 2** | Outer L1 profiles. Profile 1 covers all native PFT modes and issued Shield deposits. Profile 2 covers issued Internal payments and Exits: pays the inner source-series fee to `collected_private_fees`, sets `public_fee = 0`, and omits outer account authorization. |
| **R0–R6** | Atomic ledger rules: R0 (`R0-Auth` depositor sig on Shield; `R0-SpendAuth` per-input ML-DSA-65 sigs); R1 canonical parse & retained anchor; R2 `sn0 ≠ sn1`; R3 global nullifier freshness; R4 distinct nonzero globally fresh output commitments; R5 disjoint edges (`v_mint = 0` or `v_unshield = 0`), checked `fee + v_unshield < 2^64`, valid ZKP; R6 room for two leaves (`count + 2 <= 2^24`) and atomic commit. |
| **Dual-Anchor Rollover** | Depth-24 SHAKE256 tree rollover (`2^24 = 16,777,216` leaves/epoch). Active trees retain a 256-root sliding window; full trees freeze with terminal roots spendable indefinitely while outputs append to an empty successor. Both real inputs share one anchor; cross-epoch consolidation uses a 1-real + 1-dummy self-payment. |
| **Rehearsal Domain / R64** | Non-production chains (`postfiat-pfsh02-m1-disposable`, `postfiat-wan-devnet-2`) isolated from mainnet; R64 is the retained 1,734-block validator-3 archive replayed byte-for-byte for backward compatibility. |
| **Peel(M), `m'`, `L_max`** | Rehearsal prototype's greedy RS list-decoding peel set (`|L_i| > 2D`) with Johnson parameter `m' = 3` and maximum list size `L_max = floor(sqrt(2 / rho)) = 86`. |
| **`H_C4`, `kappa_v`** | `H_C4` is the Round 34 compiler oracle call (`"PFS-C4  "`) grinding a 20-bit PoW nonce to derive column query indices. `kappa_v` is the maximum total verifier oracle queries per proof (`<= 963` at `t = 52`; `<= 1,219` at `t = 68`). |

| Layer | Identifier | Current Value (`main`) | Normative M8 / v2 Target |
| --- | --- | --- | --- |
| Specification | Document revision | v1 (PFSH02 journal) | **v2.0** (this document) |
| Outer L1 container | `PFPQ` `outer_version` | `0x01` (unaggregated) | `0x01` live at M8; `0x02` reserved (fail-closed) |
| Inner payment wire | Magic & `tx_ctx` tag | `PFSH03\0\0`, `PFT-SH-TXCTX-V3` | Frozen at `Spec Freeze` (Brakedown-RS or `Peel(M)`) |
| Stealth envelope KDF | Domain tag | `V2` (labeled HMAC-SHA-384) | **`V3`** (RFC 5869 HKDF-SHA-384, SP 800-227) |

---

# Part I. Normative Architecture and Mainnet Specification

## 1. Cryptographic Primitives, Binius Rev. 4 Conformance, and Formal Verification

### 1.1 Binary-Field Binius Architecture and Inline EUROCRYPT 2025 Rev. 4 Deviation Matrix

**Status:** Rehearsal parameters implemented `On main today`; normative deviation matrix audit is **Normative Mainnet Activation (M8 Gates G0 and G2)**.

Post Fiat adapts the binary-field multilinear polynomial commitment scheme of **Diamond and Posen, "Succinct Arguments over Towers of Binary Fields" (IACR ePrint 2023/1784, Revision 4, 2025-04-27, EUROCRYPT 2025, DOI `10.1007/978-3-031-91134-7_4`)**. Because standard Binius is a non-zero-knowledge SNARK for scaling proofs rather than a shielded payment protocol, the table below maps every PFSH03 component directly against Revision 4.

**Protocol Overview (Proofs in Companion Crypto Spec):** A payment witness encodes two 24-level SHAKE256 Merkle paths, note commitments, nullifiers, dummy flags, and a 66-bit conservation adder across `447,014` active bit rows in 5 bit-arrays (`B_0..B_4`), using only the five Keccak Chi monomials as quadratic gates. The prover encodes `163` active `K_32` rows (`140` witness + `23` ZK masking rows) and `2` `E = GF(2^384)` blinding rows as degree-`< 565` Reed-Solomon codewords over coset `|L| = 2^21`, commits all columns in one height-21 Merkle tree `MT_1`, and executes a 34-round Fiat-Shamir IOP (`19` Sumcheck-1 rounds, Deg-2 hiding, Ring-Switch, `8` Sumcheck-2 rounds, proximity/opening rounds, and `H_C4` 20-bit PoW selecting column openings).

**Inline Binius EUROCRYPT 2025 (Rev. 4) Deviation Matrix:**

| Binius Rev. 4 Component | PFSH03 Implementation (`binius_pcs.{rs,go}`, `circuit.{rs,go}`) | Conformance Status & Audit Obligation |
| --- | --- | --- |
| **Binary field tower** | `GF(2) ⊂ K_16 ⊂ K_32 ⊂ E = GF(2^384)`: `K_16 = GF(2)[x]/(x^16+x^5+x^3+x+1)`, `K_32 = K_16[Z]/(Z^2+Z+x^11)`, `E = K_32[Y]/(Y^12+Y^3+Y+0x00010002)`. | **Aligned.** Zero embedding overhead; Rabin irreducibility verified across `d in {1,2,3,4,6}` in `check_math.py`. |
| **Small-field packing & Ring-Switch** | 512 `K_32` columns (`|H| = k = 512`), 3D-Karatsuba Ring-Switch verifier (`13,122` vs. `143,360` naive `E::mul`s per `Crypto Spec §2.3`), differential-tested against the naive bilinear sum. | **Aligned** structurally; 5 Ring-Switch ZK mask rows audited under G0/G2. |
| **HyperPlonk & Lasso arithmetization** | **Omitted.** Fixed `447,014`-row 5-column Chi-only Keccak circuit (`56` single-perm `Keccak-f[1600]`, `9,216` Chi-mux, `6,144` sibling, `448` `is_dummy`, `258` 66-bit adders; `N_C = 2,192,844` constraints batched by single `alpha in E`). | **Justified Deviation:** Eliminates general-VM lookup/permutation overhead on a fixed payment relation. Verified via Z3 5.4.1 UNSAT + 3-way IR check (`verify_circuit_equivalence.py`). |
| **Zero-knowledge blinding (absent in Binius Rev. 4)** | Adds `53` uniform `K_32` randomizers vanishing on `H` (`D = 565`, `|L| = 2^21`, `rho = 565/2^21 = 2.69413 × 10^-4`), `23` masking rows (`16` `MASK2_ROWS` + `5` RS + `2` SC), and `2` `E` rows (`B_pcs`, `B_prox`); `G_1` rank `58/58`, SC2 rank `17/17`. | **Custom Extension:** Unreviewed `Sim_IOP` (`App. B.1`) and capped-PoW ZK (`Thm 1B`); MUST pass G0, G1a, and G2 before mainnet. |
| **Brakedown-RS PCS proximity** | **Normative Mainnet Baseline (§1.2.1):** Peer-reviewed Binius Rev. 4 Brakedown-RS proximity (published BCIKS20 Thm 6.2 directly, `t = 68`). **Rehearsal Prototype (`main`):** Custom `Peel(M)` (`t = 52`, `App. A.1`). | **Conforms to Rev. 4 by Default:** Mainnet ships peer-reviewed Brakedown-RS unless `Peel(M)` clears G0 peer review AND G1a Lean 4 mechanization (§1.2). |
| **Compiler QRO & in-circuit hash** | Compiler QRO `H: {0,1}^* -> {0,1}^{1536}` via `3 × SHA-512` (FIPS 180-4, 512-bit state, fixed 8-byte prefixes); in-circuit tree/notes use FIPS 202 `SHAKE256` (`c = 512` bits, inputs `<= 135` B, 1 perm/call). | **Justified Disjoint Hash Design:** Avoids algebraic hash exposure (Poseidon/Poseidon2); single-oracle QROM extraction (`App. A.3`) gated on G0/G1b/G2. |

**Why These Primitives Beat Rejected Alternatives:**
- *Binary-field SHAKE256 vs. prime-field STARK / algebraic hashes:* Algebraic hashes (Poseidon/Poseidon2) face active Graeffe and Grobner-basis cryptanalysis, while arithmetizing 56 `Keccak-f[1600]` permutations in a prime-field AIR requires ~2.15 million explicit bit-booleanity constraints (`56 × 24 × 1,600`) on top of round constraints. Binary-field Binius enforces booleanity structurally in `GF(2)` via `K_32` subfield packing.
- *Stateless ML-DSA-65 vs. stateful XMSS (`leanSig`) and stateless SLH-DSA:* Stateful XMSS fails catastrophically if a wallet restores a stale backup and reuses a one-time index. Stateless SLH-DSA-SHA2-256s (used for offline account roots in [signatures-multischeme-v1.md](signatures-multischeme-v1.md)) requires `29,792` B and `~783 ms` software signing per signature; two SLH-DSA spend signatures would add `59,584` B (37% of the archive cap) and `~1.57 s` signing time per payment. ML-DSA-65 (`3,309` B, `< 1 ms` verify) fits L1 payment budgets while keeping deterministic backup recovery safe.

### 1.2 Concrete Security Budget, Mainnet Brakedown-RS Baseline, and Gate G0 Selection Rule

**Status:** Exact rational bounds mechanized in `check_math.py` (`On main today`); `Gate G0`, `Spec Freeze`, `G1a/G1b`, `G2`, and `G3` are **Normative Mainnet Activation (Non-Waivable)**.

**Post-Quantum Security Floor (`Q = 2^80` Derivation):** NIST FIPS 203/204/205 Category 3–5 concrete security bounds realistic quantum adversaries by `MAXDEPTH <= 2^64` sequential depth, with `Q = 2^80` parallel quantum oracle evaluations as the upper query benchmark matching PFSH03's 384-bit SHAKE256/`MT_1` BHT collision bound (`O(Q^3 / 2^384) ≈ 2^-139` at `Q = 2^80`, crossing `2^-128` near `Q = 2^83.7`). Mainnet activation MUST prove **at least 128-bit total post-quantum extraction soundness (`<= 2^-128`) at `Q = 2^80`**. In the table below, QROM compiler rows list the **compiler-only** extraction error conditional on an ideal oracle; end-to-end ledger soundness is the sum `eps_compiler + eps_BHT` (for example, at `Q = 2^96`: `2^-92.25 + 2^-91 ≈ 2^-90.5`, bounded by the 384-bit digest width; exceeding 128 bits at `Q = 2^96` would require a future 512-bit epoch under `outer_version >= 0x03`).

| Security Term | Pure IOP / Classical | Compiler-Only QROM (`Q = 2^64`) | Compiler-Only QROM (`Q = 2^80`) | Compiler-Only QROM (`Q = 2^96`) | Status on `main` |
| --- | --- | --- | --- | --- | --- |
| Round 2 circuit batching (`N_C = 2,192,844`) | `<= 2^-356.51` | — | — | — | Exact rational; G0 & G1a |
| Round 33a proximity (`m' = 3`, BCIKS20 Thm 6.2) | `<= 2^-305.79` | — | — | — | Mainnet: Rev. 4 Brakedown-RS; Rehearsal: `Peel(M)` (`App. A.1`) |
| Round 34 queries (`t = 52` + 20-bit PoW) | `<= 2^-282.31` (PoW: `2^-302.31`) | — | — | — | At `t = 68` + 20-bit PoW: `<= 2^-389.17` |
| Statistical HVZK (`Sim_IOP`, `App. B.1`) | `<= 133/2^384 = 2^-376.94` | — | — | — | Unreviewed (`App. B.1`); G0 & G1a |
| Multi-proof QROM ZK (`P = 2^32`, Thm 1B) | — | `<= 2^-150.60` | `<= 2^-150.60` | `<= 2^-150.60` | Dominated by `P × TV(Real_capped, Ideal)` |
| Single-oracle QROM extraction (Thm 2A) | Classical `<= 2^-238.31` (`Q = 2^64`) | `<= 2^-170.98` | `<= 2^-137.55` | `<= 2^-92.25` | **UNREVIEWED** (`App. A.3`); G0 & G1b |
| Multi-proof QROM SE (Thm 2B, `P = 2^32, L = 2^16`) | — | `<= 2^-170.97` | `<= 2^-137.55` | `<= 2^-92.25` | **CONJECTURAL** (`App. A.4`); G0 scoping |
| 384-bit SHAKE256 / `MT_1` BHT collision (`eps_BHT`) | — | `~ 2^-187` | `~ 2^-139` | `~ 2^-91` | End-to-end bound adds `eps_BHT` |
| Spend-authority theft (`R0-SpendAuth`) | FIPS 204 ML-DSA-65 EUF-CMA | NIST Level 3 | NIST Level 3 | NIST Level 3 | Enforced `On main today` (`b121df606`) |

**Why `R0-SpendAuth` Narrows—But Does Not Waive—ZKP Soundness:** PFSH03 binds `pk_in0`/`pk_in1` (`pk_hash = SHAKE256(0x04 || pk_dsa)`, `A = SHAKE256(0x00 || pk_hash || r_pk)`) and external ML-DSA-65 signatures into every spend, reducing note theft directly to FIPS 204 EUF-CMA rather than conjectural multi-proof simulation extractability (`App. A.4`). However, **value conservation and Merkle inclusion** still depend entirely on straight-line QROM extraction soundness (`Theorem 2A` / `App. A.3`); an extraction flaw allows undetectable counterfeit minting of PFT or `pfUSDC`.

#### 1.2.1 Normative Mainnet Baseline: Peer-Reviewed Binius Rev. 4 Brakedown-RS PCS (`Path C`)

**Status:** **Normative Mainnet PCS Baseline** (executed at `Spec Freeze` unless `Peel(M)` clears `Gate G0`).

To guarantee a mainnet-eligible PCS backed by peer-reviewed literature—without rewriting the 447,014-row Keccak Chi circuit or introducing an unrelated scheme like WHIR—Post Fiat defines the exact **Binius Rev. 4 Brakedown-RS PCS** baseline:

- **Proximity & Soundness Anchor:** Retains the exact `GF(2) ⊂ K_16 ⊂ K_32 ⊂ E = GF(2^384)` tower, `447,014`-row Chi-only circuit, `|H| = 512`, `|L| = 2^21`, degree `D = 565`, and `R0-SpendAuth`, while **removing custom `Peel(M)` (`App. A.1`) completely**. Proximity testing uses standard Binius Rev. 4 Reed-Solomon batch combination (`ePrint 2023/1784 Rev. 4`, §4, adapting Golovnev et al. CRYPTO '23 Brakedown) backed directly by verbatim **BCIKS20 Theorem 6.2** (`m' = 3`, `delta <= 1 - (1 + 1/(2m'))·sqrt(rho)`) and published `DFMS22a/b` concrete QROM BCS extraction bounds.
- **Zero-Knowledge Masking:** Preserves the exact degree-53 `K_32` randomizers vanishing on `H`, `23` masking rows (`G_1` rank `58/58`, SC2 rank `17/17`), and `Sim_IOP` (`Delta_HVZK <= 133/2^384`), audited under G0/G2 and mechanized in Lean 4 under G1a.
- **Exact Concrete Parameters, Wire Size, and Latency Budget:**
  - Raising column queries from `t = 52` to **`t = 68`** (`w_pow = 20` or `24` bits) lowers `p_34 = 2^-w_pow · (sqrt(2·rho))^t` by `2^-(16 × 5.4289) = 2^-86.86` (`2^-90.86` at `w_pow = 24`), restoring **`~43.4–45.4` QROM bits** under `O(Q · sqrt(p_34))` transitions (`CFHL21`/`DFMS22a`).
  - **Exact Wire Size (`t = 68`):** `14,170` B inner prefix + `59,916` B fixed IOP transcript + `68 × 748 = 50,864` B opened columns + `<= 49,536` B pruned Merkle siblings (`<= 1,032 × 48` B) = `174,486` B inner ceiling. Adding `5,361` B outer Shield auth gives `179,847` B -> **`ARCHIVE_LIMIT = 184,000` B** (`+24,000` B over `t = 52`). To stay inside the 640,000 B block byte budget, launch block cap adjusts deterministically to **`3` proofs/block (`552,000` B)** (or `4` proofs = `736,000` B if governed).
  - **Verification Impact:** Opening 16 additional columns and `<= 240` extra SHA-512 Merkle nodes adds an estimated `~+5–8 ms` single-core verification (to be qualified under Gate G5 `<= 50.0 ms` p99 alongside `kmul_portable` optimization).
  - **Engineering Delta:** Requires removing the custom `Peel(M)` Round 33a branch in `binius_pcs.{rs,go}` and regenerating L1 vectors (`~4–6` engineering weeks before `Spec Freeze`; zero circuit rewrite).

#### 1.2.2 Gate G0 Selection Rule and Complete Failure Contingency

**Status:** **Normative Mainnet Activation (Gate G0 -> Spec Freeze)**.

To prevent sinking formal-verification or clean-room effort into an unreviewed PCS, **Gate G0 (Immediate 60-Day External Peer Review)** runs FIRST (Weeks 1–8 from `T0`, where `T0` = signed external review contract). Two independent cryptographers evaluate `App. A.1` (`Peel(M)`), `App. A.2`, `App. B.1`, `App. A.3`, and `App. A.4` scoping:

- **Path A (Keep PFSH03 `Peel(M)` Optimization, `t = 52`, `160,000` B):** Selected at `Spec Freeze` ONLY if `G0` validates `App. A.1`, `A.2`, `B.1`, and `A.3` at `>= 128`-bit total PQ soundness (`Q = 2^80`: `eps_compiler + eps_BHT <= 2^-128`, `<= 9.1` bits erosion from `2^-137.55 + 2^-139 ≈ 2^-137.1`) and confirms `R0-SpendAuth` eliminates consensus reliance on `App. A.4`.
- **Path B (Parameter-Lifted `Peel(M)`, `t = 68`, `w_pow = 24`, `184,000` B):** Selected at `Spec Freeze` if `G0` validates `App. A.1/A.2/B.1` but `App. A.3` constants loosen by `9.2–54.5` QROM bits (`~45.4` QROM bits restored by `+16` queries and `+4` PoW bits, plus `9.1` existing total margin).
- **Path C (Peer-Reviewed Binius Rev. 4 Brakedown-RS Baseline, `t = 68`, `184,000` B, §1.2.1):** Selected automatically at `Spec Freeze` if `G0` rejects `Peel(M)` (`App. A.1`), permanently disqualifying `Peel(M)` from mainnet while retaining the exact Chi-only circuit and ZK masking (which still require G0/G1a/G2 closure alongside QROM extraction G1b).
- **Post-Freeze & Compiler Catch-All Contingencies:** (1) If `G0` finds a defect in `App. A.2` (RBR), `App. B.1` (ZK masking), or `> 54.5`-bit QROM loss in `App. A.3`, `Spec Freeze` blocks until the IOP/ZK/QROM compiler is redesigned and re-reviewed by `G0`; (2) if `G1a` (Lean 4) slips past target, `H` holds indefinitely with quarterly public checkpoints—never waive `G1a`; (3) if `G2` (final audit) finds Critical/High issues or `G3` (clean-room verifier + live interop) finds divergence, `G8` blocks until spec and all three verifiers are patched, re-tested, and re-signed.

**160-Bit Shield Account-Address Boundary (`On main today`):** Current `v1` L1 account addresses (`crates/crypto_provider/src/address.rs`) truncate `SHA3-384("postfiat.address.v1" || 0x00 || ml_dsa_65_pk)` to 20 bytes (160 bits), giving `O(Q^2 / 2^160) ≈ 2^-32` ideal quantum targeted second-preimage advantage at `Q = 2^64` on unbound addresses (`external-review-package.md`). On bound accounts, on-chain public-key pinning after first spend mitigates address-collision substitution; upgrading L1 accounts to 256-bit addresses is specified separately in [signatures-multischeme-v1.md](signatures-multischeme-v1.md) and audited as an explicit boundary under Gate G2.

### 1.3 NIST FIPS 203 Final (ML-KEM-1024), FIPS 204, Envelope `V3`, and Side-Channel Gate

**Status:** `fips203 = 0.4.3`, `fips204 = 0.4.6`, and `V2` HMAC-SHA-384 KDF are `On main today`; ACVP/KAT CI, §7.2/§7.3 key checks, Envelope `V3` HKDF-SHA-384, IK-CCA review, and CT audit are **Normative Mainnet Activation (M8 Gates G2 and G6)**.

1. **Exact NIST Standards Pinning:**
   - **ML-KEM-1024** MUST conform strictly to **NIST FIPS 203 Final (August 13, 2024)** (`ek = 1,568` B, `dk = 3,168` B, `ct = 1,568` B, `ss = 32` B). FIPS 203 Draft (August 24, 2023) and pre-standard Kyber are forbidden. Pairing ML-KEM-1024 (Category 5) with ML-DSA-65 (Category 3) protects permanent on-chain ciphertexts against multi-decade harvest-now-decrypt-later attacks at 2.0% of the archive budget.
   - **ML-DSA-65** MUST conform strictly to **NIST FIPS 204 Final (August 13, 2024)** pure mode with explicit context `postfiat-l1-v2/tx/v1`.
   - **Supporting Standards:** FIPS 202 (SHAKE256), FIPS 180-4 (SHA-384, SHA-512), NIST SP 800-38D (AES-256-GCM), NIST SP 800-227 and RFC 5869 (KEM composition and HKDF-SHA-384).
2. **NIST ACVP / KAT CI Gate and Errata Audit:**
   - Cross-language CI (`crates/privacy_binius_wallet`, `go-verifier`, `crates/wallet_wasm`) MUST execute official **NIST ACVP FIPS 203 Final ML-KEM-1024** vectors (deterministic KeyGen/Encaps, valid Decaps, implicit rejection, invalid encoding rejection) and **NIST ACVP FIPS 204 ML-DSA-65** vectors on every commit.
   - Before scheduling `H`, release engineering MUST publish a signed **NIST FIPS 203 Errata Verification Record** auditing all pinned ML-KEM-1024 libraries against the active NIST CSRC FIPS 203 Errata spreadsheet (including the November 17, 2025 Planning Note).
3. **Standardized Envelope `V3` KDF (RFC 5869 HKDF-SHA-384):**
   - *On `main` today:* `payment.rs::derive_aead_key_nonce` replaced the legacy key-in-middle SHA-384 hash with labeled `HMAC-SHA-384(ss, label || ct_kem || Coin_out)` (`V2`).
   - *Normative M8 Rule (Envelope `V3`, Frozen at `Spec Freeze`):* Mainnet activation MUST use standard **RFC 5869 HKDF-SHA-384** aligned with **NIST SP 800-227** (domain-isolated to mainnet so `V2` rehearsal envelopes never collide with `V3` mainnet envelopes):
     ```text
     PRK    = HKDF-Extract-SHA384(salt = "PFT-SH-ENV-V3" || Coin_out[48], IKM = ss[32])
     OKM    = HKDF-Expand-SHA384(PRK, info = "PFT-SH-AEAD-V3" || ct_kem[1568] || Coin_out[48], L = 44)
     K_aead = OKM[0..32];  N_aead = OKM[32..44]
     ct_aead = AES-256-GCM-Encrypt(K_aead, N_aead, aad = Coin_out[48], pt = v_out_le64[8] || R_out[78])
     env    = ct_kem[1568] || ct_aead[102]   # 1,670 bytes total (unchanged)
     ```
   - *Rejected Alternative:* Retaining custom single-step HMAC-SHA-384 (`V2`), which widens audit scope and departs from SP 800-227 with zero speed or byte benefit.
4. **FIPS 203 Key Input Validation (`§7.2` and `§7.3`):**
   - *Gap on `main`:* `crates/types/src/pq_address.rs::decode` and `crates/wallet_wasm::pq_check_address` verify prefix (`pfpq1`), length (2,241 chars / 1,677 raw B), version (`0x01`), network SHA-384 digest, and 12-byte checksum, without checking ML-KEM modulus validity.
   - *Normative M8 Rule:* `pq_address::decode`, `pq_check_address`, and pre-encapsulation paths MUST execute the full **FIPS 203 §7.2 Encapsulation Key Check** (`ByteEncode_12(ByteDecode_12(ek[0..1536])) == ek[0..1536]`, rejecting any 12-bit coefficient `>= q = 3329`). Wallet restore MUST execute the **FIPS 203 §7.3 Decapsulation Key Check** (`H(ek) == dk[3104..3136]` plus `(d, z)` regeneration match). CI MUST include negative tests with out-of-range `ek` coefficients inside validly checksummed `pfpq1` addresses.
5. **Deterministic `(d, z)` Derivation, HSM KeyGen, and Zeroization:**
   - Software wallet master seeds MUST contain at least 384 bits from `OsRng` (SP 800-90A/B), deterministically deriving 64-byte `(d, z)` via HKDF-SHA-384 (`salt = "postfiat/pq-wallet/v1/hkdf-salt"`, label `"postfiat/pq-wallet/v1/kem"`) for deterministic recovery. Institutional HSM deployments requiring internal hardware RBG key generation MAY generate `(d, z)` inside the HSM and back up wrapped keys per FIPS 140-3. Every secret buffer (`seed`, `PRK`, `spend_secret`, `r_pk`, `(d, z)`, `dk_bytes`, `ss`, `K_aead`, `N_aead`, note openings) MUST implement `ZeroizeOnDrop` or explicit `Zeroize`.
6. **IK-CCA Recipient Anonymity and Constant-Time Audit (Gates G2 and G6):**
   - FIPS 203 standardizes IND-CCA2 confidentiality, NOT IK-CCA recipient anonymity under active scanning. Before mainnet activation: (a) Gate G2 MUST formally evaluate IK-CCA anonymity of FIPS 203 Final ML-KEM-1024 + Envelope `V3` under active scanning (`O_Scan`) and corruption (`O_Corrupt`); and (b) trial decryption MUST rely strictly on FIPS 203 implicit rejection without branching before AES-256-GCM tag verification, audited via `dudect` / `ctgrind` CI and an external side-channel audit covering `fips203` decapsulation, `pftl_pq_walletd` portable field arithmetic (eliminating `kmul_portable`'s 512 KiB secret-indexed tables), and SHAKE256 witness generation (Gate G6).
7. **Counterparty Delivery Receipts (M8) and Viewing Keys (v2 Extension):**
   - *Delivery Receipts (M8):* Because the ZKP binds `env0`/`env1` bytes without proving in-circuit decryptability, institutional wallets MUST support out-of-band signed delivery receipts (`{tx_digest, output_index, v_out, R_out, coin_out}`) verified locally against `H_Coin(A_recipient, v_out, R_out) == coin_out`.
   - *Viewing Keys (v2):* Regulated `pfUSDC` series requiring disclosure remain refused in M8. In v2, derivation label `postfiat/pq-wallet/v2/fvk` defines a Full Viewing Key `(dk_scan, r_pk, pk_hash)` that scans outputs and derives spent nullifiers without holding `spend_dsa_seed`, paired with an auditable payment-disclosure proof.

---

## 2. Canonical Wire Format, Storage Pruning, and Versioned Aggregation Hook

### 2.1 Canonical `pq_payment_v1` Outer Wire, PFSH03 Inner Record, and Archive Pruning

**Status:** Wire format and binary archival storage are `On main today` (`crates/types/src/pq_payment.rs`, `crates/storage/src/transactional.rs`); proof-body pruning and fee-scarcity pricing are **Normative Mainnet Activation (M8 Gate G7)**.

Every payment uses the binary `PFPQ` outer container encoded as padded standard base64 inside strict JSON (`#[serde(deny_unknown_fields)]`, `REQUEST_LIMIT = 1,048,576` B enforced before decoding). Multi-byte integers are little-endian. Decoders MUST check every length cap before allocating and require exact exhaustion with zero trailing bytes.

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
| Remainder | `inner` | Exact `PFSH03\0\0` inner record (`14,170 <= len <= 150,998` B at `t = 52`; `<= 174,486` B at `t = 68`). |

**Inner `PFSH03\0\0` Record (14,170 B Fixed Prefix + Proof):**
`"PFSH03\0\0"` (8 B) `|| anchor` (48 B) `|| v_mint` (8 B) `|| v_unshield` (8 B) `|| unshield_dest` (32 B: `0^32` unless `Exit`, else `0^12 || account_id[20]`) `|| fee` (8 B, inner asset fee; `0` on issued Shield, `>= active_min_fee` on native Shield/Internal/Exit) `|| sn0` (48 B) `|| sn1` (48 B) `|| coin0` (48 B) `|| coin1` (48 B) `|| env0` (1,670 B) `|| env1` (1,670 B) `|| pk_in0` (1,952 B) `|| pk_in1` (1,952 B) `|| sig_in0` (3,309 B) `|| sig_in1` (3,309 B) `|| proof_len` (`u32` LE, `> 0`) `|| proof[proof_len]`.

**Exact Size Budget (`t = 52` Rehearsal vs. `t = 68` Brakedown-RS Baseline):**
- Fixed prefix: `ENVELOPES_END = 3,644` B; `UNSIGNED_HEADER = 7,548` B (`+ 2 × 1,952`); `INNER_PREFIX = 14,170` B (`+ 2 × 3,309 + 4`).
- At `t = 52` (`On main today`): worst-case proof `136,828` B -> `INNER_LIMIT = 150,998` B -> worst-case signed Shield `156,359` B (`3,641` B headroom inside `ARCHIVE_LIMIT = 160,000` B; `PQ_REHEARSAL_ARCHIVE_OVERHEAD = 334` B).
- At `t = 68` (Mainnet Brakedown-RS / Path B): worst-case proof `160,316` B -> `INNER_LIMIT = 174,486` B -> worst-case signed Shield `179,847` B (`4,153` B headroom inside `ARCHIVE_LIMIT = 184,000` B).

**Transcript and Signature Domain Separation:**
1. Raw inner digest: `tx_ctx = SHA-384("PFT-SH-TXCTX-V3" || unsigned_header[0..7548])` (48 B).
2. L1 statement context absorbed before Round 1 (`PFS-STMT`): `SHA-384("PFT-SH-L1-CONTEXT-V1" || u64_le(len(chain_id)) || chain_id || genesis[48] || u32_le(protocol) || "PFT-PQ-SHIELDED-POOL-V1" || outer_unsigned_prefix || tx_ctx)`. Raw standalone fixture proofs MUST fail block validation on all non-fixture chains.
3. Per-input spend authorization (`R0-SpendAuth`, `slot in {0, 1}`): ML-DSA-65 over `SHA-384("PFT-SH-SPEND-AUTH-V3" || u8(slot) || SHAKE256(0x04 || pk_in) || statement_context)`.
4. Shield deposit authorization (`R0-Auth`, `mode == Shield` only): ML-DSA-65 over `"PFT-SH-MINT-AUTH-V2" || payer_id[20] || tx_ctx || u32_le(48) || statement_context`. Before signing (`sign_l1_shield`), the wallet MUST recompute both `coin_c` commitments and verify both locally sealed envelopes match `tx.env0/1`.

**Storage Growth, Proof-Body Pruning, and Fee Economics (M8 Gate G7):** `crates/storage/src/transactional.rs` stores immutable binary bodies keyed by `postfiat.pq_payment.body.v1` digest atomically with batch references (`redb` single transaction; file-backed store fsyncs body first). At sustained 100% full 4-proof blocks (`640 KB/s`), retaining raw proof bodies on hot validator disks would consume **55.3 GB/day** (~20.2 TB/year). Mainnet validators MUST separate hot state from archival proof bodies:
- **Hot Validator Retention:** Validators retain certified `PqPair` output pages (`~3,450` B/tx covering commitments, nullifiers, and both 1,670 B envelopes = **~1.19 GB/day** at sustained 4 tx/s) for wallet sync and snapshot rebuilds.
- **Cold Proof-Body Pruning:** After finality plus a governed checkpoint depth (`>= 10,000` blocks), non-archival validators MAY prune raw verified proof bytes (`postfiat.pq_payment.body.v1`) while retaining certified block headers, state roots, and `PqPair` pages; dedicated archive nodes retain full proof bodies for genesis replay.
- **Block-Space Fee Economics:** Rehearsal's 1-atom floor is non-economic. Mainnet governance MUST set minimum PQ fees (`pq_pool_schedule_v2`) proportional to block-space share (1 unaggregated proof consumes 25%–33% of a block's PQ byte budget) so spamming full 640 KB blocks is economically deterred.

### 2.2 Reserved Aggregation Hook (`outer_version = 0x02`) and Post-Launch Scaling Requirements

**Status:** Fail-closed 2-byte wire hook reservation is **Normative Mainnet Activation (M8 Gate G4)**; `pq_batch_v2` prover/verifier and schema are **Normative v2 Scaling Extension** (frozen and audited before governance height `H_agg`).

**What M8 Reserves:** M8 reserves ONLY the fail-closed dispatch hook—byte 4 (`outer_version = 0x02`) followed by a 1-byte `verifier_id` slot (`0x02` = folded/recursive payment batch; `0x03` = future PQ signature-folded batch)—so validators reject `outer_version = 0x02` cleanly until `H_agg`, guaranteeing zero M3 tree, `PqPair`, or `state_commitment.rs` migration on upgrade.

**Normative Requirements for `pq_batch_v2` (Aligned with Lean Ethereum `pq-devnet-3/4/5`):**
- **Decoupled Aggregator Role:** Stateless untrusted aggregators collect valid `outer_version = 0x01` payments off the block-production path, fold/recursively prove their statements into one aggregate proof, and submit the batch to the proposer. `R0-SpendAuth` and `tx_ctx` prevent aggregators from forging spends or altering outputs.
- **Per-Asset Partitioning & Proof Decomposability:** To prevent one invalidated `pfUSDC` payment (issuer freeze, anchor eviction, or nullifier race) from bricking a multi-asset batch, `pq_batch_v2` MUST partition aggregates per asset series and support proof decomposability (or sub-batch coalescing) so proposers can excise invalid spends without discarding valid peers.
- **Aggregator Compensation:** The v2 spec MUST define a governed fee split (`aggregator_fee_bps` from native PFT `inner_fee` and Profile 2 `collected_private_fees`) to fund permissionless aggregators.
- **Illustrative Capacity Inside 640,000 B (Unbuilt v2a Target):** Stripping individual proofs leaves `14,242` B per Internal/Exit and `19,531` B per Shield. Under an illustrative unbuilt v2a target of `<= 180,000` B per aggregate proof (`<= 50 ms` verify, native parallel ML-DSA-65), 640,000 B fits up to **32 Internal/Exit** (`635,744` B) or **23 Shield** (`629,213` B) payments. Stage v2b (`verifier_id = 0x03`) is reserved for folding spend signatures once a peer-reviewed PQ signature-aggregation verifier clears 50 ms.
- **Rejected Alternatives:** Raising unaggregated `0x01` caps to 16–32 proofs/block (2.56–5.12 MB/block, >640 ms portable verify); optimistic fraud-proof batches (breaks instant BFT finality required for institutional `pfUSDC`).

---

## 3. Pool State, Asset Isolation, Accounting, and Consensus Rules

### 3.1 Per-Asset Trees, Reserve Accounting, and Supply Conservation

**Status:** `On main today` (`crates/node/src/{pq_pool_state,pq_payment_actions,state_commitment}.rs`).

Because PFSH03 proves 66-bit integer conservation without an in-circuit asset tag, native PFT (`0x00 * 48`) and each enabled governed `pfUSDC` source series (`pfusdc_source_series_id`) operate in isolated depth-24 Merkle trees and reserve ledgers. Isolating trees guarantees strict per-series supply conservation, enables inclusion-height issuer pause, freeze, trustline, and NAV-family cap enforcement, and prevents cross-backing contamination (trade-off: public `asset` selector fragments anonymity sets, requiring thin-pool UI warnings in §5.3).

- **Reserve Delta:** `reserve' = reserve + v_mint − v_unshield − inner_fee` using checked 128-bit intermediates.
- **Native PFT (Profile 1 across all modes):** `Shield` debits depositor by `v_mint`, sets `public_fee = 0`, pays `inner_fee >= active_min_fee` from deposited/input value (`reserve += v_mint − inner_fee`), burns `inner_fee` once, and advances account sequence. `Internal` and `Exit` pay `inner_fee >= active_min_fee` from private notes (burned once) with no outer auth; `Exit` enforces recipient-creation reserve rules.
- **Governed `pfUSDC`:** `Shield` (Profile 1) debits public `pfUSDC` by `v_mint` (`inner_fee = 0`, full `v_mint` enters pool), burns `public_fee` in PFT, and advances account sequence. `Internal` and `Exit` (Profile 2) set `public_fee = 0`, omit outer auth, leave account sequences untouched, and move `inner_fee` from private reserve to `collected_private_fees` of that exact source series. `Exit` requires an eligible existing account and authorized, unfrozen trustline; exits MUST NOT mint as issuer or widen limits.
- **Global Supply Conservation:** `state_commitment.rs` includes both live PQ reserve and `collected_private_fees` in `global_issued_asset_supply`, NAV-family cap checks, and custody inventory (counted once). For native PFT, `public_pft + orchard_pft_reserve + fastlane_pft_reserve + pq_live_reserve + cumulative_burned_fees == genesis_supply` holds at every certified block. Issues whose policy requires unsupported disclosure are refused for both `Shield` and `Exit` until v2 viewing keys activate.

### 3.2 Depth-24 Tree, Dual-Anchor Rollover, State Commitments, and Orchard Isolation

**Status:** `On main today` (`crates/types/src/pq_tree.rs`, `crates/node/src/state_commitment.rs`, `crates/privacy_orchard`).

- **Tree & R1–R6 Execution:** Depth-24 FIPS 202 SHAKE256 tree (`48`-byte nodes, `EMPTY[0] = 0^48`, capacity `16,777,216` leaves = `8,388,608` tx; ~97.1 days at 1 tx/s or ~24.3 days at 4 tx/s). Validators verify R1–R6 against the ordered overlay before publishing any delta: retained anchor in `(asset, read_epoch)`, distinct globally fresh nullifiers (including dummies), distinct nonzero globally fresh commitments, valid flows/proof/signatures, and room for two leaves (`count + 2 <= 2^24`). Only the post-pair root enters the 256-root sliding window.
- **Dual-Anchor Rollover:** At `16,777,216` leaves, consensus freezes the tree (terminal root spendable indefinitely) and opens an empty successor (`epoch + 1`). Inputs MAY use any retained historical root; outputs ALWAYS append to the writable epoch. Cross-epoch consolidation uses a 1-real + 1-dummy self-payment. Rollover never resets nullifiers, commitment uniqueness, or reserves.
- **State Commitments & Snapshots:** `state_commitment.rs` commits tagged per-tree frontiers/counts, retained roots, `serial_index_root`, `commitment_index_root`, `output_index_root` (covering `ciphertext_digest`), reserves, and cumulative flows incrementally. Snapshot import rebuilds derived indexes from immutable `PqPair` pages and verifies all roots against a certified snapshot point. Arbitrary JSON anchors or occupancy overrides MUST be rejected.
- **Orchard Coexistence:** `ShieldedState.orchard` and `ShieldedState.pq` stay strictly isolated across pool IDs, roots, keys, and scan routes. Migration requires two explicit transactions (`Orchard exit -> finality -> PQ Shield`) with visible linkability warnings and zero automatic re-shield retry after uncertain finality.

---

## 4. Governance, Two-Tier Circuit Breaker, and Wind-Down State Machine

### 4.1 Two-Tier Circuit Breaker and Per-Asset Independence

**Status:** Two-tier breaker is `On main today` (`crates/types/src/shielded_bridge_governance.rs`); per-asset schedule isolation and `MAX_PQ_INNER_FEE` bound are **Normative Mainnet Activation (M8 Gate G7)**.

- **Tier 1 — Standard Pool Pause (`value = 0`):** Halts `Mode::Shield` and `Mode::Internal` immediately while keeping **`Mode::Exit` OPEN**, guaranteeing holders can redeem during operational pauses.
- **Tier 2 — Bounded Emergency Exit Freeze (`pq_exit_freeze_until_v1`):** Halts `Mode::Exit` through inclusive height `value` (`0` lifts early). Protocol bounds: (1) `value <= inclusion_height + MAX_PQ_EXIT_FREEZE_BLOCKS` (`604,800` blocks, ~7.0 days at 1 s blocks), preventing indefinite freezes; and (2) elevated supermajority `pq_exit_freeze_quorum(n) = min(floor(5n / 6) + 1, n)` (6/6 on 6 validators; 14/16 on 16 validators).
- **Per-Asset Schedule Isolation (M8 Gate G7):** Mainnet consensus MUST key schedules per asset (`pq_pool_schedule_v2:<asset_id>[:fee:<atoms>]`) so pausing one `pfUSDC` series NEVER pauses PFT or unrelated `pfUSDC` issues.
- **Governance Floor & Fee Bounds:** Fee schedules, collector withdrawals, exit freezes, and pauses during active priced schedules MUST carry validator signatures meeting the historical registry threshold at inclusion. Mainnet governance MUST enforce `0 <= F <= MAX_PQ_INNER_FEE` (`10^9` atoms) at amendment validation. While a priced schedule is active, every PQ body MUST execute inside an atomic batch across proposal, vote, and replay.

### 4.2 Consensus-Enforced Route-Expiry and Collector Wind-Down State Machine

**Status:** Operator constraint `On main today`; consensus-enforced state machine is **Normative Mainnet Activation (M8 Gate G7)**.

On `main`, the bridge route selector inspects only governance and height (`H_expire`), allowing expiring routes to strand exits or collector custody and positive fee `F` to strand sealed-epoch dust (`<= F`). Mainnet consensus MUST enforce a four-phase wind-down state machine per governed `pfUSDC` series:

1. **Phase 1 — Ingress Close (`H_close`):** Governance schedules `pq_pool_winddown_v2:<series_id>` guaranteeing at least `W_drain = 604,800` open-exit blocks (~7 days) before retirement `H_expire`. At `H_close`, `Mode::Shield` closes permanently for that series while `Mode::Internal`, `Mode::Exit`, and collector withdrawals remain open.
2. **Phase 2 — Zero-Fee Exit Window & Exit-Freeze Clock Pause:** During wind-down, consensus sets `F_exit = 0`, making every note `>= 1` atom individually exitable even from sealed epochs. Any active `pq_exit_freeze_until_v1` pauses the `W_drain` countdown block-for-block so holders always receive `>= 604,800` open-exit blocks before retirement.
3. **Phase 3 — Collector Drain (`pq_private_fee_withdraw_v2:<series_id>:<recipient>`):** Governance withdraws `collected_private_fees` to an eligible trustline using a full `u64` amount (replacing rehearsal's `u32` chunking limit).
4. **Phase 4 — Route-Retirement Lock and Funded Claim Escrow (`UnclaimedSeriesClaim`):** Consensus MUST preserve redemption-only route validity past `H_expire` (including across empty blocks) while `reserve > 0` or `collected_private_fees > 0`. A route retires only when:
   - *Clean drain:* `reserve == 0` and `collected_private_fees == 0` at a finalized tip; OR
   - *Funded forced-reclaim decree (strictly after `>= 604,800` open-exit wind-down blocks):* An elevated supermajority (`pq_exit_freeze_quorum`) submits `pq_series_reclaim_escrow_v1(series_id, funding_account, settlement_asset, num, den)` with `1 <= num <= 10^12`, `1 <= den <= 10^12`, `gcd(num, den) == 1`. Consensus computes `required = ceil(reserve * num / den)` in `u128` without overflow, atomically debits `required` of `settlement_asset` (active successor `pfUSDC` series or native PFT) from `funding_account` into `UnclaimedSeriesClaim[series_id]` (failing atomically if underfunded), closes `Mode::Shield` and `Mode::Internal` permanently, retires the old backing route, and preserves the series' trees, anchors, and global `SpentSN` indefinitely. Returning holders submit standard zero-fee `Mode::Exit` transactions against any retained anchor; consensus verifies R1–R6, inserts `sn0`/`sn1` into `SpentSN`, debits `reserve` by `v_unshield`, debits `UnclaimedSeriesClaim[series_id]`, and credits `floor(v_unshield * num / den)` of `settlement_asset` to `unshield_dest`. Because `v_out0`/`v_out1` are private inside commitments, a partial exit naturally appends its private change note into the retired series' claim-only tree—redeemable solely via a subsequent zero-fee `Mode::Exit` against the remaining `UnclaimedSeriesClaim` balance (with total cumulative exits strictly bounded by `reserve` via R5 conservation, requiring zero circuit changes).

### 4.3 Upgrade Compatibility

**Status:** Fail-closed upgrade behavior verified `On main today` (M8 rehearsal record); final two-binary check is **Normative Mainnet Activation (M8 Gate G8)**.

Governance amendment kinds are a closed list in `crates/consensus_cobalt/src/internal_validation.rs`; older binaries halt cleanly (`unsupported governance amendment kind`) rather than diverging. Validators MUST install the M8-qualified binary and confirm identical historical replay before governance signs `H`. Before `H`, validators MUST reject any entire block carrying a `pq_payment_v1` action. Retired profile-1 rehearsal archives stay restricted to their original decoders and MUST NOT enter mainnet genesis.

---

## 5. Admission Control, Wallet Operations, and Privacy Threat Model

### 5.1 Admission Control, P2P Bandwidth Bounds, Capability-Gated Receipts, and Relay Storage

**Status:** Semaphores, abortable verification, and statement reservations are `On main today`; pull-based P2P bounds, capability-gated node receipts, and bounded relay stores are **Normative Mainnet Activation (M8 Gates G4 and G7)**.

- **DoS Isolation (`On main today`):** `crates/node/src/pq_payment_actions.rs` separates `CONSENSUS_VERIFIERS` (`PQ_REHEARSAL_PROOFS` slots) from `ADMISSION_VERIFIERS` (`max(1, PQ_REHEARSAL_PROOFS / 2)` slots). `verify_l1_abortable` checks ML-DSA-65 signatures and 20-bit PoW before Binius proof checks and supports cooperative `AtomicBool` cancellation.
- **Bandwidth-Bounded P2P Propagation (M8 Gate G4):** Validators MUST NOT blindly broadcast 160–184 KB bodies over P2P gossip; peers MUST announce 48-byte `postfiat.pq_payment.body.v1` digests first and pull full bodies subject to per-peer rate limits (`<= 640 KB/s` per peer for unconfirmed PQ relays) and global queued-byte caps.
- **Statement Reservation (`On main today`):** Admission reserves a hash of canonical unsigned terms (independent of proof/signature randomness or JSON spelling), both nullifiers, both commitments, and Shield `(account, sequence)`. Queue TTL is 64 blocks. All RPC, gateway, peer, CLI, and legacy routes share one consensus verifier and allowlist.
- **Capability-Gated Node Receipt RPC (M8 Gate G7):** `private_action_submit` MUST bind a 48-byte `capability_hash = SHA-384("postfiat.pq.receipt-cap.v1" || cap[32])` registered via `authorize`, and `private_action_receipt` MUST require the matching 32-byte `cap` to return wire bytes or metadata. Unauthenticated lookups MAY return only `{finalized: bool, height: Option<u64>}`.
- **Bounded Relay Store & Full-Store Behavior (M8 Gate G7):** Unfinished `authorize` stores MUST cap pending entries at 10,000 rows with a 24-hour TTL for unsubmitted rows. At capacity, the service MUST first evict expired unsubmitted rows (`age > 24 h`); if still full, it MUST reject new unsubmitted `authorize` requests fail-closed with `HTTP 429` (`Retry-After`) while NEVER evicting admitted or chain-uncertain bindings.

### 5.2 Wallet State Machine, Single-Writer Handoff, and Unconfirmed Payments

**Status:** Encrypted storage, pending phases, shared-input replacement, and browser bridge are `On main today`; exclusive `flock` locking and journal epoch fencing are **Normative Mainnet Activation (M8 Gate G7)**.

- **Storage & Sync (`On main today`):** Wallet files live in owner-only directories (`0700`, `O_NOFOLLOW`, `nlink == 1`), AES-256-GCM encrypted under an external 32-byte wrapping key. Secrets, witnesses, note indexes, and scan/spend keys MUST NOT be sent to any gateway or validator. Wallets pin finalized output pages to one certified `(height, block_hash, state_root)`, rebuild the tree locally, and accept an output iff FIPS 203 decapsulation + AES-256-GCM (AAD = `coin`) succeeds AND `H_Coin(A_self, v, R) == coin`.
- **Unconfirmed Payments & Replacement:** Payments follow `Prepared -> Submitted -> Final | Replaced`, saving proof bytes and reservations before first send. Repeating `(recipient, asset, amount)` defaults to identical-byte retry or explicit shared-input replacement (`--replace HASH`, or `--replace HASH --also-replace HASH` retaining one real input per parent). Independent same-asset orders require `--different-payment`. `Shield` retries identical bytes only. Retired profile-1 pending spends open under `LegacyPending` quarantine without resubmission.
- **Single-Writer Handoff (M8 Gate G7):** Seed-only recovery reconstructs finalized notes across rollovers but cannot recover in-flight proofs. `pftl_pq_walletd` MUST acquire an exclusive `flock` lock on the wallet directory and store a monotonic `journal_epoch` in encrypted backups; restoring a stale full backup MUST force a finalized chain resync before permitting new spends.

### 5.3 Observer Threat Model, Spend-Key Linkability, and Institutional Proving

**Status:** Observer surface reflects `On main today`; two-mode single-use `A_i` derivation is **Normative Mainnet Activation (M8 Gate G7)**; delegated proving is **Normative v2 Scaling Extension**.

| Party | Residual Observable Surface | Normative Mitigation |
| --- | --- | --- |
| **Chain observer** | Depositor account/amount (`Shield`), exit recipient/amount (`Exit`), `asset` selector, fee, height, epoch, `sn0`/`sn1`, `coin0`/`coin1`, and **`pk_in0`/`pk_in1`** (1,952 B ML-DSA-65 spend public keys on every PFSH03 spend). | Mandatory per-issue thin-pool warning (`"hidden, small pool"`) per [observer model](../privacy/observer-inference-model.md) and [privacy floors](../privacy/floor-calibration.md); randomized output slot order; latest finalized anchor default; **two-mode single-use `A_i` derivation (§5.3.1)**. |
| **Gateway operator** | Authenticated login, client IP, timing, exact action during request, depositor identity on `Shield`. | Independent random 32-byte receipt capability per payerless spend; no seed or witness leaves device. |
| **Connected validator** | Immediate peer IP, timing, pool/receipt reads. | Wallets fetch full public output ranges for all recipients; capability-gated receipt RPC (§5.1). |

#### 5.3.1 PFSH03 Spend-Key Linkability Analysis and Two-Mode Wallet Derivation

**Status:** Linkability exists `On main today` (`payment.rs:305`); two-mode single-use `A_i` derivation is **Normative Mainnet Activation (M8 Gate G7)** and audited under **Gate G2**.

On `main`, `spend_keypair_from_secret(&spend_secret)` derives one deterministic ML-DSA-65 `pk_in` per `(account, index)` receive address and publishes `pk_in0`/`pk_in1` in the clear on every spend. Although `A = SHAKE256(0x00 || pk_hash || r_pk)` hides `pk_hash` at receive time, **spending two notes received at the same address publishes the identical 1,952-byte `pk_in` twice, linking those two spends on-chain** (whereas dummy inputs use fresh random keys).

**Normative M8 Wallet Mitigation (Zero Circuit Change):** `crates/privacy_binius_wallet` MUST decouple the ML-KEM-1024 scanning index (`kem_index`) from the per-note spend index (`spend_index = 0, 1, 2, ...` under `"postfiat/pq-wallet/v1/spend"`), minting a fresh single-use `A_i` for **every invoice and every change output**:

- **Definition of `ek_epoch`:** The 1,568-byte FIPS 203 ML-KEM-1024 encapsulation key derived from `(seed, network, account, kem_epoch_index = active_tree_epoch)` via HKDF-SHA-384 label `"postfiat/pq-wallet/v1/kem"` (`64` B `(d, z)` -> `ML-KEM-1024.KeyGen(d, z)`), rotating on each depth-24 epoch rollover (or an operator-configured block interval).
- **Standard Mode (Default):** All receive addresses in an epoch share `ek_epoch` (`K = 1` scan key/epoch) paired with a fresh single-use `A_i`. Trial decryption runs ML-KEM-1024 + HKDF + AES-256-GCM once per on-chain output (4,722–6,683 outputs/s/core); `H_Coin(A_i, v_out, R_out) == coin_out` runs across local `A_i` entries ONLY after AES-256-GCM succeeds (`~1 µs`/check -> `< 1 ms` per 1,000 addresses). **Explicit Trade-Off:** Because `pfpq1(A_i, ek_epoch)` shares `ek_epoch`, two colluding payers comparing invoices off-chain can correlate the recipient.
- **Counterparty-Isolated Mode (Institutional Desk Default):** Derives BOTH a fresh `A_i` AND a fresh `ek_i` per counterparty (`K` active scan keys; linear scan cost `K × 26–37 s/core/day` at 1 tx/s—e.g., `K = 10` desks = `~4.3–6.2 min/core/day` on 1 core, or `< 32 s/day` across 12 cores), preventing off-chain payer collusion and on-chain spend linkage.
- **Residual Static-Reuse Warning:** If an external payer sends two payments to the exact same static `pfpq1` address, spending both notes WILL publish the same `pk_in` and link those two spends. Wallets MUST warn on static address reuse, MUST NOT reuse a change `A_i`, and SHOULD sweep reused-address notes together in one 2-input spend when feasible.

**Institutional Delegated Proving (Normative v2 Extension):** Single-core PFSH03 proving takes ~24.6–28.2 s (`584,608 KiB` ≈ 571 MiB RSS) on EPYC (2.71 s on 16 threads), so `v1` uses `pftl_pq_walletd` locally. In `v2`, enterprise treasury desks MAY run an opt-in private mTLS delegated prover: because PFSH03 separates `R0-SpendAuth` (ML-DSA-65) from Binius proving, the client HSM retains spend private keys and signs `statement_context` only after verifying the returned proof and commitments locally (trusting the internal prover with note-value confidentiality, never spend authority).

---

## 6. Cross-Hardware Verification Gate and Performance Remediation Plan

### 6.1 Profiling and Remediation Plan for the 50.0 ms Consensus Release Gate

**Status:** **Normative Mainnet Activation (M8 Gate G5 — OPEN / BLOCKING)**.

**Derivation of the 50.0 ms Consensus Release Gate:** At 4 unaggregated proofs per block, `4 × 50.0 ms = 200.0 ms` of single-core verification leaves `>= 80%` of a 1-second target block interval (and `> 99%` of the 20,000 ms Cobalt vote phase) for ordinary transactions, voting, and disk commits across heterogeneous validator CPUs. On warm single-action EPYC runs, portable Rust trailed accelerated Rust by `~11.7–13.0 ms` (`36.38` vs. `24.73` ms PFT; `37.07` vs. `24.10` ms `pfUSDC`), while M7/M8 shared-host portable reruns reached `50.23–55.32` ms, failing the release gate. Two concrete actions close Gate G5:

1. **Optimize Portable `K_32`/`E_384` Arithmetic (`field.rs::kmul_portable`):** On `main` (`field.rs:27–30, 196–211`), `kmul_portable` indexes 512 KiB of L2-resident tables (`exp16` 256 KiB, `log16` 128 KiB, `mul_c32` 128 KiB), executing 9 lookups per `K_32` multiply and ~486 lookups per `E_384::mul`. Gate G5 MUST benchmark L1-resident branchless SWAR / bit-sliced `K_16`/`K_32` carryless multiplication and hoisted verifier scalars against the current table path on isolated bare-metal x86-64 and ARM64 CPUs, adopting whichever constant-time portable path clears the **50.0 ms consensus release gate** (and the internal **45.0 ms CI regression alarm**) while eliminating secret-indexed table lookups on portable prover builds (Gate G6).
2. **Isolate the 4-Action Accelerated `pfUSDC` Anomaly (`141.35–147.94` ms vs. `92` ms PFT):** In Annex A2.2, portable 4-action `pfUSDC` (`149.25` ms) nearly matched portable PFT (`142.56` ms, a 6.7 ms delta), whereas accelerated 4-action `pfUSDC` (`141.35–147.94` ms across all four warm/cold/accepted/rejected cells) sat directly on portable latency. Because a 45 ms state-layer overhead would have appeared in portable `pfUSDC` too (~188 ms), this pattern indicates either PCLMULQDQ dispatch failure or a KVM frequency artifact during that sub-run. Gate G5 MUST assert hardware `pclmulqdq`/`pmull` dispatch in benchmark telemetry and verify 4-action accelerated PFSH03 `pfUSDC` tracks 4-action PFT within 10% (`<= 105` ms warm) on isolated bare metal.

### 6.2 Statistically Valid Cross-Hardware Benchmark Matrix and Zero-Flake CI

**Status:** **Normative Mainnet Activation (M8 Gate G5 — Final Sign-Off After G3 Delivers Clean-Room Verifier)**.

Every row below MUST pass **`N >= 1,000` samples per cell** (so p99 is the 10th-highest sample) on **dedicated bare-metal / isolated pinned cores** (`isolcpus` + `taskset`, fixed P-state, cache cleared, 128 MiB cold eviction sweep, `>= 1,024` historical pairs):

| Target Platform (Isolated Bare-Metal, `N >= 1,000`) | Runtime / Build | Consensus Release Gate (p99 / max) | Client Proving / Scanning Gate | Status on `main` |
| --- | --- | --- | --- | --- |
| **AMD EPYC (x86-64)** | Rust accelerated (PCLMULQDQ) | `<= 35.0 ms` / `<= 40.0 ms` | `<= 4.0 s` multi-core / `<= 1 GiB` RSS | Shared KVM only (Profile-1 era) |
| **AMD EPYC (x86-64)** | Rust **portable** (`--features portable`) | **`<= 50.0 ms`** / `<= 55.0 ms` | N/A | **FAILING** (`50.23–55.32` ms) |
| **Intel Xeon / Core (x86-64)** | Rust accelerated AND **portable** | **`<= 50.0 ms`** (both builds) | `<= 8.0 s` laptop multi-core / `<= 1 GiB` RSS | **UNMEASURED** |
| **ARM64 (Graviton3/4) & Apple Silicon (M1/M4)** | Rust NEON/PMULL AND **portable** | **`<= 50.0 ms`** (both builds) | `<= 8.0 s` laptop multi-core / `<= 1 GiB` RSS | **UNMEASURED** |
| **Shared-Author Go & G3 Clean-Room Verifiers** | Accelerated (x86-64 / ARM64) | **`<= 50.0 ms`** (accelerated) | `>= 4,000` nonmatching outputs/s/core | Go ASM `36.32` ms (PFSH02); G3 **NOT BUILT** |

*Reference Note:* Go `-tags purego` (71.50 ms median on PFSH02) is a non-consensus differential reference build; Rust accelerated and Rust portable are the consensus validator runtimes bound to the 50.0 ms release gate. Wall-clock timing is never a consensus validity rule; deterministic block meters (`4` proofs / `640,000` B at `t = 52`, or `3` proofs / `552,000` B at `t = 68`) govern block validity.

**Zero-Flake CI Harness (`pq-bench`):** Analogous to Lean Ethereum's `leanBench`, shared PR runners execute deterministic instruction-count checks (`iai-callgrind` / `perf stat`, failing on `> 3%` regression), while dedicated bare-metal x86-64 and ARM64 release runners execute nightly `N = 1,000` benchmarks against the internal **45.0 ms p99 CI regression alarm** (10% margin below the 50.0 ms release gate).

---

## 7. Dependency-Ordered Mainnet Activation Critical Path (M8 Release Gates)

**Status:** **Normative Mainnet Activation (Non-Waivable)**.

Mainnet activation height `H` MUST NOT be proposed or signed until every gate below passes in strict dependency order on the exact release commit. `T0` is anchored to external peer-review contract execution; named individual DRIs and external audit firms are recorded in the M8 kickoff manifest at `T0`.

**G1 Feasibility Basis & Scoped Split:** Unlike general-purpose formalization tracks covering arbitrary FRI/STIR/WHIR circuits, **G1a (9–12 months)** mechanizes only PFSH03's fixed algebraic tower, single-circuit RBR state function (`App. A.2`), BCIKS20 proximity / `Peel(M)`, and `Sim_IOP` (`App. B.1`) in Lean 4 (importing verbatim published BCIKS20 Thm 6.2). **G1b (QROM Extraction, `App. A.3` / `DFMS22a` concrete constants)** requires an independently peer-reviewed, publication-grade cryptographic proof plus machine-checked exact-rational verification of every bound in Lean 4 / `check_math.py`, avoiding an open-ended multi-year quantum-Hilbert-space Lean 4 research project.

| Stage & Gate | Blockers | Depends On | DRI Role & Duration | Non-Waivable Exit Criterion | Status |
| --- | --- | --- | --- | --- | --- |
| **Stage 0 · G0: External Peer Review** | B1 | `T0` | Independent Cryptographers (`2m`) | Peer review of `App. A.1–A.4`, `B.1`, and §1.1 Deviation Matrix; selects Path A (`t = 52`), Path B (`t = 68, w_pow = 24`), or Path C (Binius Rev. 4 Brakedown-RS, `t = 68`). | **BLOCKING** |
| **Milestone · Spec Freeze** | B1, B4 | **G0** | Protocol Architect (`+0.5m` Path A; `+1.0m` Path B; `+1.5m` Path C) | Freezes mainnet PCS parameters, Envelope `V3` (HKDF-SHA-384), and `outer_version = 0x02` hook. Blocks start of G1, G3, and G2. | **BLOCKING** |
| **Stage 1 · G1: Formal Soundness (G1a + G1b)** | B1 | **Spec Freeze** | Formal Verification Lead (`9–12m`; 90-day checkpoints) | G1a: Zero-`sorry` Lean 4 proofs of frozen PCS proximity, RBR, and HVZK. G1b: Independently peer-reviewed QROM extraction (`<= 2^-128` total at `Q = 2^80`) with machine-checked rational bounds. | **BLOCKING** |
| **Stage 1 · G3: Clean-Room Verifier & Interop** | B1 | **Spec Freeze** | External Verifier Team (`4m`) | Third-team clean-room verifier (Zig/C/Rust) passing 100% 3-way differential vectors AND live multi-node interop (rollover, Profile 2 wind-down, malformed-block rejection). | **BLOCKING** |
| **Stage 1 · G4: Aggregation Hook & P2P Bounds** | B2 | **Spec Freeze** | Core L1 Lead (`2m`) | Fail-closed `outer_version = 0x02` / `verifier_id` parsing + digest-first P2P relay caps (`<= 640 KB/s/peer`). | **BLOCKING** |
| **Stage 1 · G6: FIPS 203 Final, Env `V3` & CT** | B4 | **Spec Freeze** | Wallet Security Lead + External CT Auditor (`5m`) | NIST ACVP/KAT ML-KEM-1024 & ML-DSA-65 CI; FIPS 203 §7.2/§7.3 checks + malformed-`ek` tests; Envelope `V3`; signed NIST FIPS 203 Errata Record; `dudect`/`ctgrind` CI + external CT audit. | **BLOCKING** |
| **Stage 1 · G7: Governance, Pruning & Privacy** | B5, B2 | **Spec Freeze** | Core L1 Lead + Wallet Lead (`4m`) | Per-asset schedules + `MAX_PQ_INNER_FEE` + scarcity fees; cold proof-body pruning; 4-phase wind-down + funded `UnclaimedSeriesClaim` (§4.2); capability-gated receipts + `HTTP 429` relay store (§5.1); `flock`/`journal_epoch` (§5.2); two-mode single-use `A_i` (§5.3.1). | **BLOCKING** |
| **Stage 2 · G5: Cross-Hardware `<= 50 ms` p99** | B3 | **G3, G6, G7** | Performance & Infra Lead (`2m`) | Optimize `kmul_portable`; resolve 4-action `pfUSDC` SIMD anomaly; pass `N >= 1,000` bare-metal matrix (`<= 50.0 ms` p99 across AMD, Intel, ARM64, Apple Silicon, including G3 verifier) + laptop `<= 8.0 s` + bare-metal `pq-bench` (`<= 45.0 ms` alarm). | **BLOCKING** |
| **Stage 2 · G2: Final External Audit Sign-Off** | B1, B4, B5 | **G1, G3, G6, G7** | External Audit Firm (`3m`) | Written sign-off (zero Critical/High) on G1 Lean 4 axioms, §1.1 Deviation Matrix, QRO, `PFT-SH-L1-CONTEXT-V1`, 160-bit Shield boundary, §5.3.1 unlinkability, ML-KEM IK-CCA anonymity, and G3/G6/G7 diffs. | **BLOCKING** |
| **Stage 3 · G8: Workspace CI & Final Rehearsal** | B6 | **G1–G7 PASS** | Release Manager (`1m`) | Green `cargo test --workspace --release --locked` (fixing 3 external-lane fee assertions & RPC signer-unit digest); two-binary fail-closed upgrade; 1,734-block R64 replay (`c28eb872...`) and 6-validator fresh rehearsal. | **BLOCKING** |

**Rolled-Up End-to-End Critical Path from `T0`:**
- **Path A (`Peel(M)` passes G0):** `G0 (2m) -> Spec Freeze (+0.5m) -> G1a/G1b (9–12m, parallel with G3/G4/G5/G6/G7) -> G2 (3m) -> G8 (1m)` = **`15.5–18.5 months`**.
- **Path B (`t = 68, w_pow = 24` parameter lift):** `G0 (2m) -> Spec Freeze (+1.0m) -> G1a/G1b (9–12m) -> G2 (3m) -> G8 (1m)` = **`16.0–19.0 months`**.
- **Path C (Binius Rev. 4 Brakedown-RS Baseline, `Peel(M)` disqualified):** `G0 (2m) -> Spec Freeze (+1.5m) -> G1a/G1b (9–12m) -> G2 (3m) -> G8 (1m)` = **`16.5–19.5 months`**.

---

# Part II. Implementation Baseline, Benchmarks, and Historical Changelog

## Annex 1. Completed `main` Implementation Inventory (M1–M7)

All code below is implemented and tested on `public/superstructure/manifests` (rehearsal and `postfiat-wan-devnet-2` domains only).

| Milestone | Scope Built on `main` | Key Source Files | Primary Merge Tests |
| --- | --- | --- | --- |
| **M1 · Disposable Finality** | Deterministic single-threaded Rust verifier (`postfiat-privacy-binius`), precomputed field tables, portable/PCLMULQDQ backends, fixture voting and replay. | `crates/privacy_binius/src/lib.rs`, `tools/pft-binius-shielded-pq/{rust-prover,go-verifier}/` | `pq_payment_local_chain_tests.rs`, 7-stage `verify.sh` |
| **M2 · Wire & Binary Archive** | `pq_payment_v1` outer framing (`PFPQ`), PFSH03 inner reader, L1 transcript (`PFT-SH-L1-CONTEXT-V1`), binary payload storage (`redb` + file-backed fsync). | `crates/types/src/pq_payment.rs`, `crates/storage/src/transactional.rs`, `crates/node/src/{storage_commit,batch_snapshot}.rs` | `crates/privacy_binius/tests/l1_vectors.rs`, `go-verifier/l1_profile_test.go`, [l1-vectors](../../tools/pft-binius-shielded-pq/l1-vectors) |
| **M3 · Pool & Rollover** | Depth-24 SHAKE256 tree, R1–R6 execution, 256-root window, Dual-Anchor rollover at `16,777,216` leaves, incremental commitments, snapshot rebuild, R64 replay. | `crates/types/src/pq_tree.rs`, `crates/node/src/{pq_pool_state,state_commitment}.rs`, `crates/storage/src/pq_pool.rs` | `crates/node/src/tests/pq_pool_state.rs`, `tests/snapshot_deployment.rs`, 1,734-block R64 replay |
| **M4 · Multi-Asset Settlement** | Native PFT and governed `pfUSDC` Shield/Internal/Exit, Profile 2 payerless issued spends, `collected_private_fees`, NAV family cap accounting, `sign_l1_shield`. | `crates/node/src/pq_payment_actions.rs`, `crates/execution/src/{entrypoints,issued_asset_ledger_helpers}.rs` | `crates/node/src/tests/pq_payment_accounting.rs` (PFT `1,000,000,000`; `pfUSDC` family `110` = `100` enabled + `10` sibling) |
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

*Historical PFSH02 Go reference logs (`go_bench.log`, `go_purego_bench.log`, 138,508 B PFSH02 wire):* Shared-author Go PCLMULQDQ ASM measured 36.32 ms median / 38.78 ms p95 / 40.40 ms max (50 trials); Go `-tags purego` measured 71.50 ms median / 73.17 ms max (10 trials). Bare-metal PFSH03 on-chain settlement and Go timings are unmeasured and gated on G5.

### A2.2 Historical M5–M8 Validator Settlement Measurements (Profile-1 Rehearsal Era)

Recorded on the shared AMD EPYC x86-64 KVM guest (32 MiB L3, Rust 1.95.0, 21 single-core samples/cell, 1,024 historical pairs, cache cleared, 128 MiB cold eviction sweep). Issued spends during M5 used superseded Profile 1 (public PFT payer). Full PFSH03 Profile 2 re-qualification on isolated bare metal (`N >= 1,000`) is required by Gate G5.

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

- **Accelerated 4-Action `pfUSDC` Anomaly (`141.35–147.94` ms vs. PFT `92–93` ms):** Portable 4-action `pfUSDC` (`149.25` ms) differs from portable PFT (`142.56` ms) by only 6.7 ms, whereas accelerated 4-action `pfUSDC` (`141.35–147.94` ms across all four cells) sits directly on portable latency—ruling out a 45 ms state-layer bottleneck and pointing to SIMD dispatch failure or a KVM frequency artifact. Gate G5 mandates explicit SIMD-dispatch telemetry on bare metal (§6.1).
- **Persistence, Memory, and Rounds:** Eight durable commits took 45.45 / 48.89 / 48.89 ms accelerated and 44.87 / 48.65 / 48.65 ms portable. Fresh `shield-batch-simulate` peak RSS was 16,532 KiB (1 action) and 18,196 KiB (4 actions). Six-validator rounds took 305.82 ms (ordinary) and 1,034.87 ms (4-proof block, within the 20,000 ms vote phase; note that 1,034.87 ms slightly exceeds a 1-second target block interval, so sustained 4 tx/s throughput assumes multi-core parallel proof verification via `verify_l1_abortable` or block intervals `> 1 s`).
- **Failing Portable Latency Runs:** M7/M8 portable reruns on the shared host reached 54.28 ms p95 (M7), 50.23 ms and 55.32 ms per action (M8), and 129.47 ms max under load (M5 CPU 3), failing the 50.0 ms consensus release gate.
- **M6 Proving & Scanning:** Eight 1-core `pftl_pq_walletd` proofs took 25.783 s median / 28.222 s max (`584,608 KiB` ≈ 571 MiB peak worker RSS). Trial decryption ran at 4,722–6,683 nonmatching outputs/s/core (~26–37 s/core/day for 172,800 outputs at 1 tx/s, 2 outputs/tx, 1 scan key).
- **M7 Orchard Migration Record:** Chromium tests ([test-pq-payments.mjs](../../wallet-web/scripts/test-pq-payments.mjs)) finalized 10 actions across two validator stores. The 100 atoms of the enabled `pfUSDC` source series moved across public / PQ / Orchard (`31 / 60 / 9 -> 40 / 60 / 0 -> 31 / 69 / 0`, summing to `100`), while the untouched 10-atom sibling `pfUSDC` series kept total `pfUSDC` family supply at `110` (`max_supply = 110`). See the [browser wallet guide](../wallets/shielded-wallet.md#pfsh02-browser-wallet).

## Annex 3. Superseded Wire and Profile Changelog

| Era / Commit | Wire / Profile | Summary of Changes |
| --- | --- | --- |
| **M1–M7 Rehearsal** (`071b6dc461` – `f0a44680e6`) | `PFSH02\0\0`, Profile 1 (`149,130` B archive cap, `140,476` B inner cap) | Initial integration without per-input spend signatures; issued spends used public PFT fee payers; legacy SHA-384 envelope KDF; single-tier pool-wide pause. Retired for new submissions; historical archives require original decoders. |
| **`main` Today** (`b121df606`, 2026-11-26) | `PFSH03\0\0`, Profile 2 (`160,000` B archive cap, `150,998` B inner cap) | Added external FIPS 204 ML-DSA-65 `R0-SpendAuth` (`PFT-SH-SPEND-AUTH-V3`, `PFT-SH-TXCTX-V3`); moved issued Internal/Exit to payerless Profile 2 (`collected_private_fees`); upgraded envelope KDF to labeled `HMAC-SHA-384` (`V2`); added two-tier circuit breaker (`pq_exit_freeze_until_v1`, 7-day cap, `5n/6 + 1` quorum), fail-fast `verify_l1_abortable`, and separate consensus/admission semaphores. |
| **Normative M8 Target** (This spec, v2.0) | Peer-reviewed Binius Rev. 4 Brakedown-RS baseline (`t = 68`, `184,000` B) or `G0`/`G1`-verified `Peel(M)` (`t = 52`) + Envelope `V3` + `outer_version = 0x02` hook | Eliminates unreviewed PCS activation on mainnet via 60-day `G0` -> `Spec Freeze` -> dependency-ordered Gates `G1–G8` (`15.5–19m` critical path), cold proof-body pruning, FIPS 203 Final ACVP/KAT + §7.2/§7.3 + CT audit, bare-metal `<= 50.0 ms` p99 matrix, consensus wind-down / funded escrow, capability receipts, and two-mode single-use `A_i` spend keys. |
