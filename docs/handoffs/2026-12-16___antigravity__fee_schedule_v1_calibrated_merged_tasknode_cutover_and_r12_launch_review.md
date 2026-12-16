# Calibrated `fee-schedule-v1` merged, empirical benchmarks, Task Node v2 cutover, and `r12` 25-validator launch review

- **Operator:** Antigravity (overnight engineering handoff for Domagoj Ravlić and Alexander Good)
- **Date:** 2026-12-16 06:20 CET (05:20 UTC)
- **Live network impact:** Zero downtime. All live `postfiat-testnet-1` (`r11`) validators, read replicas, wallet proxy, relays, explorer, and SuperStructure listeners remained running untouched throughout.

---

## BLUF

Everything needed for Domagoj's final L1 launch review is now **calibrated, verified, and merged to `main`** across both `postfiatorg/postfiatl1v2` and `postfiatorg/tasknode` (plus `postfiatorg/postfiatl1v2` `superstructure/manifests`):

| # | Deliverable | Repo / Branch | Merged PR & Commit | Verification |
| --- | --- | --- | --- | --- |
| 1 | Calibrated `fee-schedule-v1` protocol upgrade, Lean 4.20.0 formal suite + differential oracle, 4 provisional-shape benchmarks, and `r12` 25-validator reset runbook | `postfiatorg/postfiatl1v2` (`main`) | [#775](https://github.com/postfiatorg/postfiatl1v2/pull/775) (`a30673768`) | **21/21** non-advisory GitHub CI jobs passed (`rust-ci/check`, `test`, `test-workspace`, `test-node-orchard`, `release-node`, `test-pq`, `test-pq-local-chain`, `test-node-validator-loop`, `seeded-fuzz-harness`, `open-reserve-proof-kit`, `public-tree-hygiene`, `python-sdk`, `wallet-proxy`, `docs-build`, all 4 `lean-models` jobs); TIH **87.67 / 100** (GREEN, 9/9 runs); `100/100` strict Lean pins across 7 suites |
| 2 | Ban `"Choices/Decision for the founder"` in L1 specs & `scripts/check-superstructure`, and register calibrated `fee-schedule-v1.md` + Lean proofs | `postfiatorg/postfiatl1v2` (`superstructure/manifests`) | [#776](https://github.com/postfiatorg/postfiatl1v2/pull/776) (`3d96435c5`) | `superstructure/Component manifests` passed (27/27 specs, 20 proofs, 0 errors, 0 banned founder-choice sections) |
| 3 | Task Node 25-validator / 64-input FastPay v3 (`16` atoms/vote calibrated, `406,072` B cert JSON cap), `pf.msg.v1` Option D wire parity, and Phase 0 L1-only cutover | `postfiatorg/tasknode` (`main`) | [#546](https://github.com/postfiatorg/tasknode/pull/546) (`3c42d05b`) | **5/5** GitHub CI jobs passed (`check`, `component-manifests`, `container`, `recovery`, `supply-chain`); `75/75` Node 24 offline tests, ESLint, Vite build, `gitleaks` clean |
| 4 | SuperStructure Open-Source Best-Practices Review spec & permanent `"Choices for the founder"` ban | SuperStructure (`superstructure-mvp`) | Live in SuperStructure (`oss-review`, `AGENT-GUIDE.md`, `check-superstructure`) | TIH **87.67 / 100** (GREEN, 9/9 runs), `35/35` pytest, `0` leaks |

This directly resolves the fee-sizing gaps, 25-validator FastPay scaling prerequisites, and Task Node client blockers surfaced in the [15 December handoff](2026-12-15___dravlic__r11_checked_on_six_gates_for_25_fee_and_cobalt_review_and_live_round_times.md).

---

## 1. Empirically Calibrated `fee-schedule-v1` (Merged in `#775` / `a30673768`)

### 1.1 Empirical Benchmark Findings & Constant Calibrations

We extended [`benchmarks/fee-sizing/run`](https://github.com/postfiatorg/postfiatl1v2/blob/a30673768/benchmarks/fee-sizing/run) with all four previously unmeasured shapes (`13` fixtures, `40` timed samples each = `520` samples, 8 Rayon workers; raw JSONL at [`benchmarks/fee-sizing/provisional-shapes-20261215.jsonl`](https://github.com/postfiatorg/postfiatl1v2/blob/a30673768/benchmarks/fee-sizing/provisional-shapes-20261215.jsonl), full analysis at [`docs/status/fee-schedule-v1-provisional-measurements-20261215.md`](../status/fee-schedule-v1-provisional-measurements-20261215.md)):

| Family / Fixture | Measured CPU p50 / p95 (ms) | Clock p50 / p95 (ms) | Payload (B) | State Delta (B) | Initial Provisional | **Calibrated & Merged (`fee-schedule-v1`)** |
| --- | ---: | ---: | ---: | ---: | --- | --- |
| FastPay compact cert `17/25` | `6.681 / 6.721` | `6.675 / 6.715` | `178,635` | `+179,494` | `10` atoms/vote | **`16` atoms/vote** (`17/25` cert & unwrap covered; Task Node `MAX_CERT_JSON_BYTES = 406,072` B) |
| FastPay compact unwrap `17/25` | `6.286 / 6.312` | `6.280 / 6.306` | `173,498` | `+168,931` | `10` atoms/vote | **`16` atoms/vote** |
| Native Orchard 1-action | `100.721 / 114.323` | `26.295 / 29.959` | `12,452` | `+2,290` | `6,000`/action, `125` units/action | **`max(6,000 * actions, 14,000)` atoms** / **`max(125 * actions, 325)` proof units** (covers fixed Halo2 overhead on 1–2 action bundles) |
| Native Orchard 2-action | `108.823 / 144.310` | `32.027 / 39.441` | `18,929` | `+4,010` | `12,000` / `250` | **`14,000` atoms** / **`325` units** |
| Native Orchard 8-action | `226.118 / 257.007` | `61.821 / 66.791` | `57,791` | `+13,996` | `48,000` / `1,000` | **`48,000` atoms** / **`1,000` units** |
| PQ Binius (`PqPaymentV1`) | `22.378 / 22.956` | `22.372 / 22.950` | `199,455` | `+5,697` | `4,500` / `250` | **Retained at `4,500` atoms / `250` units** (confirmed safe) |
| AssetOrchard private primary issue (2 proofs) | `749.187 / 857.816` | `149.613 / 187.628` | `35,167` | `+3,487` | `38,000` / `1,000` per proof | **`42,000` atoms / `1,050` units per proof** (`84,000` / `2,100` for 2-proof pair; fits inside `3,000`-unit discretionary cap while reserving `1,000` units for SP1 bridge) |
| AssetOrchard private primary redeem (2 proofs) | `774.542 / 876.250` | `161.860 / 195.428` | `35,159` | `+2,777` | `38,000` / `1,000` per proof | **`42,000` atoms / `1,050` units per proof** (`84,000` / `2,100` pair) |

### 1.2 Protocol, Formal Verification & Runtime Summary

- **Normative Specification:** [`docs/specs/fee-schedule-v1.md`](../specs/fee-schedule-v1.md) (`sha256: 03c16fd04a3d`) — full 9-run 3-model TIH score **`87.67 / 100` (GREEN)** (`gemini-4-neon = 91.00`, `claude-opus-5.5 = 88.33`, `claude-fable-5.2 = 83.67`), archived in SuperStructure.
- **Lean 4.20.0 Formal Suite:** [`formal/lean/fee-schedule-v1/`](https://github.com/postfiatorg/postfiatl1v2/tree/a30673768/formal/lean/fee-schedule-v1) — standalone Mathlib-free suite, `warningAsError = true`, `allow = []` locked, **17 theorems** verified with standard axioms only (zero `sorry`), including strengthened `FeeScheduleV1.v1_proof_fee_covers_cpu_work` covering all native Orchard bundles with `orchardActionCount >= 1`.
- **Rust↔Lean Differential Oracle:** `crates/execution/tests/lean_fee_schedule_v1_conformance.rs` passes `16 / 16` canonical vectors atom-for-atom; `scripts/check-lean-formal-proofs --check-sources --strict-sources` passes **`100 / 100`** modeled files across all `7` Lean suites.
- **Height-Gated Consensus Enforcement:**
  - `Genesis.fee_schedule_v1_activation_height` (`None` in legacy/historical constructors preserving pre-activation replay byte-for-byte; `Some(1)` in `Genesis::for_new_chain`, pinned hash `c86c95cb...`, with Wave C hash `ec7ca468...` reproduced when unset).
  - Earliest-wins governance activation via `GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT`.
  - Native Orchard minimum bundle fee (`>= max(6,000 * actions, 14,000) + payload/state`, rejecting `value_balance == 0` under `fee-schedule-v1`).
  - Signed AssetOrchard transparent `relayer_fee_pft` carrier using explicit ML-DSA-65 domain context `b"postfiat.orchard_relayer_fee.v1"`, with `tec_invalid_proof` burn, sequence consumption, and replay protection.
  - Unified `4,000`-unit block proof budget, `3,000`-unit discretionary cap, `1,000`-unit SP1 bridge reserve, `PQ_MAX_PROOFS_PER_BLOCK = 4`, `MAX_ORCHARD_ACTIONS_PER_BLOCK = 16`, `4` governance amendments / `256 KiB` cap, failed-signature `tx_sig_units` metering, mempool fee/penalty admission, and all 7 `*_fee_quote` RPCs updated for activation-aware pricing.
- **CI Status on `#775`:** **21 / 21** non-advisory checks green (including `rust-ci/check`, `test`, `test-workspace`, `test-node-orchard`, `release-node`, `test-pq`, `test-pq-local-chain`, `test-node-validator-loop`, `open-reserve-proof-kit`, `public-tree-hygiene`, `python-sdk`, `wallet-proxy`, `docs-build`, and all 4 `lean-models` jobs). Note: `product-security-ci/rust-supply-chain` fails on a pre-existing upstream RustSec advisory on `ml-dsa` in `Cargo.lock` unrelated to `#775`.

---

## 2. Task Node v2 Readiness (Merged in `postfiatorg/tasknode#546` / `3c42d05b`)

- **25-Validator / 64-Input FastPay v3:** Bumped `FASTPAY_MAX_COMMITTEE_SIZE` (`7 -> 25`) and `FASTPAY_MAX_INPUTS` (`16 -> 64`) with dynamic BFT quorums (`5/6`, `5/7`, `17/25`), separated signed order payload cap (`131,072` B) from RPC certificate JSON cap (`MAX_CERT_JSON_BYTES = 406,072` B, unblocking `178,635` B `17/25` transfer and `173,498` B unwrap certificates), and calibrated `FASTPAY_VOTE_FEE = 16n` to match L1 `fee-schedule-v1`.
- **`pf.msg.v1` Option D Wire Parity:** Separated `keyEpoch` (field 6, u32) and `senderKeyEpoch` (field 10, u64) on `MessageKeyBinding`, added header fields 16 (`x402_receipt`) and 17 (`sender_key_epoch`), enforced strict Option D epoch verification, browser grant schema validation, and the 3-value `VISIBILITY` allowlist before decryption.
- **Phase 0 L1-Only Cutover & P0 Fixes:** `TASKNODE_L1_ONLY=true` in `fly.toml`, 5 legacy PFTL cache workers disabled while preserving IPFS replication, `account_tx` + `account_nfts` relay allowlist, stopped 1s legacy balance polling on L1, fixed `account-export.js` SQL query, fixed `BlacklistView` parsing, redacted anonymous `/api/system/status`, and removed legacy 12 PFT copy.
- **CI Status on `#546`:** **5 / 5** GitHub CI jobs passed (`check`, `component-manifests`, `container`, `recovery`, `supply-chain`). Not yet deployed to Fly (`r12` cutover happens together with the fresh-genesis L1 launch).

---

## 3. SuperStructure Governance & Specs Updates

- **Permanent Ban on `"Choices for the founder"`:** Removed the legacy `"Choices for the founder"` instruction from SuperStructure's `docs/AGENT-GUIDE.md` and `docs/specs/consumer-app-spec-standard.md`, added a hard `ERROR` check in `scripts/check-superstructure` rejecting `Choices/Decision for the founder` headings in any spec or doc, and merged [`#776`](https://github.com/postfiatorg/postfiatl1v2/pull/776) (`3d96435c5`) on `superstructure/manifests` removing those sections from `fastpay-storage-performance-v1.md` and `ledger-rows-and-execution-v1.md` while registering calibrated `fee-schedule-v1.md` and `formal/lean/fee-schedule-v1`.
- **Open-Source Best-Practices Review Spec:** Authored by Claude Fable 5.2, verified against live Ethereum/Solana/Starknet repositories, scored **`87.67 / 100` (GREEN, 9/9 runs)** on TIH, and published live in SuperStructure (`module:superstructure-mvp:component:oss-review`).

---

## 4. Domagoj's Final Review Checklist Before `r12` Fresh-Genesis Launch

Everything is staged in [`ops/testnet-1/r12-fee-v1-reset-runbook.md`](https://github.com/postfiatorg/postfiatl1v2/blob/a30673768/ops/testnet-1/r12-fee-v1-reset-runbook.md). Recommended final review sequence at 07:00 CET:

1. **Review merged PR `#775` (`a30673768`) and `ops/testnet-1/r12-fee-v1-reset-runbook.md`:**
   - Confirm the fresh-genesis `r12` root-profile switches (`fee_schedule_v1_activation_height = 1`, `fastpay_compact_recovery_activation_height = 1`, `fastpay_pruning_v1_activation_height = 1`, `compact_vote_activation_height = 1`, `fastpay_recovery_v2_activation_height = 1`, `orchard_resource_limits_v1 = true`) — note that `Genesis::for_new_chain` leaves `fastpay_compact_recovery_activation_height` unset for generic non-root-profile fixtures, so the `r12` root-profile genesis builder MUST set `fastpay_compact_recovery_activation_height = Some(1)` explicitly as documented in the runbook.
2. **Run final pre-launch qualification gates (offline / devnet, zero live `r11` disruption):**
   - Repeat the funded 1-action native Orchard bundle check (non-coinbase funded spend) and confirm `14,000` atoms / `325` proof units remains above p95 CPU ratio (`docs/status/fee-schedule-v1-provisional-measurements-20261215.md`).
   - Run the two Cobalt operational gates from the Dec 15 handoff on a multi-validator devnet: (a) live validator admission (`6 -> 7 -> 8` / `24 -> 25`), and (b) lagging validator peer catch-up within `300 s`, plus mixed-block full-proof load test (`4,000`-unit cap / `3,000`-unit discretionary cap / `1,000`-unit bridge reserve).
   - Optionally check the pre-existing `ml-dsa` RustSec advisory in `Cargo.lock` (`product-security-ci/rust-supply-chain`) before tagging `r12`.
3. **Cut `r12` release & coordinated reset window (with Alexander's go-ahead):**
   - Archive `r11` snapshot & genesis per the runbook's preservation section before wiping validator state.
   - Cut signed `r12` release binary from `postfiatl1v2` `main` (`>= a30673768`), initialize fresh 25-validator-capable genesis, bring up validators + both read replicas + `wallet-proxy` + `navcoin-relay` + Solana bridge relayer, and deploy Task Node from `postfiatorg/tasknode` `main` (`>= 3c42d05b`) pointing to the new `GENESIS_HASH`.
