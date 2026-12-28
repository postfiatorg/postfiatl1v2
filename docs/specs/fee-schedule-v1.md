# Post Fiat L1 Normative Fee Schedule and Block Compute Budget Specification (v1)

**Status:** Calibrated in `fee-schedule-v1`. Activation on a fresh 25-validator genesis remains gated on release qualification.
**Version scope:** `fee-schedule-v1`, measured against `postfiatl1v2@2449b304b`
**Calibration date:** 2026-12-16
**Components:** `execution-and-state`, `orchard`, `fastpay`, `fastswap`, `formal-proofs`
**Formal verification:** [`formal/lean/fee-schedule-v1`](../../formal/lean/fee-schedule-v1/README.md) (`FeeScheduleV1`)

The key words **MUST**, **MUST NOT**, **SHOULD**, and **MAY** are normative. Where this document and the compiled Lean model `FeeScheduleV1` disagree on a number or formula, the Lean model is authoritative and this document is in error.

---

## Executive Decision Brief

CPU processor-time benchmarks across 14 validator operation families ([`benchmarks/fee-sizing/processor-time-20261215.jsonl`](../../benchmarks/fee-sizing/processor-time-20261215.jsonl), PR `#767`, and [Domagoj's Dec 15 handoff](../handoffs/2026-12-15___dravlic__r11_checked_on_six_gates_for_25_fee_and_cobalt_review_and_live_round_times.md)) show that the fee rules at `2449b304b` leave denial-of-service exposures open:

- **Zero-fee Halo2 proofs.** AssetOrchard swap (`381.113 ms` CPU, `1,709×` plain payment), AssetOrchard private egress (`382.565 ms`, `1,715×`), and zero-balance native Orchard (`87.188 ms`, `391×`) accept **0 atoms**.
- **Underpriced SP1 Groth16 proofs with no block proof cap.** `NavReserveSubmit` (`330.429 ms` CPU, `1,482×`) pays **37 atoms**. About 70 fit in a 1 MiB block for `2,590` atoms and `≈ 23.1 s` of single-core CPU.
- **Underpriced FastSwap and FastPay.** FastSwap settles `183,049 B` for **2 atoms**. FastPay v3 charges **35 / 28 atoms**, ignoring vote verification and `41–49 kB` of retained state.
- **Verification before fee check, and free invalid proofs.**

`fee-schedule-v1` responds with:

1. One deterministic integer fee formula per family over a consensus-fixed state-size table.
2. A `4,000`-unit per-block proof budget with a `3,000`-unit discretionary sub-cap that reserves one SP1 slot.
3. A staged admission pipeline that rejects on fee and budget before any cryptography.
4. A fee-authorization rule that binds the payer's signature to the proof bytes.
5. Fee burn on invalid proofs in a block (`tec_invalid_proof`).
6. A deterministic schedule for parallel proof verification.
7. One-way activation at a single height.

**What is and is not established**

| Status | Items |
|---|---|
| Machine-checked in Lean (compiles, no `sorry`) | Fee formulas, the canonical floor vectors, budget soundness, the reserved SP1 slot, burn conservation, fee and budget rejection before verification, activation (Section 5) |
| Rust and release verification scope | Stages 1, 3, 4, and 6, fee-authorization commitment, signature-unit accounting, mempool rules, the parallel schedule (Section 6.2) |
| Measured and calibrated (Section 3.3) | FastPay at 17/25, native Orchard at 1, 2 and 8 actions, private primary issue and redeem, internal PQ Binius |
| Remaining T-13 measurements | Six SP1 operations, dual-proof egress and FastSwap at the larger quorum |
| Not demonstrated | That the `4,000`-unit cap meets the apply and round targets (Section 4.7, D-5) |
| Not anchored | The absolute fee level; floors are CPU multiples of a byte-derived 22-atom baseline (D-1) |

**Contents**
- [1. Scope, Non-Goals, and Terminology](#1-scope-non-goals-and-terminology)
- [2. Current Codebase Baseline and Hardening Gaps (`2449b304b`)](#2-current-codebase-baseline-and-hardening-gaps-2449b304b)
  - [2.1 Empirical Benchmark Record and Live Round Budget](#21-empirical-benchmark-record-and-live-round-budget)
  - [2.2 Existing Fee Enforcement and Metering Paths](#22-existing-fee-enforcement-and-metering-paths)
  - [2.3 Verified Hardening Gaps](#23-verified-hardening-gaps)
- [3. Consensus Constants (`fee-schedule-v1`)](#3-consensus-constants-fee-schedule-v1)
  - [3.1 Activation and Cutover Parameters](#31-activation-and-cutover-parameters)
  - [3.2 Fee Formula Constants](#32-fee-formula-constants)
  - [3.3 Block Budget Constants](#33-block-budget-constants)
  - [3.4 Canonical State Bytes Table](#34-canonical-state-bytes-table)
- [4. Normative Fee Formulas and Admission Rules](#4-normative-fee-formulas-and-admission-rules)
  - [4.1 Deterministic Inputs, Arithmetic, and Burn Invariant](#41-deterministic-inputs-arithmetic-and-burn-invariant)
  - [4.2 Per-Family Minimum Fee Equations](#42-per-family-minimum-fee-equations)
  - [4.3 Minimum Floors for the 14 Benchmarked Families](#43-minimum-floors-for-the-14-benchmarked-families)
  - [4.4 Fee Carriers, Fee Authorization, and Privacy Trade-Off](#44-fee-carriers-fee-authorization-and-privacy-trade-off)
  - [4.5 Admission Pipeline: Mempool, Block, and Invalid Proofs](#45-admission-pipeline-mempool-block-and-invalid-proofs)
  - [4.6 Block Budgets, Reservation, and Builder Priority](#46-block-budgets-reservation-and-builder-priority)
  - [4.7 Proof Verification Schedule and Apply-Time Budget](#47-proof-verification-schedule-and-apply-time-budget)
  - [4.8 One-Way Activation and Historical Replay Safety](#48-one-way-activation-and-historical-replay-safety)
- [5. Formal Verification Mapping (`formal/lean/fee-schedule-v1`)](#5-formal-verification-mapping-formalleanfee-schedule-v1)
- [6. Rust Implementation and Conformance Plan](#6-rust-implementation-and-conformance-plan)
  - [6.1 Rust File Touch Map](#61-rust-file-touch-map)
  - [6.2 Acceptance and Replay Test Matrix](#62-acceptance-and-replay-test-matrix)
  - [6.3 CI and Manifest Registration](#63-ci-and-manifest-registration)
- [7. Release Decisions and Known Limitations](#7-release-decisions-and-known-limitations)

---

## 1. Scope, Non-Goals, and Terminology

**In scope:** consensus-enforced minimum fees, fee-burn accounting, per-block proof and governance budgets, admission ordering, fee authorization, honest-node mempool obligations, builder priority, RPC fee-quote parity, and activation cutover for all `postfiatl1v2` transaction families.

**Out of scope:** dynamic base-fee markets, fiat-pegged fees, fee redistribution (all fees stay 100% burned), and numeric thresholds of P2P peer scoring, rate limiting, and banning.

**Rule classes.** *Consensus rules* determine block validity and state. *Node rules* bind honest nodes (mempool, relay, builder) but never make a block invalid. Each rule in Sections 4.5–4.7 says which it is.

| Term | Definition |
|---|---|
| **Atom** | Smallest native PFT unit; `1 PFT = 1,000,000 atoms`. |
| **Plain baseline** | One ML-DSA-65 transparent `SignedTransfer` (`11,022 B`, `22` atoms, `0.223 ms` CPU p50). The 22 atoms derive from bytes alone; compute surcharges are multiples of it. |
| **`pre_tx_state`** | Ledger state immediately before a transaction executes: the block's parent state with every earlier transaction of the block applied in canonical order. |
| **`payload_bytes`** | Length of the full canonical serialized transaction, including signatures, certificates, and proofs. |
| **`canonical_state_bytes`** | Consensus-fixed retained-state size per family (Section 3.4). Never measured from disk or fixtures. |
| **`ceil_div(n, q)`** | `0` if `n == 0` or `q == 0`, else `(n + q - 1) / q` (`FeeScheduleV1.ceilDiv`). |
| **`creation_reserve`** | Atoms for objects the transaction creates, determined from the transaction and `pre_tx_state`: `10` per new account, trustline, escrow, NFT, offer, packet, FastPay owned object or FastLane primary certificate record; `20` per asset definition; `30 × receipts.len()` for bridge deposit receipts; otherwise `0`. It is part of the minimum fee and is burned. |
| **`governance_work`** | For a relayed governance batch: the sum of `sig_fee(alg)` (Section 4.2) over every signature in the batch. |
| **`tx_sig_units`** | The existing per-transaction signature-verification weight from `crates/node/src/account_block_budget.rs`, metered against the per-block counter `account_verification_units` (cap `DEFAULT_VERIFICATION_UNITS = 4096`). |
| **Proof unit** | Abstract weight of one proof verification against the block budget (Section 3.3). |
| **Discretionary proof** | A native Orchard, AssetOrchard, or PQ Binius proof (`FeeScheduleV1.TxFamily.isDiscretionaryProof`). SP1 Groth16 proofs are non-discretionary. |
| **Class S / Class P** | Signature-authenticated and proof-authenticated fee carriers (Section 4.4). |
| **Measured shape** | An operation and fixture configuration timed in `#767` or the Section 3.3 follow-up. |
| **Provisional constant** | A constant whose basis is an unbenchmarked shape. Its value is fixed here and in Lean; activation is gated on measurement (Section 3.3). |
| **`8w / 1w`** | Ratio of a family's CPU p50 to the plain payment's, with `RAYON_NUM_THREADS=8` and `=1`. |

---

## 2. Current Codebase Baseline and Hardening Gaps (`2449b304b`)

### 2.1 Empirical Benchmark Record and Live Round Budget

Measured by [`benchmarks/fee-sizing/run`](../../benchmarks/fee-sizing/run) on one machine: `3` warm-ups, `40` samples, p50 = sample 20, p95 = sample 38. CPU time is summed over all threads from `/proc/self/task/*/schedstat` ([`benchmarks/fee-sizing/measure.rs`](../../benchmarks/fee-sizing/measure.rs)). Sources: [`docs/status/empirical-fee-sizing-and-soak-20261215.md`](../status/empirical-fee-sizing-and-soak-20261215.md), [`baseline-20261215.jsonl`](../../benchmarks/fee-sizing/baseline-20261215.jsonl) (`#756`, wall clock), [`processor-time-20261215.jsonl`](../../benchmarks/fee-sizing/processor-time-20261215.jsonl) (`#767`, CPU).

"State Δ" is a fixture measurement for context. It is **not** a formula input; Section 3.4 is.

| Family (`jsonl` key) | Payload (B) | State Δ (B) | Current floor | Clock p50 (ms) | CPU p50 / p95 (ms) | CPU ratio (8w / 1w) | p95 ÷ plain p95 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Plain payment · ML-DSA-65 (`transparent`) | 11,022 | -1 | 22 | 0.217 | 0.223 / 0.234 | 1.00× / 1.00× | 1.00× |
| Everyday payment · ML-DSA-87 (`everyday`) | 14,986 | +48 | 30 | 0.294 | 0.319 / 0.364 | 1.43× / 1.21× | 1.56× |
| Root payment · SLH-DSA (`root_payment`) | 69,684 | +17 | 266 | 1.734 | 1.748 / 1.884 | 7.84× / 6.92× | 8.05× |
| FastPay v3 cert · 5/6 (`fastpay_certificate`) | 48,577 | +49,436 | 35 | 1.486 | 1.563 / 3.096 | 7.01× / 5.96× | 13.23× |
| FastPay v3 unwrap · 5/6 (`fastpay_unwrap`) | 44,696 | +41,600 | 28 | 1.333 | 1.432 / 1.543 | 6.42× / 5.33× | 6.59× |
| FastSwap settlement (`fastswap`) | 183,049 | +9,405 | 2 | 19.541 | 5.806 / 12.687 | 26.03× / 44.24× | 54.22× |
| NAVCoin reserve submit · SP1 (`nav_reserve`) | 14,801 | +4,965 | 37 | 325.363 | 330.429 / 352.518 | 1,481.52× / 1,269.73× | 1,506.49× |
| NAVCoin mint at NAV (`nav_mint`) | 11,465 | +3,901 | 23 | 0.654 | 0.694 / 0.795 | 3.11× / 2.80× | 3.40× |
| Orchard native · Halo2, 2 actions (`orchard`) | 18,929 | +4,010 | 0 | 19.866 | 87.188 / 127.116 | 390.92× / 245.16× | 543.23× |
| AssetOrchard swap v5 · Halo2 (`asset_orchard_swap`) | 20,999 | +4,063 | 0 | 77.690 | 381.113 / 403.715 | 1,708.77× / 1,534.13× | 1,725.28× |
| AssetOrchard private egress v3 (`asset_orchard_egress`) | 16,488 | +67 | 0 | 77.478 | 382.565 / 396.910 | 1,715.28× / 1,417.27× | 1,696.20× |
| NFT mint (`nft_mint`) | 11,264 | +892 | 32 | 0.243 | 0.688 / 0.775 | 3.08× / 2.47× | 3.31× |
| NFT offer accept (`nft_offer`) | 11,205 | -207 | 22 | 0.264 | 0.242 / 0.269 | 1.09× / 0.95× | 1.15× |
| Governance amendment · 3v (`governance`) | 22,538 | +23,160 | 0 | 1.478 | 1.521 / 1.554 | 6.82× / 6.08× | 6.64× |

**Auxiliary figures**

| Figure | Value | Source and status |
|---|---|---|
| PQ Binius verification (`PqPaymentV1`) | `22.378 / 22.956 ms` CPU p50 / p95 | Internal payment in the follow-up. The prior `45 ms` allowance equals `202×` plain and remains covered. |
| FastPay `order_signing_bytes` | ≈ `4.5 kB` | Implied by the legacy floor `35 = 25 + 9 + 1`. |
| FastPay per-vote certificate bytes | ≈ `8.8 kB` | `(48,577 − ≈4,500) / 5`. |
| Live empty round | `1.86 s` median / `2.60 s` p90 | Dec 15 handoff; **6 validators**. No 25-validator figure exists. |
| Target round time | `< 3.0 s` p50 / `< 3.5 s` p90 | Dec 15 handoff. |
| Proposer apply target | `< 350 ms` wall clock, 8-core validator | **Design target set by this spec.** It is about 31% of the `1.14 s` p50 headroom (`3.0 − 1.86`). It is not derived from measurement and is not a consensus rule. |

*Measurement notes.*
- Halo2 verification fans out over 8 Rayon threads: AssetOrchard CPU is about `4.9×` its wall clock, native Orchard about `4.4×`.
- SP1 Groth16 verification is effectively single-threaded (`325.363 ms` clock, `330.429 ms` CPU).
- FastSwap wall clock exceeds CPU because the fixture includes a local WAL `fsync`.
- The FastSwap fixture carries `quorum_votes = 10` (`FeeScheduleV1.benchFastSwap`): the total vote-signature count across the settlement's certificates on the 6-validator, 5-of-6 fixture.

### 2.2 Existing Fee Enforcement and Metering Paths

- **Burn.** All paying paths burn `fee_charged`. `FEE_COLLECTOR_ADDRESS` ([`crates/execution/src/entrypoints.rs`](../../crates/execution/src/entrypoints.rs)) is only a burn sink for `OrchardDepositV1`. Rejected transparent transactions burn declared fees once `rejected_tx_fee_v2_activation_height` is active ([`crates/execution/src/rejected_fee_claim.rs`](../../crates/execution/src/rejected_fee_claim.rs)).
- **Transparent and asset.** [`crates/execution/src/fees_offer_planning.rs`](../../crates/execution/src/fees_offer_planning.rs) charges `max(1, ceil_div(bytes, 512))` plus creation reserves and a signature term: `128` for SLH-DSA root or successor (`+1` with the everyday ML-DSA-87 approval), `0` for ML-DSA-65/87.
- **SP1 ops.** All 7 SP1 Groth16 asset ops carry no proof charge: `NavReserveSubmit`, `SolanaBridgeProof`, `YoloTargetSubmitV1`, `ArcHeaderSync`, `VaultBridgeDepositPropose`, `VaultBridgeDepositFinalize`, `NavOverlay`.
- **Legacy `NavReserveSubmit` floor of 37.** The asset path meters `tx_id_preimage_bytes` (≈ `13.7 kB`, 27 quanta) plus the 10-atom packet reserve. v1 meters the `14,801 B` serialized payload (29 quanta).
- **FastPay v3.** [`owned_transfer.rs`](../../crates/execution/src/owned_transfer.rs) and [`owned_transfer_recovery.rs`](../../crates/execution/src/owned_transfer_recovery.rs) charge `25 + ceil_div(order_signing_bytes, 512) + 1_000 × max(outputs − inputs, 0) + inputs` after `fastpay_fee_v1_activation_height`. `OwnedDeposit` checks only `fee_pft > 0`.
- **FastSwap.** [`crates/execution/src/fastswap.rs`](../../crates/execution/src/fastswap.rs) checks only `fee_burn_pft > 0` per party. `FastSwapPolicyV1.fee_schedule_hash` ([`crates/types/src/fastswap_types.rs`](../../crates/types/src/fastswap_types.rs)) is not verified.
- **Orchard and AssetOrchard.** [`crates/node/src/orchard_state_application.rs`](../../crates/node/src/orchard_state_application.rs):
  - sets the minimum fee to `0` when `value_balance <= 0`, and uses a 1 MiB byte quantum otherwise;
  - rejects nonzero fees on `ShieldedSwapV1`;
  - charges `0` on private egress and private primary issue/redeem.
- **PQ Binius.** [`crates/execution/src/pq_proof_quota.rs`](../../crates/execution/src/pq_proof_quota.rs) and [`crates/types/src/pq_proof_quota.rs`](../../crates/types/src/pq_proof_quota.rs) start at `PQ_REHEARSAL_MIN_FEE = 1`, scaled by `10_000..160_000` bps (`Exit` capped at `20_000`), with a quota of 4 proofs per block.
- **Block meters.**
  - `MAX_BATCH_TRANSACTIONS = 1024` and `MAX_BATCH_PAYLOAD_BYTES = 1_048_576` ([`crates/mempool_dag/src/lib.rs`](../../crates/mempool_dag/src/lib.rs)).
  - `DEFAULT_VERIFICATION_UNITS = 4096`, disabled when `root_account_hash.is_none()` ([`crates/node/src/account_block_budget.rs`](../../crates/node/src/account_block_budget.rs)).
  - `check_orchard_block_budget` allows 128 units and is disabled when `orchard_resource_limits_v1 == false` ([`crates/node/src/consensus_artifacts.rs`](../../crates/node/src/consensus_artifacts.rs)).

### 2.3 Verified Hardening Gaps

| ID | Severity | Gap in `2449b304b` | Fixed by |
|---|---|---|---|
| **G-1** | Critical | AssetOrchard actions and zero-balance `OrchardV1` accept `0` fee for `87–383 ms` of Halo2 CPU | 4.2, 4.4 |
| **G-2** | Critical | SP1 ops pay no proof fee and face no block proof budget (~70 per block, ~23.1 s CPU, ~2,590 atoms) | 4.2, 4.6 |
| **G-3** | High | FastSwap needs 2 atoms for `183,049 B`; `OwnedDeposit` needs 1 atom | 4.2 |
| **G-4** | High | FastPay v3 meters only the ≈`4.5 kB` order, not votes or retained state | 4.2, 3.4 |
| **G-5** | High | Orchard budget weights AssetOrchard at `2×` native against a measured `≈ 4.4×`, allows 8 swaps per block (`≈ 3.06 s` CPU), and can be switched off | 3.3, 4.6 |
| **G-6** | High | Signature verified before the fee check; no pre-verification proof budget | 4.5 |
| **G-7** | High | No fee burned when a ZK proof is invalid | 4.4, 4.5 |
| **G-8** | Medium | PQ fee of 1 atom for a `24–45 ms` proof; no ML-DSA-87 surcharge; NAV mint and NFT mint underpriced | 3.2 |
| **G-9** | Medium | Validator-signed `GovernanceActionBatch` has no per-block cap | 4.6 |

---

## 3. Consensus Constants (`fee-schedule-v1`)

Every value is a fixed consensus constant or a deterministic genesis/governance parameter. None may depend on wall-clock time, mempool depth, CPU speed, or disk encoding. "Lean field" names the field of `FeeScheduleV1.v1Params`.

### 3.1 Activation and Cutover Parameters

| Attribute | Type | Fresh 25-validator genesis | Legacy genesis | Rule |
|---|---|---|---|---|
| `Genesis::fee_schedule_v1_activation_height` | `Option<u64>` | `Some(1)` | `None` | `Some(0)` **MUST** be rejected by `Genesis::validate` |
| `GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT` (`"fee_schedule_v1_activation_height"`) | governance parameter | Optional | Optional | Earliest positive height wins (Section 4.8) |
| `fee_schedule_v2_activation_height` | governance amendment | Unset | Unset | Earliest positive height wins. Must be strictly after the amendment block. Only modifies active v1 pricing. |
| `Genesis::fastpay_compact_recovery_activation_height` | `Option<u64>` | `Some(1)` | `None` | Required for 25 validators and 64 FastPay inputs |
| `Genesis::fastpay_pruning_v1_activation_height` | `Option<u64>` | `Some(1)` | `None` | Selects the prunable FastPay state tier |
| `Genesis::orchard_resource_limits_v1` | `bool` | `true` | Unchanged | Ignored once v1 is active |

### 3.2 Fee Formula Constants

Each payload quantum and each state quantum costs `1` atom. **Basis codes** state how each value was obtained:
- **E** = carried over from existing code.
- **M** = calibrated from `#767` or the follow-up in Section 3.3.
- **X** = extrapolated (provisional, Section 3.3).
- **P** = policy choice with no measurement behind it.

| Constant (Rust prefix `FEE_V1_`) | Lean field | Value | Basis |
|---|---|---:|---|
| `BASE_TX_FEE_ATOMS` | `baseTxFee` | `1` | E: `MIN_TRANSFER_FEE` |
| `PAYLOAD_BYTE_QUANTUM` | `payloadByteQuantum` | `512` B | E |
| `STATE_BYTE_QUANTUM` | `stateByteQuantum` | `256` B | P: retained state costs `2×` per byte what transient payload does |
| `ML_DSA_65_VERIFY_FEE_ATOMS` | `mlDsa65VerifyFee` | `0` | E: covered by payload bytes |
| `ML_DSA_87_VERIFY_FEE_ATOMS` | `mlDsa87VerifyFee` | `10` | M: floor `40` = `1.82×` against `1.43×` p50, `1.56×` p95 |
| `SLH_DSA_VERIFY_FEE_ATOMS` | `slhDsaVerifyFee` | `128` | E: `ROOT_VERIFY_FEE` |
| `EVERYDAY_APPROVAL_FEE_ATOMS` | `everydayApprovalFee` | `1` | E: root total stays `129`; the ML-DSA-87 surcharge is not added on top |
| `FASTPAY_BASE_FEE_ATOMS` | `fastPayBaseFee` | `25` | E |
| `FASTPAY_VOTE_VERIFY_FEE_ATOMS` | `fastPayVoteVerifyFee` | `16` per vote | M at 5 and 17 votes |
| `FASTPAY_INPUT_FEE_ATOMS` | `fastPayInputFee` | `1` per input | E |
| `FASTPAY_NEW_OBJECT_FEE_ATOMS` | `fastPayNewObjectFee` | `1_000` per object | E |
| `FASTPAY_PRUNABLE_STATE_FEE_ATOMS` | `fastPayPrunableStateFee` | `20` | P: flat tier for prunable state |
| `FASTPAY_DEPOSIT_MIN_FEE_ATOMS` | `fastPayDepositMinFee` | `22` | P: equal to the plain floor |
| `FASTSWAP_EXEC_SURCHARGE_ATOMS` | `fastSwapExecSurcharge` | `500` | P, included in the measured fixture’s `1,055` atoms |
| `FASTSWAP_SETTLEMENT_MIN_FEE_ATOMS` | `fastSwapSettlementMinFee` | `1_000` | M, the 10-vote fixture exceeds this minimum (L-7) |
| `SP1_GROTH16_VERIFY_FEE_ATOMS` | `sp1Groth16VerifyFee` | `35_000` per proof | M for `NavReserveSubmit` (`1,481.52×` p50, `1,506.49×` p95); X for the other six ops |
| `ORCHARD_ACTION_PROOF_FEE_ATOMS` | `orchardActionProofFee` | `6_000` per action | M, linear term binds from 3 actions |
| `ORCHARD_BUNDLE_PROOF_MIN_FEE_ATOMS` | `orchardBundleProofMinFee` | `14_000` per bundle | M, covers fixed Halo2 work at 1 and 2 actions |
| `ASSET_ORCHARD_PROOF_FEE_ATOMS` | `assetOrchardProofFee` | `42_000` per proof | M for swap, single-proof egress and private primary. X for dual-proof egress |
| `PQ_BINIUS_PROOF_FEE_ATOMS` | `pqBiniusProofFee` | `4_500` per tx | M for internal payment, retains `202 × 22 = 4,444` coverage |
| `NAV_MINT_WORK_FEE_ATOMS` | `navMintWorkFee` | `40` | M: floor `79` = `3.59×` against `3.11×` p50, `3.40×` p95 |
| `NFT_MINT_WORK_FEE_ATOMS` | `nftMintWorkFee` | `40` | M: floor `76` = `3.45×` against `3.08×` p50, `3.31×` p95 |
| `NFT_OFFER_ACCEPT_WORK_FEE_ATOMS` | `nftOfferAcceptWorkFee` | `20` | P: measured ratio is `1.09×`; the surcharge is a margin for two-sided settlement |

### 3.3 Block Budget Constants

| Constant | Lean field | Value | Consequence |
|---|---|---:|---|
| `BLOCK_PROOF_COMPUTE_UNITS_MAX` | `blockProofComputeUnitsMax` | `4_000` | Total proof units per block |
| `BLOCK_DISCRETIONARY_PROOF_UNITS_MAX` | `blockDiscretionaryProofUnitsMax` | `3_000` | Cap on discretionary proofs; leaves `1,000` for SP1 |
| `SP1_GROTH16_PROOF_UNITS` | `sp1Groth16ProofUnits` | `1_000` | At most 4 SP1 proofs per block |
| `ASSET_ORCHARD_PROOF_UNITS` | `assetOrchardProofUnits` | `1_050` | Two proofs use `2,100` units. Three exceed the discretionary cap |
| `ORCHARD_ACTION_PROOF_UNITS` | `orchardActionProofUnits` | `125` | 8 actions use `1,000` units |
| `ORCHARD_BUNDLE_PROOF_MIN_UNITS` | `orchardBundleProofMinUnits` | `325` | 1 or 2 actions use `325` units per bundle |
| `PQ_BINIUS_PROOF_UNITS` | `pqBiniusProofUnits` | `250` | 4 proofs = `1,000` |
| `PQ_MAX_PROOFS_PER_BLOCK` | `pqMaxProofsPerBlock` | `4` | Enforced in addition to the unit caps |
| `MAX_ORCHARD_ACTIONS_PER_BLOCK` | `maxOrchardActionsPerBlock` | `16` | Eight 2-action bundles use `2,600` units |
| `MAX_GOV_AMENDMENTS_PER_BLOCK` | `maxGovAmendmentsPerBlock` | `4` | Validator-quorum batches only |
| `MAX_GOV_BATCH_BYTES_PER_BLOCK` | `maxGovBatchBytesPerBlock` | `262_144` | 256 KiB; validator-quorum batches only |
| `DEFAULT_MAX_ORCHARD_ACTIONS` | *(not in Lean)* | `8` | Existing per-bundle limit, checked at Stage 1 |

**Proof units per transaction** (`FeeScheduleV1.txProofUnits`):

| Family | Units |
|---|---|
| SP1 Groth16 asset op | `1_000 × max(1, proof_count)` |
| AssetOrchard swap or egress | `1_050 × max(1, proof_count)` |
| AssetOrchard private primary | `1_050 × max(2, proof_count)` |
| Orchard native | `max(125 × orchard_action_count, 325)` |
| PQ Binius | `250 × max(1, proof_count)` |
| All others | `0` |

**Calibration evidence.** The [measurement report](../status/fee-schedule-v1-provisional-measurements-20261215.md) and [raw samples](../../benchmarks/fee-sizing/provisional-shapes-20261215.jsonl) cover all four previously provisional families in this pass, with 13 fixtures and 520 timed samples. The following CPU times are in milliseconds.

| Measured shape | CPU p50 / p95 | Calibration |
|---|---:|---|
| FastPay compact certificate and unwrap, 17/25 | 6.681 / 6.721 and 6.286 / 6.312 | `16` atoms per vote covers the median at the `#767` plain anchor |
| Native Orchard, 1 / 2 / 8 actions | 100.721 / 114.323, 108.823 / 144.310, 226.118 / 257.007 | The bundle minimum covers fixed work. The proof terms at 8 actions are `48,000` atoms and `1,000` units |
| AssetOrchard private primary issue and redeem | 749.187 / 857.816 and 774.542 / 876.250 | The two proofs cost `84,000` atoms and `2,100` units |
| Internal PQ Binius | 22.378 / 22.956 | Retain `4,500` atoms at the minimum multiplier and `250` units |

For the native 1- and 2-action controls, divide CPU p95 by the follow-up plain p50 of 0.230736 ms and round up. The resulting proof targets are `496 × 22 = 10,912` and `626 × 22 = 13,772` atoms. Both fit under 14,000. For private redeem, the `#767` plain p95 of 0.234 ms gives `3,745 × 22 = 82,390` after rounding the ratio up. The pair pays 84,000 proof atoms.

**Remaining T-13 measurements.** Recheck signed v1 payload sizes and funded native bundles on the release host.

| Unmeasured shape | Schedule | Check before reset |
|---|---|---|
| Six SP1 ops other than `NavReserveSubmit` | `35_000` atoms and `1_000` units per proof | Fee ÷ 22 ≥ the op's p50 ratio and like-for-like p95 ratio, wall clock ≤ `NavReserveSubmit`'s |
| Egress with association-tree proof | `84_000` proof atoms and `2_100` units | Check the original `2 × 382.565 ms` median assumption and p95 fee coverage |
| FastSwap with 17/25 certificates | `16` atoms per vote across certificates | Compare the encoded settlement floor ÷ 22 to the measured CPU p50 ratio |

**Gate.** The fresh-genesis reset **MUST NOT** proceed until the benchmarks of test **T-13** (Section 6.2) are recorded. If a measurement violates its assumption, the constant **MUST** be refit and the Lean constants regenerated before the reset (decision D-6).

### 3.4 Canonical State Bytes Table

`canonical_state_bytes(tx)` is this table, identical to `FeeScheduleV1.canonicalStateBytes`. Implementations **MUST NOT** substitute a measured state delta. "Fixture Δ" is informative.

| Lean family | Transaction types | `canonical_state_bytes` | State quanta | Fixture Δ (B) |
|---|---|---:|---:|---:|
| `transparentTransfer` | `SignedTransfer` and the fallback set defined below | `256` if the destination account is absent from `pre_tx_state`, else `0` | 1 or 0 | -1 / +48 / +17 |
| `fastPayCert` | `OwnedTransferOrderV3` certificate | `49_408` | 193 | +49,436 legacy, +67,832 / +179,494 active (5 / 17 votes) |
| `fastPayUnwrap` | `OwnedUnwrapOrderV3` | `41_472` | 162 | +41,600 legacy, +57,269 / +168,931 active (5 / 17 votes) |
| `fastPayDeposit` | `OwnedDeposit`, FastLane `Deposit` | `256` (not charged; Section 4.2 item 3) | — | — |
| `fastLaneCertificate` | FastLane `Redeem`, `AnchorCheckpoint`, `Control`, `IssuerControl` | `0` (fixed record reserve below) | 0 | — |
| `fastSwapSettlement` | FastSwap certified settlement | `9_472` | 37 | +9,405 |
| `sp1Groth16Asset` | The 7 SP1 Groth16 asset ops | `5_120 × max(1, proof_count)` | 20 per proof | +4,965 |
| `navCoinMint` | NAVCoin mint at NAV | `4_096` | 16 | +3,901 |
| `orchardNative` | `OrchardV1`, `OrchardDepositV1`, `OrchardWithdrawV1` | `2_048 × max(1, orchard_action_count)` | 8 per action | +2,290 / +4,010 / +13,996 (1 / 2 / 8 actions) |
| `assetOrchardSwap` | `ShieldedSwapV1` | `4_096` | 16 | +4,063 |
| `assetOrchardPrivateEgress` | `AssetOrchardPrivateEgressV1` | `256` | 1 | +67 |
| `assetOrchardPrivatePrimary` | `AssetOrchardPrivatePrimaryIssueV1`, `AssetOrchardPrivatePrimaryRedeemV1` | `4_096` | 16 | +3,487 issue / +2,777 redeem |
| `pqBiniusShielded` | `PqPaymentV1` | `2_048` | 8 | +5,697 including the pair page |
| `nftMint` | NFT mint | `1_024` | 4 | +892 |
| `nftOfferAccept` | NFT offer accept | `0` | 0 | -207 |
| `governanceQuorumBatch` | Validator-quorum `GovernanceActionBatch` | `23_296 × max(1, amendment_count)` | 91 per amendment | +23,160 |
| `governanceRelayedBatch` | `GovernanceActionBatch` with `root_approval.relay_fee` | `23_296 × max(1, amendment_count)` | 91 per amendment | — |

**FastLane primary certificates.** At and after activation, let `B = ceil_div(payload_bytes, 512)` for the complete signed primary JSON transaction and `V` count every vote, including votes on a final checkpoint nested in `ActivateCommittee`. Each accepted filing pays the 1-atom base, the existing 16-atom FastPay rate per vote and a 10-atom reserve for the retained record. This uses the deposit reserve and the measured quorum rate from Section 3.2. The reserve replaces a separate state-byte charge. These are extrapolations from existing rates, without a new CPU measurement.

| Operation | Minimum submission fee in native atoms | Record priced |
|---|---|---|
| `Redeem` | `1 + B + 16 × V + 10` | Spent exit claim ID |
| `AnchorCheckpoint` | `1 + B + 16 × V + 10` | Checkpoint anchor |
| `Control` | `1 + B + 16 × V + 10` | Certified control state |
| `IssuerControl` | `1 + B + 16 × V + 10 + sig_fee(issuer)` | Certified control state and issuer authorization |

The additional issuer verification costs 10 for ML-DSA-87, 128 for SLH-DSA alone or 129 with everyday approval. The ML-DSA-65 sponsor signature costs zero beyond its payload bytes. For a synthetic 65,536-byte filing with five votes the minimum is 219 atoms, or 348 with dual issuer approval.

The submitter attaches `submission_fee` (`fee_payer`, `sequence`, `fee_pft`, `public_key_hex`, `signature_hex`) to the operation. A funded fee account as defined in Section 4.4 signs the entire canonical primary, including the chain-bound certificate and fee fields with only `signature_hex` cleared, under `postfiat.fastlane.submission_fee.v1`. The transaction ID includes the signature. Missing or insufficient payment fails before verification. A successful filing consumes the sponsor's next sequence and burns the full declared fee while preserving the account reserve. Rejection consumes neither funds nor sequence.

A sponsor can pay for any exit, including an issued-asset exit. The destination receives the full certified amount. A checkpoint's pending native reserve burn is additional to the submission fee and cannot satisfy the minimum. The receipt reports their checked sum once. An already anchored certificate cannot be charged again. Before activation the legacy form omits the fee in both JSON and canonical bytes and retains the original execution and receipts.

**Classification (fail-closed).**
- A transaction is classified by its type, using the row that lists it.
- `transparentTransfer` is the fallback **only** for transparent and asset transaction types that carry no ZK proof and no quorum certificate.
- Under v1, a transaction type that carries a ZK proof or quorum certificate and is not listed above **MUST** be rejected at Stage 1.
- The Rust classifier **MUST** be an exhaustive match over transaction types with no wildcard arm (test T-10).

The FastPay state allowances are fitted to the 5-vote fixture and do not grow with committee size (limitation L-2).

---

## 4. Normative Fee Formulas and Admission Rules

### 4.1 Deterministic Inputs, Arithmetic, and Burn Invariant

1. **Inputs.** The minimum fee is a pure function of the Section 3 constants and the metrics below, each derived only from canonical transaction bytes, block height, and `pre_tx_state`. They map one-to-one to the Lean structure `FeeScheduleV1.TxMetrics`.

   | Metric | Lean field | Derivation |
   |---|---|---|
   | Family | `family` | Section 3.4 |
   | Signature scheme | `sigScheme` | Scheme of the fee-authorizing signature. Ignored by families whose formula has no `sig_fee` term. |
   | `payload_bytes` | `payloadBytes` | Section 1 |
   | New-account flag | `createsNewAccount` | Destination account absent from `pre_tx_state` |
   | `creation_reserve` | `creationReserve` | Section 1 |
   | `quorum_votes` | `quorumVotes` | Count of validator vote signatures across all certificates in the transaction |
   | `input_count`, `output_count` | `inputCount`, `outputCount` | Owned objects consumed and created |
   | `proof_count` | `proofCount` | Count of Groth16, Halo2, or Binius proofs carried |
   | `orchard_action_count` | `orchardActionCount` | Orchard actions in the bundle |
   | `governance_work` | `governanceWork` | Section 1 |
   | `amendment_count` | `amendmentCount` | `amendments.len()` |
   | Pruning flag | `fastPayPruningActive` | `block_height >= fastpay_pruning_v1_activation_height` |
   | PQ multiplier | `pqMultiplierBps` | Existing epoch multiplier from the block-parent state (constant within a block), after the `Exit` cap |

2. **Arithmetic.** All calculations **MUST** use checked integers (`u64` results, `u128` intermediates). Overflow **MUST** reject the transaction deterministically.
3. **Burn invariant.** Whenever a fee is debited, `fee_charged == declared_fee == fee_burned`, `declared_fee >= effective_minimum_fee`, and `balance_after + fee_burned == balance_before` (`FeeScheduleV1.applyFeeBurn`).
4. **No burn without authentication.** A fee **MUST NOT** be debited unless it was authenticated by a verified signature (class S) or a verified proof (class P).

### 4.2 Per-Family Minimum Fee Equations

Let:

- `byte_fee = ceil_div(payload_bytes, 512)`
- `state_fee = ceil_div(canonical_state_bytes(tx), 256)`
- `sig_fee(alg)`: `0` for ML-DSA-65; `10` for ML-DSA-87; `128` for SLH-DSA root/successor; `129` for SLH-DSA root with everyday approval (`FeeScheduleV1.sigVerifyFee`).

The equations below give the resource price in `FeeScheduleV1.minimumFee`.

**Prepaid everyday key change.** The first appointment prepays one everyday key change. While `free_edit` remains available, quote, admission and execution allow `ReplaceEverydayKey` for **0 atoms** under v1. A successful zero-fee replacement consumes the credit. Enabling the FastPay guard or tightening an existing spending limit can use the same credit under `can_use_prepaid_edit`. Once consumed, the ordinary minimum applies. The credit is applied outside the Lean resource price.

1. **Transparent (`transparentTransfer`):** `max(1, byte_fee + sig_fee + state_fee + creation_reserve)`
2. **FastPay v3 certificate and unwrap:**
   - Certificate (`fastPayCert`): `25 + byte_fee + 16 × quorum_votes + input_count + 1_000 × max(output_count − input_count, 0) + fastpay_state_fee`
   - Unwrap (`fastPayUnwrap`): `25 + byte_fee + 16 × quorum_votes + input_count + fastpay_state_fee`
   - Before v2, the v1 floor applies at settlement, reveal, decision or fence replay height. From v2, a quorum certificate whose signed `valid_from_height` predates v1 retains its pre-v1 floor through these steps. New votes still require the current settlement floor. Pruning discounts continue to use the settlement height. Authority, validity windows and the signed burn are unchanged.
   - `fastpay_state_fee = 20` if the pruning flag is set, else `state_fee`. `byte_fee` covers the full certificate bytes.
3. **FastPay deposit (`fastPayDeposit`):** `max(22, byte_fee + sig_fee + creation_reserve)`, with `creation_reserve = 10` for the created owned object. There is no `state_fee` term; the reserve prices the object.
   - From v2, a guarded `OwnedDeposit` carrying an everyday signature followed by a root signature uses the dual-signature rate (129 atoms). Before v2, it uses the everyday rate (10 atoms). Single-signature deposits and tagged root witnesses keep their existing rates.
   - **FastLane primary certificates** use the separate `fastLaneCertificate` equation in Section 3.4. Its `sigScheme` denotes the issuer scheme when present and ML-DSA-65 otherwise.
4. **FastSwap settlement (`fastSwapSettlement`):** `max(1_000, byte_fee + 16 × quorum_votes + 500 + state_fee)`
   - `declared_fee` is the sum of both parties' `fee_burn_pft`.
   - Each party **MUST** burn at least `ceil_div(minimum_fee_v1, 2)`. This split is not modeled in Lean.
5. **SP1 Groth16 asset ops (`sp1Groth16Asset`):** `byte_fee + sig_fee + 35_000 × max(1, proof_count) + state_fee + creation_reserve`
6. **NAVCoin mint (`navCoinMint`):** `byte_fee + sig_fee + 40 + state_fee + creation_reserve`
7. **Orchard native (`orchardNative`):** `byte_fee + max(6_000 × orchard_action_count, 14_000) + state_fee + creation_reserve`
   - Enforced for every bundle regardless of `value_balance`.
   - There is no `sig_fee` term (see Section 4.4 rule 7).
8. **AssetOrchard swap and private egress (`assetOrchardSwap`, `assetOrchardPrivateEgress`):** `byte_fee + 42_000 × max(1, proof_count) + state_fee`
   - A `ShieldedSwapV1` counts as one proof before v2. From v2, circuit `asset_orchard.swap.split.v1` counts as two proofs (84,000 proof atoms and 2,100 proof units). Other swaps count as one. A single-proof egress counts as one and egress with an association-tree proof counts as two.
   - There is no `sig_fee` term, because the relayer-fee signature is restricted to ML-DSA-65 (Section 4.4 rule 2).
9. **AssetOrchard private primary (`assetOrchardPrivatePrimary`):** `byte_fee + 42_000 × max(2, proof_count) + state_fee`
10. **PQ Binius (`pqBiniusShielded`):** `scale_fee_bps(4_500, multiplier_bps) + byte_fee + state_fee + creation_reserve`
    - `scale_fee_bps(base, bps) = ceil_div(base × max(10_000, bps), 10_000)` (`FeeScheduleV1.scaleFeeBps`).
    - With the unchanged multiplier bounds (`160_000` bps; `Exit` `20_000` bps), the proof term is `4,500–72,000` atoms (`9,000` for `Exit`).
    - A `PqPaymentV1` **MUST** carry exactly one Binius proof; any other count is rejected at Stage 1.
11. **NFT mint (`nftMint`):** `byte_fee + sig_fee + 40 + state_fee + creation_reserve`.
    **NFT offer accept (`nftOfferAccept`):** `byte_fee + sig_fee + 20 + state_fee`.
12. **Governance:**
    - Validator-quorum batch (`governanceQuorumBatch`): `0`. It is bounded by the governance caps of Section 4.6.
    - Relayed batch (`governanceRelayedBatch`): `max(1, byte_fee + governance_work + state_fee)`. The governance caps do not apply to it. Its state is priced at the same rate as all other retained state, and it is bounded by `MAX_BATCH_PAYLOAD_BYTES`. Existing governance authorization checks are unchanged (limitation L-8).

`effective_minimum_fee` equals `minimum_fee_v1` when v1 is active at the block height, and the exact legacy fee otherwise (`FeeScheduleV1.effectiveMinimumFee`).

### 4.3 Minimum Floors for the 14 Benchmarked Families

Each floor is the Section 4.2 formula applied to the Lean `bench*` fixture metrics, machine-checked by [`FeeScheduleV1.v1_params_concrete_floors`](../../formal/lean/fee-schedule-v1/FeeScheduleV1/Safety.lean).

| Family | Derivation | Current | **v1 floor (atoms)** | PFT | Fee ÷ 22 | CPU ratio p50 (8w) | p95 ÷ plain p95 | Proof units |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Plain payment | `22` | 22 | **22** | 0.000022 | 1.00× | 1.00× | 1.00× | 0 |
| Everyday payment | `30 + 10` | 30 | **40** | 0.000040 | 1.82× | 1.43× | 1.56× | 0 |
| Root payment | `137 + 129` | 266 | **266** | 0.000266 | 12.09× | 7.84× | 8.05× | 0 |
| FastPay cert, 5 votes (unpruned / pruned) | `25 + 95 + 80 + 1 + 193` / `… + 20` | 35 | **394 / 221** | 0.000394 / 0.000221 | 17.91× / 10.05× | 7.01× | 13.23× | 0 |
| FastPay unwrap, 5 votes (unpruned / pruned) | `25 + 88 + 80 + 1 + 162` / `… + 20` | 28 | **356 / 214** | 0.000356 / 0.000214 | 16.18× / 9.73× | 6.42× | 6.59× | 0 |
| FastSwap settlement, 10 votes | `max(1000, 358 + 160 + 500 + 37)` | 2 | **1055** | 0.001055 | 47.95× | 26.03× | 54.22× | 0 |
| NAVCoin reserve submit (SP1) | `29 + 35000 + 20 + 10` | 37 | **35059** | 0.035059 | 1,593.59× | 1,481.52× | 1,506.49× | 1,000 |
| NAVCoin mint | `23 + 40 + 16` | 23 | **79** | 0.000079 | 3.59× | 3.11× | 3.40× | 0 |
| Orchard native, 2 actions | `37 + max(12000, 14000) + 16` | 0 | **14053** | 0.014053 | 638.77× | 390.92× | 543.23× | 325 |
| AssetOrchard swap | `42 + 42000 + 16` | 0 | **42058** | 0.042058 | 1,911.73× | 1,708.77× | 1,725.28× | 1,050 |
| AssetOrchard private egress | `33 + 42000 + 1` | 0 | **42034** | 0.042034 | 1,910.64× | 1,715.28× | 1,696.20× | 1,050 |
| NFT mint | `22 + 40 + 4 + 10` | 32 | **76** | 0.000076 | 3.45× | 3.08× | 3.31× | 0 |
| NFT offer accept | `22 + 20` | 22 | **42** | 0.000042 | 1.91× | 1.09× | 1.15× | 0 |
| Governance quorum batch | `0` | 0 | **0** | 0 | Quorum-gated | 6.82× | 6.64× | 0 |

**Notes on the table.**
- **FastSwap.** Ten votes cost `160` atoms. The schedule returns `1,055`. Each party must pay at least `ceil_div(1055, 2) = 528`, for a combined burn of at least `1,056`.
- **Root payment.** `137 = ceil(69,684 / 512)`; `129 = 128 + 1`.
- **Proof families.** Every measured proof-bearing floor exceeds both its p50 ratio and its like-for-like p95 ratio.
- **Non-proof families** are calibrated to p50. Two fall below p95: pruned FastPay cert (`10.05×` against `13.23×`) and FastSwap (`47.95×` against `54.22×`). The gap is under `3 ms` CPU per transaction and is accepted (L-7).

**Follow-up fixtures.** These totals project the calibrated rules onto the measured JSON payloads, with no new accounts and the minimum PQ multiplier. The signed v1 envelope can change the byte fee. `FeeScheduleV1.v1_calibrated_fixtures` checks the pruned FastPay and proof rows separately from the canonical vectors.

| Shape | Calculation in atoms | Floor | Units |
|---|---|---:|---:|
| Active FastPay cert, 5 votes | `25 + 131 + 80 + 1 + 20` | 257 | 0 |
| Active FastPay unwrap, 5 votes | `25 + 121 + 80 + 1 + 20` | 247 | 0 |
| FastPay cert, 17 votes | `25 + 349 + 272 + 1 + 20` | 667 | 0 |
| FastPay unwrap, 17 votes | `25 + 339 + 272 + 1 + 20` | 657 | 0 |
| Native Orchard, 1 action | `25 + 14,000 + 8` | 14,033 | 325 |
| Native Orchard, 2 actions | `37 + 14,000 + 16` | 14,053 | 325 |
| Native Orchard, 8 actions | `113 + 48,000 + 64` | 48,177 | 1,000 |
| Private primary issue or redeem | `69 + 84,000 + 16` | 84,085 | 2,100 |
| Internal PQ Binius | `390 + 4,500 + 8` | 4,898 | 250 |

Moving from 5 to 17 active votes adds `111,662 B` and `192` vote atoms per certificate. Without pruning the 17-vote floors are `840` and `799` atoms (L-2). Dual-proof egress remains unmeasured and costs `84,001 + byte_fee` atoms and `2,100` units.

A 17-signature governance amendment is about `100–130 KiB`. One fits within `MAX_GOV_BATCH_BYTES_PER_BLOCK`; two fit only if their combined size is at most 256 KiB.

### 4.4 Fee Carriers, Fee Authorization, and Privacy Trade-Off

**Carrier classes.** Every proof-bearing transaction is in exactly one class, decided at Stage 1 from its type and bytes.

| Class | Fee authenticated by | Transactions |
|---|---|---|
| **S** (signature-authenticated) | A transparent account's signature that satisfies the commitment rule below | FastLane primary certificate submissions, the 7 SP1 Groth16 ops, all four AssetOrchard actions and a `PqPaymentV1` whose fee is debited from a signing transparent account |
| **P** (proof-authenticated) | A verified proof, together with the funding signature for a transparent deposit | `OrchardV1`, `OrchardDepositV1`, `OrchardWithdrawV1` and every other `PqPaymentV1` |

**Fee-authorization commitment (consensus rule).** A carrier is class S only if its fee-authorizing signature covers a preimage that commits to all of:

1. a domain tag and the chain ID;
2. the fee-payer account and its replay-protection value;
3. `declared_fee`;
4. every byte of the canonical transaction other than that signature itself, **including all proof bytes and public inputs**.

Consequences:

- For class S, replacing or altering the proof invalidates the signature. The transaction then fails Stage 4 and is skipped with no fee burned. A third party, including the block proposer, cannot turn a payer's valid authorization into a `tec_invalid_proof` burn.
- A fee is burned on an invalid proof only when the payer signed over that exact proof.
- If the existing signing preimage of a listed class-S type omits any item above, the Rust PR **MUST** either extend the preimage (gated on v1 activation) or classify the type as class P. Whether each existing preimage already complies is **not verified** at `2449b304b`; test T-6 checks it per type.

**Fee accounts.** An ML-DSA-65 fee key can use its legacy 20-byte address. On a root-profile chain, `fee_payer_address_v1` also derives a fundable address as `pf` plus the lowercase hex of the first 32 bytes of the genesis-selected chain hash over `"postfiat.address.v2\0ML-DSA-65\0" ‖ public_key`. A normal root-profile transfer can fund this dedicated fee account. The key must derive the address and match any recorded public key. Accounts with root authority cannot be debited by this mechanism.

**AssetOrchard (`relayer_fee_pft`).** AssetOrchard notes carry issued assets, so the fee cannot come from shielded value.

1. `ShieldedSwapV1`, `AssetOrchardPrivateEgressV1`, `AssetOrchardPrivatePrimaryIssueV1`, and `AssetOrchardPrivatePrimaryRedeemV1` **MUST** carry a transparent `relayer_fee_pft`. `declared_fee` is its amount.
2. It **MUST** be authorized by an **ML-DSA-65** signature of a funded transparent account; other schemes are rejected at Stage 1. `sig_fee` is therefore `0`, matching the Lean formula.
3. The signed preimage is `"postfiat/fee-schedule-v1/relayer-fee" ‖ chain_id ‖ fee_payer ‖ sequence ‖ relayer_fee_pft ‖ H(action)`.
   - `action` is the canonical action bytes including all proofs and excluding the relayer signature.
   - `H` is the chain's existing transaction-ID hash.
   - The exact byte layout is fixed in the Rust PR and pinned by T-6 vectors.
4. Replay protection is the fee payer's **account sequence number**, checked and consumed exactly as for a transparent transfer from that account. Other class-S types keep their existing replay mechanism.
5. The `verified.fee == 0` guard in [`crates/node/src/orchard_state_application.rs`](../../crates/node/src/orchard_state_application.rs) **MUST** be replaced, when v1 is active, by the Section 4.5 pipeline.

**Native Orchard.**

6. `OrchardV1` and `OrchardWithdrawV1` **MUST** have `value_balance >= action.fee >= minimum_fee_v1`, with the fee in excess of any withdrawn amount. `declared_fee` is `action.fee`. Zero-`value_balance` bundles are rejected.
7. `OrchardDepositV1` is **class P**. Its transparent envelope **MUST** declare `payload.fee >= minimum_fee_v1`. The funding transfer sends `payload.amount + payload.fee` to the burn sink and pays its own transfer fee. The inner Orchard `action.fee` stays zero. The depositor may sign with any scheme its account supports. No `sig_fee` is charged, because the Lean `orchardNative` formula has none (L-10).

The deposit funding signature covers the transfer. When active, [`orchard_deposit_binding`](../../crates/privacy_orchard/src/verify.rs) also commits to the bundle effects, excluding the Halo2 proof bytes. The Orchard signatures bind back to the signed transfer through `external_binding_hash`. A proposer can therefore corrupt the proof while leaving the funding signature valid. Burning a fee on that failure would charge the depositor without authorization. Class P preserves the existing signing format and replay rules.

**Privacy linkage (accepted trade-off).** The fee payer and its signature over the action digest are public. An observer learns which account sponsored a shielded action and can correlate actions by sponsor. Note contents, amounts, and counterparties stay shielded.
- Mitigations: submit through a third-party relayer, or use a fresh fee-only account.
- An in-circuit PFT fee would remove the linkage. It requires a Halo2 circuit change and re-audit, and is deferred to a v2 circuit (decision D-2).

### 4.5 Admission Pipeline: Mempool, Block, and Invalid Proofs

**Stages (consensus rule).** Every entrypoint **MUST** run these in order and stop at the first failure.

| Stage | Check |
|---|---|
| **1. Structural** | Canonical parse; size and count limits (`MAX_BATCH_PAYLOAD_BYTES`, at most 8 actions per Orchard bundle, exactly one proof per `PqPaymentV1`); family and carrier-class classification; metric extraction. |
| **2. Fee and budget gate** | `FeeScheduleV1.admitBlockTx`, in this order: (a) `declared_fee >= effective_minimum_fee` → `rejectedFeeTooLow`; (b) total proof units → `rejectedProofBudget`; (c) discretionary units → `rejectedDiscretionaryBudget`; (d) PQ proof count, then Orchard action count → `rejectedFamilyQuota`; (e) governance caps → `rejectedGovBudget`. Then the signature-unit check `account_verification_units + tx_sig_units(tx) <= 4096` (existing rejection code). Integer arithmetic only. |
| **3. Preconditions** | Every state-dependent validity check that needs no cryptography, against `pre_tx_state`. Class S requires `fee_payer_balance >= declared_fee` and a current replay-protection value. A deposit requires a fundable transfer with the next account sequence. All proof-bearing transactions: nullifiers unspent, anchors recognized, and every other condition whose failure would make Stage 6 fail. |
| **4. Signatures** | Verify the fee-authorizing signature and all other signatures, including certificate votes. |
| **5. ZK proof** | SP1 Groth16, Halo2, or Binius verification. Its result is a pure function of the verifying key, public inputs, and proof bytes; it reads no ledger state. |
| **6. Apply** | Execute the operation; debit and burn `declared_fee`. |

**Counter rules (consensus).**

1. The proof-unit, discretionary, PQ, Orchard-action, and governance counters advance to the Stage 2 `next` state if and only if the transaction passes Stages 3 and 4. They stay advanced whatever happens at Stages 5 and 6.
2. `account_verification_units` advances by `tx_sig_units(tx)` for every transaction that enters Stage 4, whether or not its signatures verify. A proposer therefore cannot force more than `4096` units of signature verification per block.
3. v1 does not change existing weights, but it requires that every signature verified at Stage 4, including certificate vote signatures, carry a nonzero weight. Whether the current weights already satisfy this is **not verified** at `2449b304b`; T-7 checks it.

**Outcome of a failure inside a block (consensus).**

| Failure | Recorded result | Fee burned | Sig units | Proof units | Other state | Block |
|---|---|---|---|---|---|---|
| Stage 1, 2, or 3 | Skipped | No† | No | No | None | Valid |
| Stage 4 | Skipped | No† | **Yes** | No | None | Valid |
| Stage 5, class S | `tec_invalid_proof` | **Full `declared_fee`** | Yes | **Yes** | Replay protection consumed; nothing else | Valid |
| Stage 5, class P | — | — | — | — | — | **Invalid** |
| Stage 6, proof-bearing class S | The type's existing execution-failure code | **Full `declared_fee`** | Yes | Yes | Replay protection consumed; nothing else | Valid |
| Stage 6, class P | — | — | — | — | — | **Invalid** |
| Stage 6, no proof | Existing behaviour, unchanged | Existing | Yes | 0 | Existing | Valid |

† v1 burns nothing on a skip. The pre-existing rejected-fee claim for transparent transactions ([`rejected_fee_claim.rs`](../../crates/execution/src/rejected_fee_claim.rs)) keeps its current trigger and scope. Its only change is that it uses `effective_minimum_fee` as the floor. Per Section 4.1 item 4, it cannot debit an unauthenticated fee.

Notes on the table:

- **`tec_invalid_proof`** is the result of `FeeScheduleV1.applyFeeBurn` with `proofValid = false`, proved by `FeeScheduleV1.v1_invalid_proof_still_burns_fee`. Consuming replay protection prevents the same transaction from being included again.
- **Class P failures at Stage 5 or 6 invalidate the block.** Validators stop at the first such failure. For `OrchardDepositV1`, `proof_verification_failed` invalidates the block without debiting the deposit, burning either fee or advancing the depositor’s sequence.
- **Stage 6 failures of proof-bearing class-S transactions** should be rare, since Stage 3 covers the cheap preconditions. They burn the fee because the proof verification has already been spent.

**Block construction and validation (consensus).** The builder and every validator fold the pipeline over the block in canonical order from an empty budget state (`FeeScheduleV1.admitBlockSeq` models the Stage 2 fold). The Lean fold advances counters on admission. This spec advances them only after Stages 3 and 4, so its counters never exceed the Lean ones and the Lean bounds still hold.

**Honest builder (node rule).** A builder **MUST** complete Stages 1–5 for a transaction before including it. It **MUST NOT** include a transaction it knows will be skipped or will fail Stage 5. An invalid proof therefore reaches a block only through a faulty proposer.

**Mempool admission (node rules; advisory, never block-validity).**

1. **Single-transaction gate.** Stage 2 runs against an **empty** budget state with `block_height = tip + 1` and tip state as `pre_tx_state`. This rejects a transaction that underpays or could never fit in a block alone. Cumulative block counters **MUST NOT** be applied.
2. **Conflict checks before any cryptography.** A node **MUST** refuse, without verifying signatures or proofs:
   - a class-S transaction whose (fee payer, replay value) matches a pending transaction;
   - a class-S transaction that would take the payer's cumulative pending `declared_fee` above its tip balance;
   - any transaction revealing a nullifier already revealed by a pending transaction.

   Replacement policy is node policy.
3. **Verify before relay.** A node **MUST** complete Stages 3–5 before relaying a transaction or offering it to its builder.
4. **Invalid proof at intake.** A node **MUST** drop the transaction, **MUST NOT** forward or propose it, and **MUST** penalize the delivering peer, escalating to a ban on repetition. No fee is burned, because nothing reaches the ledger.
5. **Residual exposure.** Mempool verification is not fee-priced. An invalid proof costs one verification at the first-hop node. A valid, non-conflicting proof that expires unincluded costs one verification per node. Both are bounded only by peer rate limits, which are node policy (L-5).

### 4.6 Block Budgets, Reservation, and Builder Priority

**Enforcement (consensus).** Once v1 is active, the Section 3.3 budgets and the signature-unit budget **MUST** be enforced in every block, regardless of `orchard_resource_limits_v1` or `root_account_hash`. For each transaction, with `units` from Section 3.3:

1. `used_proof_units + units <= 4_000`.
2. If discretionary: `used_discretionary_units + units <= 3_000`.
3. `used_pq_proofs + pq_proofs <= 4`, and `used_orchard_actions + orchard_actions <= 16`.
4. If a validator-quorum governance batch: `used_gov_amendments + amendment_count <= 4` and `used_gov_bytes + payload_bytes <= 262_144`.

**Crowd-out reservation.** Discretionary proofs can use at most `3,000` of `4,000` units, so one single-proof SP1 slot is always available to bridge and NAV reserve proofs regardless of discretionary demand (`FeeScheduleV1.v1_bridge_reserve_slot_preserved`). The reservation is one-directional: SP1 proofs may use all `4,000` units, and nothing is reserved for discretionary proofs or between competing SP1 senders.

**Builder priority (node rule).** Validators **MUST NOT** reject a block for transaction selection or order. Honest builders **MUST** select proof-bearing transactions as follows:

1. **Key:** fee per proof unit. `a` outranks `b` when `fee_a × units_b > fee_b × units_a` (in `u128`). Ties break by ascending transaction ID bytes.
2. **Reserved tier:** take SP1 candidates in priority order while their cumulative units are at most `1,000`.
3. **Open tier:** take all remaining proof-bearing candidates in priority order subject to every cap. A candidate that does not fit is passed over.
4. Transactions with zero proof units follow existing mempool policy.

Floors are static, so block proof capacity can be bought at floor price (costs in Section 4.7; sustained cost in D-1). Fee-per-unit priority lets any user outbid a floor-price sender. A dynamic fee market is out of scope (L-1).

### 4.7 Proof Verification Schedule and Apply-Time Budget

**Reference semantics (consensus).** The result of a block is defined by running the Section 4.5 pipeline strictly sequentially in canonical order. Any implementation schedule **MUST** produce byte-identical results.

**Independence.** Stage 5 reads no ledger state, so every proof in a block can be verified independently of every other, in any order, on any thread. All state-dependent checks belong to Stage 3 and are never parallelized.

**Two-phase schedule (permitted; equivalence is a consensus requirement).**

1. **Phase A, sequential, no ZK.** Fold Stages 1–4 and 6 over the block in canonical order, treating every Stage 5 as "valid". This yields the admitted proof set `A`, whose size is bounded by the Stage 2 caps (at most `4,000` units).
2. **Phase B, concurrent.** Verify the proofs of `A` on a worker pool. Collect results by transaction index.
3. **All valid.** The Phase A result is final and equals the reference semantics.
4. **Class P failure.** The block is invalid.
5. **Class S failure.**
   - Let `i` be the lowest failing index. Restore `pre_tx_state(i)` and record `tec_invalid_proof` for `i`.
   - Continue the reference pipeline **sequentially** from `i + 1`.
   - Reuse every Phase B result already computed. Verify a proof only when it is first admitted without a cached result.

**Verification work bound.**
- A block with no invalid class-S proof (every block from an honest proposer) verifies exactly its admitted set: at most `4,000` units.
- With at least one invalid class-S proof, the work is at most the union of `A` and the final admitted set: at most `8,000` units, part of it sequential. Each such block burns at least one full proof floor of a payer who signed over the invalid proof (L-11).

**Worker threads (node rule).** Validators **MUST** run Phase B with at least 4 worker threads available to Groth16 verification. The 8-core machine is the reference minimum validator hardware.

**Verification cache (node rule, optional).** A node **MAY** cache successful Stage 5 results, keyed by a hash of (verifying key, public inputs, proof bytes), and reuse them at block apply.
- A cache hit **MUST NOT** change any result, counter, or fee. Proof units are consumed as if the proof were verified.
- Stage 3 checks are never cached.
- The cache removes repeat verification for proofs a validator already verified at mempool intake. It does not help with proofs first seen in a block, so the mixes below assume no cache hits.

**Uncached T-15 block mixes.** Each row respects both unit caps and the family limits. CPU columns sum individual fixture percentiles from `#767` (SP1 and swap) and the follow-up (native, private primary and PQ). Costs use the Section 4.3 payloads, minimum PQ multiplier and `NavReserveSubmit` for SP1. These projections cannot establish block latency, an aggregate percentile or a worst-case bound. Reprice signed, funded transactions for the soak.

| Block composition | Units | CPU, all p50 | CPU, all p95 | Floor cost (atoms) |
|---|---:|---:|---:|---:|
| 4 SP1 | 4,000 | 1.32 s | 1.41 s | 140,236 |
| 2 AssetOrchard swaps + 2 two-action bundles + 1 PQ + 1 SP1 | 4,000 | 1.33 s | 1.47 s | 152,179 |
| 6 two-action bundles + 1 AssetOrchard swap + 1 SP1 | 4,000 | 1.36 s | 1.62 s | 161,435 |
| 2 eight-action bundles + 4 PQ + 1 SP1 | 4,000 | 0.87 s | 0.96 s | 151,005 |
| 4 PQ + 3 SP1 | 4,000 | 1.08 s | 1.15 s | 124,769 |
| 1 private primary redeem + 2 two-action bundles + 1 PQ + 1 SP1 | 4,000 | 1.34 s | 1.54 s | 152,148 |
| 8 two-action bundles + 1 PQ + 1 SP1 | 3,850 | 1.22 s | 1.53 s | 152,381 |
| 9 one-action bundles + 1 SP1 | 3,925 | 1.24 s | 1.38 s | 161,356 |

Eight two-action bundles consume `2,600` units. A swap or four PQ proofs would exceed the discretionary cap. Two eight-action bundles use the same 16 actions but only `2,000` units, leaving room for all four PQ proofs. The latter mix fills `3,000` discretionary units for `115,946` atoms before SP1.

**Apply-time status (not demonstrated).**

- **Wall-clock floor.** A Groth16 verification is single-threaded, so any SP1-bearing block takes at least one verification: `≈ 325 ms` at p50 and `352.518 ms` CPU at p95. Phase B brings a 4-SP1 block down to about that floor. Sequential verification would take `≈ 1.32 s`.
- **Halo2.** Two sequential AssetOrchard swaps with 8-thread fan-out take about `2 × 77.690 ≈ 155 ms` on the measured fixture.
- **Consequence.** An uncached SP1-bearing block leaves about `25 ms` of the `350 ms` design target for everything else at p50, and exceeds it at p95. This spec does **not** claim the `4,000`-unit cap meets the apply target.
- **Binding criterion.** The criterion is the round-time targets (`< 3.0 s` p50, `< 3.5 s` p90) under the blocks above on the 25-validator network (test T-15).
- **Round headroom.** The `1.14 s` p50 / `0.90 s` p90 headroom comes from a **6-validator** measurement. Part of it will be consumed by 25-validator vote propagation, which is unmeasured.
- **Decision.** D-5 fixes what happens if the criterion fails.

### 4.8 One-Way Activation and Historical Replay Safety

1. **Effective height.** `effective_activation` is the smaller of the positive genesis height and the positive governance height, or whichever is set, or unset if neither is (`FeeScheduleV1.effectiveActivationHeight`). Height `0` is treated as unset by the resolver and **MUST** also be rejected by `Genesis::validate` and by governance validation.
2. **Activity.** v1 is active at `block_height` iff `effective_activation` is set and `block_height >= effective_activation` (`FeeScheduleV1.isActive`).
3. **Legacy replay.** When v1 is not active, every execution and replay entrypoint **MUST** apply the exact pre-v1 fee, budget, ordering, and signing-preimage rules.
4. **One-way.** Governance **MAY** set an earlier height, provided it is greater than the current height. A committed activation **MUST NOT** be postponed or removed.
5. **Fresh reset.** `Genesis::for_new_chain` **MUST** set `fee_schedule_v1_activation_height`, `fastpay_compact_recovery_activation_height`, and `fastpay_pruning_v1_activation_height` to `Some(1)`.

---

## 5. Formal Verification Mapping (`formal/lean/fee-schedule-v1`)

**Status.**

- **Done.** The Lean 4 package [`formal/lean/fee-schedule-v1`](../../formal/lean/fee-schedule-v1/README.md) (`FeeScheduleV1`: `Types.lean`, `Schedule.lean`, [`Safety.lean`](../../formal/lean/fee-schedule-v1/FeeScheduleV1/Safety.lean); Mathlib-free, no `sorry`) compiles. Its executable `fee_schedule_v1_check` passes the canonical floor vectors offline.
- **Rust comparison.** The [differential test](../../crates/execution/tests/lean_fee_schedule_v1_conformance.rs) compares the Rust fee and proof units for every [canonical vector](formal-proofs-v1.md#model-inventory) with the Lean executable and checks that mutated traces fail.

| Claim in this spec | Lean theorem | Exact scope |
|---|---|---|
| Earliest positive height wins | `FeeScheduleV1.effective_activation_one_way_earliest` | Both heights positive: result is their minimum, ≤ each |
| Legacy rules before activation | `FeeScheduleV1.legacy_replay_preserved_before_activation` | Activation unset, or `height < h` |
| Determinism | `FeeScheduleV1.v1_fee_deterministic` | Equal metrics give equal fees |
| No zero-fee paying family | `FeeScheduleV1.v1_fee_strictly_positive_all_paying_families` | Every family except the validator-quorum batch has minimum fee ≥ 1 |
| Proof fees cover CPU ratios | `FeeScheduleV1.v1_proof_fee_covers_cpu_work` | SP1 ≥ `1482 × 22`; Orchard with ≥ 1 action ≥ `626 × 22` (also covers `496 × 22` for one action); swap ≥ `1709 × 22`; egress ≥ `1716 × 22`; private primary ≥ `3745 × 22`; PQ ≥ `202 × 22`. These are arithmetic facts about the constants, not evidence that the ratios are correct. |
| Larger payload never lowers the fee | `FeeScheduleV1.v1_fee_monotone_in_payload` | Payload bytes only (helper `FeeScheduleV1.ceilDiv_mono`) |
| 100% burn | `FeeScheduleV1.v1_fee_burn_conservation` | Charged = burned ≥ required; balance conserved; state applied iff proof valid |
| Invalid proof still burns | `FeeScheduleV1.v1_invalid_proof_still_burns_fee` | Burned = declared ≥ required; no state applied |
| Budgets hold across a block | `FeeScheduleV1.v1_block_proof_budget_sound` | Total units, discretionary units, PQ proofs, and Orchard actions stay within caps over any sequence (step lemma `FeeScheduleV1.admitBlockTx_preserves_budgets`) |
| Reserved SP1 slot and weights | `FeeScheduleV1.v1_bridge_reserve_slot_preserved` | `4000 − 3000 = 1000`; `1050` per AssetOrchard proof, `2100 ≤ 3000` and `325 ≤ 3000`, `4000 / 1000 = 4`, `3000 / 1050 = 2`; PQ cap `4`; Orchard cap `16` |
| Rejection precedes verification | `FeeScheduleV1.v1_preflight_rejects_before_verify` | Fee too low or total proof budget exceeded implies verification is not invoked. Other rejections skip it by the definition of `FeeScheduleV1.runsCryptoVerify`. |
| Section 4.3 floors | `FeeScheduleV1.v1_params_concrete_floors` | `22, 40, 266, 394, 221, 356, 214, 1055, 35059, 79, 14053, 42058, 42034, 76, 42, 0` |
| Follow-up fees and units | `FeeScheduleV1.v1_calibrated_fixtures` | 5- and 17-vote active pruned certificates and unwraps, native 1/2/8, private primary issue and redeem, internal PQ |

**Not covered by Lean** (left to the Rust tests and benchmarks of Section 6.2):

- **Pipeline.** Stages 1, 3, 4, and 6; the outcome table of Section 4.5; fail-closed classification; the per-bundle 8-action limit; the one-proof rule for `PqPaymentV1`.
- **Fee authorization.** The commitment rule, carrier classes, replay-protection consumption, and whole-block invalidity for class P.
- **Signature units.** The budget itself, consumption on failed signatures, and vote-signature weights.
- **Counters.** The rule that counters advance only after Stages 3–4, and bounds on the governance counters across a sequence. `FeeScheduleV1.admitBlockTx` enforces governance caps per step, but no theorem states the invariant.
- **Schedule.** Equivalence of the two-phase schedule to the reference semantics, the verification cache, and builder priority.
- **Node rules.** All mempool rules.
- **FastSwap.** The per-party split.
- **Fee properties.** Monotonicity in state, votes, or proof count; the p95 ratios `1,506.49×` and `1,725.28×` (these hold arithmetically but are not theorem statements).
- **Empirical matters.** Every provisional assumption of Section 3.3, verification latency, wire encoding, and 25-validator behaviour.

---

## 6. Rust Implementation and Conformance Plan

### 6.1 Rust File Touch Map

| Layer | Files | Change |
|---|---|---|
| **Types and governance** | [`crates/types/src/core_chain.rs`](../../crates/types/src/core_chain.rs), [`crates/types/src/shielded_bridge_governance.rs`](../../crates/types/src/shielded_bridge_governance.rs), [`crates/consensus_cobalt/src/internal_validation.rs`](../../crates/consensus_cobalt/src/internal_validation.rs) | Activation field and resolver; Section 3 constants; Section 3.4 table with exhaustive classifier; governance kind. |
| **Execution fees** | [`crates/execution/src/fee_schedule_v1.rs`](../../crates/execution/src/fee_schedule_v1.rs), [`crates/execution/src/nft_escrow_asset_execution.rs`](../../crates/execution/src/nft_escrow_asset_execution.rs), [`crates/execution/src/fees_offer_planning.rs`](../../crates/execution/src/fees_offer_planning.rs), [`crates/execution/src/entrypoints.rs`](../../crates/execution/src/entrypoints.rs), [`crates/execution/src/rejected_fee_claim.rs`](../../crates/execution/src/rejected_fee_claim.rs) | Height-gated v1 formulas metering `payload_bytes`; reorder `execute_asset_transaction_with_checked_preimage` to the Section 4.5 stages; `tec_invalid_proof` and the Stage 6 outcome; signing preimages that satisfy the commitment rule. |
| **FastPay, FastSwap, PQ** | [`crates/execution/src/owned_transfer.rs`](../../crates/execution/src/owned_transfer.rs), [`crates/execution/src/owned_transfer_recovery.rs`](../../crates/execution/src/owned_transfer_recovery.rs), [`crates/execution/src/fastswap.rs`](../../crates/execution/src/fastswap.rs), [`crates/execution/src/fastswap_bridge.rs`](../../crates/execution/src/fastswap_bridge.rs), [`crates/execution/src/fastlane_primary.rs`](../../crates/execution/src/fastlane_primary.rs), [`crates/execution/src/pq_proof_quota.rs`](../../crates/execution/src/pq_proof_quota.rs) | Full-certificate bytes, vote surcharge, and state fee on FastPay; deposit floor; FastSwap floor and per-party split; PQ base fee, carrier class, and caps. |
| **Orchard, budgets, mempool** | [`crates/node/src/fee_schedule_v1.rs`](../../crates/node/src/fee_schedule_v1.rs), [`crates/node/src/orchard_state_application.rs`](../../crates/node/src/orchard_state_application.rs), [`crates/node/src/consensus_artifacts.rs`](../../crates/node/src/consensus_artifacts.rs), [`crates/node/src/account_block_budget.rs`](../../crates/node/src/account_block_budget.rs), [`crates/mempool_dag/src/lib.rs`](../../crates/mempool_dag/src/lib.rs) | Native Orchard fee and unit minima per bundle; `relayer_fee_pft` carrier; unconditional Section 4.6 counters; signature units on failed signatures; mempool gate, conflict checks, verify-before-relay, drop and penalize; builder priority. |
| **Proof verification schedule** | [`crates/node/src/consensus_artifacts.rs`](../../crates/node/src/consensus_artifacts.rs), [`crates/execution/src/entrypoints.rs`](../../crates/execution/src/entrypoints.rs) | Two-phase schedule of Section 4.7 with a pool of at least 4 workers; sequential fallback; optional verification cache. |
| **Replay and RPC quotes** | [`crates/node/src/execution_actions.rs`](../../crates/node/src/execution_actions.rs), [`crates/node/src/state_commitment.rs`](../../crates/node/src/state_commitment.rs), [`crates/node/src/block_replay_wallet.rs`](../../crates/node/src/block_replay_wallet.rs), [`crates/node/src/lifecycle_queries.rs`](../../crates/node/src/lifecycle_queries.rs), [`crates/node/src/rpc_dispatch.rs`](../../crates/node/src/rpc_dispatch.rs) | Propagate the activation height through replay, mempool, and certified-ledger paths; every `*_fee_quote` RPC returns `effective_minimum_fee`. |

### 6.2 Acceptance and Replay Test Matrix

The matrix defines release checks. Local fixture results do not establish archived replay or live soak performance.

| ID | Test | Pass condition |
|---|---|---|
| **T-1** | Replay invariance | Replaying the pinned `postfiat-testnet-1` snapshot with activation unset reproduces the tip hash and state root byte-for-byte. |
| **T-2** | Activation boundary | At `h − 1`, legacy floors apply (`0` Orchard and AssetOrchard, `37` NAV reserve, `2` FastSwap). At `h`, `minimum_fee_v1 − 1` gives `rejectedFeeTooLow` before any verification, and a fully funded payment at the floor burns the exact required amount. For odd FastSwap floors, apply the per-party ceiling from Section 4.2. |
| **T-3** | Floor vectors | Rust reproduces all 16 values of Section 4.3 from the same fixture metrics. |
| **T-4** | Budget boundaries | The cases listed below the table. |
| **T-5** | Invalid proof in a block | Class S, each family: `tec_invalid_proof`, full fee burned, replay protection consumed, no other state change, proof units counted, re-inclusion fails. Class P invalidates the block. For `OrchardDepositV1`, assert unchanged transparent balance and sequence. Each `PqPaymentV1` mode is asserted to be in its documented class. |
| **T-6** | Proof substitution | For every class-S type, altering any proof byte of a signed transaction makes Stage 4 fail, and the transaction is skipped with no fee burned. For class-P `OrchardDepositV1`, changing proof bytes leaves the funding binding unchanged and proof failure follows T-5. Includes pinned `relayer_fee_pft` preimage vectors and rejection of a non-ML-DSA-65 relayer signature. |
| **T-7** | Failed signatures | Each such transaction is skipped, burns nothing, and adds its `tx_sig_units`. After `4096` units, later transactions fail Stage 2 with no verification. Every certificate vote signature has nonzero weight. |
| **T-8** | Preconditions and Stage 6 | A spent nullifier, unknown anchor, stale sequence, or insufficient fee balance is skipped at Stage 3 with no proof verification. A forced Stage 6 failure gives the Section 4.5 outcome for each class. |
| **T-9** | Mempool | Single-transaction cap refusals. Acceptance is independent of other pending load. The three conflict checks refuse without cryptography. A corrupted proof is dropped, never forwarded or proposed, and lowers the peer's score. |
| **T-10** | Structure and inventory | A zero-`value_balance` `OrchardV1`, a 9-action bundle, and a two-proof `PqPaymentV1` are rejected. Every transaction type maps to an explicit family, and an unlisted proof-bearing type is rejected at Stage 1. |
| **T-11** | Sequential state | Two transfers in one block to the same new account: the first is priced with new-account terms, the second without. |
| **T-12** | Lean differential oracle | `crates/execution/tests/lean_fee_schedule_v1_conformance.rs` matches Rust `minimum_fee_v1` and `tx_proof_units_v1` against `fee_schedule_v1_check` on all canonical vectors. Check admission results at boundary heights separately under T-2. |
| **T-13** | New benchmarks (**pre-reset gate**) | Retain the 13 fixtures in Section 3.3, qualify funded v1 encodings and benchmark each remaining row. Refit any failed assumption before reset. |
| **T-14** | Schedule equivalence | Block results are byte-identical to the sequential reference with `RAYON_NUM_THREADS` = `1`, `4`, `8`, with the cache on and off. This includes a block where a later transaction depends on the effects of an earlier class-S transaction with a corrupted proof. Apply wall clock for a 4-SP1 block on the 8-core reference machine is recorded, cached and uncached. |
| **T-15** | Soak | On the fresh 25-validator network, the Gate 8/9 mixed-block load runs with each composition of Section 4.7. Record the 25-validator empty-round baseline, proposer apply wall clock, round p50 and p90 against `< 3.0 s` / `< 3.5 s`, and backlog growth. |

**T-4 cases.** Each starts from an empty block; the last transaction named is skipped with the stated code.

| Code | Valid prefix | Rejected addition |
|---|---|---|
| `rejectedProofBudget` | 2 swaps + 1 SP1 (`3,100`), or 4 SP1 (`4,000`) | 1 more SP1 (`4,100` or `5,000` exceeds `4,000`) |
| `rejectedDiscretionaryBudget` | 2 AssetOrchard swaps or 1 private primary (`2,100`) | Another swap (`3,150` passes total but exceeds `3,000` discretionary) |
| `rejectedFamilyQuota` (Orchard) | 8 two-action bundles (`2,600` units, 16 actions) | 1 more action (`2,925` passes both unit caps; `17 > 16`) |
| `rejectedFamilyQuota` (PQ) | 4 PQ proofs (`1,000` units) | 5th (`1,250` passes both unit caps; `5 > 4`) |
| `rejectedGovBudget` | Quorum batches totalling `262,144` bytes or 4 amendments | One more byte or amendment |
| Reservation (admitted) | 2 eight-action bundles + 4 PQ proofs | 1 SP1 is **admitted** (`4,000` total) |

### 6.3 CI and Manifest Registration

Non-normative housekeeping for the implementation PR.

1. **Lean CI.** Pin `[sources]`, `[theorems]`, and `[definitions]` in `formal/lean/fee-schedule-v1/lean-check.toml`. Pass `scripts/check-lean-formal-proofs --strict-sources`. Add this document and the modified Rust fee files to `&lean-paths` in `.github/workflows/lean-formal-verification.yml`.
2. **Manifests.** Register this document under `[[docs]]` and the Lean package under `[[proofs]]` in `superstructure/execution-and-state/component.toml`. `[[proofs.rules_out]]` entries cite only theorem names from Section 5; `[[proofs.not_covered]]` entries use `checked_by = "tests"`. Run `scripts/public-doc-links` and `scripts/check-superstructure --strict`.

---

## 7. Release Decisions and Known Limitations

**Decisions**

| ID | Decision | Recommendation |
|---|---|---|
| **D-1** | Atom scale (`1×`, `10×`, or `100×` on every floor) | **Launch at `1×`.** Rationale and costs are below. |
| **D-2** | AssetOrchard fee carrier: transparent `relayer_fee_pft` in v1, in-circuit fee deferred to a v2 circuit | Confirm, including the privacy linkage of Section 4.4. |
| **D-3** | SuperStructure placement | Attach under `execution-and-state`. |
| **D-4** | Reset timing: all three activation heights `Some(1)` on the fresh genesis | Confirm, subject to D-6. |
| **D-5** | Proof caps against the round budget | Adopt the decision rule below now; apply it after T-14 and T-15. |
| **D-6** | Pre-reset measurement gate for provisional constants | Confirm: no reset until T-13 passes or the constants are refit. |

**D-1. Cost of filling the proof budget at floor price.** The reference composition burns `140,236` atoms (about `0.14 PFT`) for 4 SP1 proofs. The full 4,000-unit examples in Section 4.7 span `0.125–0.161 PFT` after rounding.

| Scale (plain payment) | Per full block | Per hour, 2 s blocks | Per hour, 60 s blocks | Per day (2 s / 60 s) |
|---|---:|---:|---:|---:|
| `1×` (`22` atoms) | ≈ `0.14 PFT` | ≈ `252 PFT` | ≈ `8.4 PFT` | ≈ `6,048` / ≈ `202 PFT` |
| `10×` (`220` atoms) | ≈ `1.4 PFT` | ≈ `2,520 PFT` | ≈ `84 PFT` | ≈ `60,480` / ≈ `2,016 PFT` |
| `100×` (`2,200` atoms) | ≈ `14 PFT` | ≈ `25,200 PFT` | ≈ `840 PFT` | ≈ `604,800` / ≈ `20,160 PFT` |

At `1×` and 2 s blocks, the full 4,000-unit examples cost about `225–291 PFT` per hour. Two eight-action bundles and four PQ proofs fill the discretionary cap for about `209 PFT` per hour.

- **What the spend buys.** It crowds out proof-bearing transactions that pay only the floor. It does not block non-proof transactions. A discretionary-lane attacker cannot take the reserved SP1 slot. The largest sum of fixture median CPU times in Section 4.7 is `1.36 s`.
- **Why `1×`.**
  - Any user defeats the attack by paying above the floor per proof unit.
  - A higher scale raises honest costs in the same proportion (an AssetOrchard swap goes from `0.042` to `0.42 PFT` at `10×`).
  - The scale can be raised later by governance-scheduled constants with regenerated Lean values.
- **What this spec cannot establish.** Whether `≈ 225–291 PFT` per hour deters an attacker depends on the market value of PFT, which is outside this document. If sustained floor-price saturation is observed, raise the scale.

**D-5. Decision rule**

The fallback caps below require a fresh review of admissible transactions and T-15 mixes. At 2,000 discretionary units a private primary no longer fits. At 1,000 even a single AssetOrchard proof exceeds the cap. Keep reset on hold if a required operation would be excluded.

1. **Pass.** The caps stand if T-15 meets `< 3.0 s` p50 and `< 3.5 s` p90 under every listed composition.
2. **Fail, step 1.** Lower the caps to `3,000` total / `2,000` discretionary, regenerate the Lean constants, and re-run T-15.
3. **Fail, step 2.** Lower the caps to `2,000` / `1,000` and repeat. The difference stays `1,000`, so the SP1 reservation holds at every step.
4. **Floor.** No cap goes below one SP1 verification (`1,000` units). If `2,000` / `1,000` fails, the round targets or validator hardware must be revisited; cap tuning cannot fix it.
5. The `350 ms` apply figure is reported by T-14 as a diagnostic. It is not a pass criterion.

**Known limitations**

| ID | Limitation |
|---|---|
| **L-1** | Floors are static, and the absolute level has no market anchor. Capacity can be bought at the D-1 prices. The only mitigations are fee-per-unit priority and the SP1 reservation. |
| **L-2** | FastPay canonical state constants are fitted to the 5-vote fixture and do not grow with committee size. Unpruned FastPay state is underpriced at 25 validators. The fresh genesis activates pruning at height 1, where the flat 20-atom tier applies. Refit before activating v1 on an unpruned large-committee chain. |
| **L-3** | The minimum covers fixed native verification work at 1 and 2 actions. Only 1, 2 and 8 actions were timed, using zero-balance controls. Repeat with funded v1 bundles. |
| **L-4** | Six SP1 operations, dual-proof egress and larger-quorum FastSwap remain unmeasured. The PQ timing covers internal payment only. |
| **L-5** | Mempool verification is unpriced. Invalid proofs cost one first-hop verification each. Valid proofs that expire unincluded cost one verification per node. The mitigations are the pre-cryptography conflict checks and peer rate limits, not fees. |
| **L-6** | The apply-time target is not shown to be met. One uncached SP1 verification takes `≈ 325 ms` at p50 and `352.518 ms` CPU at p95 against `350 ms`. The round headroom was measured on 6 validators. D-5 resolves this. |
| **L-7** | FastSwap and the original pruned 5-vote FastPay certificate do not cover their p95 CPU ratios (Section 4.3). |
| **L-8** | Relayed governance batches are exempt from the per-block governance caps, as in the Lean model. Their state growth is limited only by the fee (91 atoms per amendment of state, plus bytes and signatures) and by the 1 MiB block payload limit. |
| **L-9** | Calibration rests on 40 samples from one machine. Constants with basis code **P** in Section 3.2 are policy choices with no measurement behind them. |
| **L-10** | `OrchardDepositV1` charges no `sig_fee`. A deposit signed with ML-DSA-87 or SLH-DSA is underpriced by at most `129` atoms, about 1% of a 2-action bundle's floor. Its verification is still metered by `tx_sig_units`. |
| **L-11** | A faulty proposer that includes an invalid class-S proof can force up to `8,000` units of verification in one block, partly sequential, instead of `4,000`. This costs a full burned floor from a payer who signed over the invalid proof. |
