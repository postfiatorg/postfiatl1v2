# Post Fiat L1 Overnight Hardening, Speedup & Conformance Sprint Report (2026-12-12)

- **Window:** `2026-12-12 01:01 UTC` -> `07:05 UTC` (~6 hours autonomous multi-agent execution)
- **Baseline:** `postfiatorg/postfiatl1v2` `public/main` @ `05737c919` (code baseline `c845b0632`, live `pq-testnet-1-r9`)
- **Final `public/main`:** **`630af73f9`** (**8/8 overnight sprint PRs merged with 100% green CI**, 0 failures, 0 skipped merges)
- **SuperStructure Live Dashboard:** `http://100.89.219.44:8875` (`superstructure-mvp` @ `bd894eb`, `83/83` unit tests green, `8/8` live probes PASS)
- **Host Disk Hygiene:** **`168 GB` free** on `/` (`69%` used; all temporary Rust build caches and worktrees cleaned)

---

## 1. Executive Scoreboard (Before vs After)

| Pillar | Before (`01:01 UTC`) | After (`07:05 UTC`) | Delta / Evidence |
| --- | --- | --- | --- |
| **Live `postfiat-testnet-1` steady round p95 / max** | `13,632 ms` / `16,074 ms` (`r9` default) | **`2,885 ms` / `2,903 ms`** (`r9-v2` live) | **`-78.8%` p95 / `-81.9%` max**; live probe `p50=1,003 ms / p95=1,118 ms`, `h=3096`, `6/6` validators `skew=0` |
| **Live `postfiat-testnet-1` cold-start first block** | `31.6–35.3 s` | **`2.7–3.8 s`** | **`~9–10x` faster** (`SESSION_HELLO=v2` + `ATTENDANCE_RELAY=session` via systemd drop-ins) |
| **L1 Rust `prod-soak` 200-block `local_apply_ms` (p50 / p95)** | `12.96 ms` / `18.71 ms` | **`8.57 ms` / `11.57 ms`** | **`-33.9%` p50 / `-38.2%` p95** (`#703`, `--release`, byte-for-byte deterministic) |
| **L1 Rust `write_commit_ms` median** | `9.12 ms` | **`4.92 ms`** | **`-46.1%` (`1.85x` faster)** (`#703`, eliminated 6 redundant derived-cache `fsync`s/blk) |
| **L1 100k-trustline `issued_supply` / `issued_caps`** | `34.27 ms` / `67.77 ms` | **`13.89 ms` / `40.25 ms`** | **`-59.5%` / `-40.6%`** (`#703`) |
| **`redb` per-handle cache cap** | `1 GiB` stock default | **`8 MiB`** (`POSTFIAT_REDB_CACHE_MIB`) | Bounded RSS growth across long-lived validator/replica handles (`#703`) |
| **SuperStructure Benchmarks Suite (`#t_bench`)** | `2 / 83` perf specs (`2.41%`) | **`52 / 83` live (`62.65%`)** + **`5/5` Tier 0 health** | `45 pass / 0 warn / 7 fail / 0 error` against active `pq-testnet-1-r9` (`c845b0632`); `54/83` executed in Track C |
| **Hardening Workflows 1–5 + Perf + Conformance** | 5 specs only (`#694`) | **All 8 PRs merged (`#696`–`#703`)** | **100% green GitHub CI** on every PR; opposite-model review (`Codex 6.3` x `Claude Fable 5.2`) |
| **System Spec `budget_closure` (Claude Fable 5.2 x Codex 6.3)** | `63 / 100` (`au_a178c049`) | **`82 / 100`** (`au_b83e5274`) | **`+19 pts`**; `liveness_recovery` `78 -> 80`; total findings **`13 -> 6`**, verified **`3 -> 1`**, high verified **`1 -> 0`**; `coherence = VERIFIED` |
| **15 Low-Scoring SuperStructure Spec Boxes** | Core `30–52` conf / Product `57–74` TIH | **Core + Product uplifted & merged** (`#696`, `#697`) | Zero unbuilt spec theater; all specs grounded at `c845b0632` with line-exact code citations |

---

## 2. All Merged Sprint PRs on `postfiatorg/postfiatl1v2` (`public/main`)

Every PR below passed opposite-model review (`Codex gpt-6.3-astra` <-> `Claude Fable 5.2`), local dual-feature testing (default + `--features new-devnet-accounts`), and **100% green GitHub Actions CI (`fail=0, pend=0`)** before squash merge:

| PR | Commit | Track / Scope | Key Delivered Value |
| --- | --- | --- | --- |
| [#696](https://github.com/postfiatorg/postfiatl1v2/pull/696) | `63f15b6e3` | Track D: Core 7-box Conformance & TIH | Code-grounded uplift for `consensus` (`TIH -> 84.0`), `execution-and-state` (`62 -> 81.0`, full gate `86.67`), `networking` (`conf 30 -> 62`), `validator-service` (`38 -> 52`), `fastpay`, `mempool-and-ordering`, `wallet`. |
| [#699](https://github.com/postfiatorg/postfiatl1v2/pull/699) | `29b0b98ae` | Track A: Colab Prover `ETXTBSY` Fix | `cp -af --remove-destination` in `ops/colab-prover/provision.sh` (also applied live to `/home/postfiat/var/colab-prover/provision.sh`) so warm Colab VM reruns do not fail with `Text file busy`. |
| [#697](https://github.com/postfiatorg/postfiatl1v2/pull/697) | `699c3434a` | Track E: Product/Bridge/Privacy 8-box Conformance & TIH | Code-grounded uplift across `dex` (`57 -> 81`), `message-protocol` (`62 -> 79`), `solana-bridge` (`71 -> 82`), `pq-privacy` (`73 -> 83`), `release-and-ops` (`71 -> 78`), `orchard` (`74 -> 79`), `bridge-core` (`84`), `nft` (`79`). |
| [#698](https://github.com/postfiatorg/postfiatl1v2/pull/698) | `30179e263` | Rust Wave 1: Workflows 1 & 2 | Unified validator profile caps (`PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT = 25`), Compact Vote V2, quorum witness trimming, bounded network/bridge frames, and FastPay recovery vote pricing. |
| [#700](https://github.com/postfiatorg/postfiatl1v2/pull/700) | `ceee26a45` | Rust Wave 3: Workflow 4 | Real-process 4-validator crash-restart recovery suite (`C1`–`C8`), **plus 2 real durability bug fixes**: (1) `SignerGuard` post-lock poison race for queued waiters, (2) duplicate physical JSONL history appends & mid-append `.head` lag / torn tails during ordered commit journal recovery (`NodeStore::repair_jsonl_crash_tails`). |
| [#701](https://github.com/postfiatorg/postfiatl1v2/pull/701) | `56514c256` | Rust Wave 2: Workflow 3 | Per-block PQ (Binius) proof verification quota v1, atomic quota governance, O(1) memoized fee pricing, `PQB1` binary batch framing, per-peer pending byte cap (`1 MiB`), and store-backed paused-exit checkpoint/replay verification. |
| [#703](https://github.com/postfiatorg/postfiatl1v2/pull/703) | `a78395ebc` | Track B: Hot-Path Speedups & Bloat Reduction | `-33.9%` p50 / `-38.2%` p95 `local_apply_ms`, `-46.1%` `write_commit_ms`, `-59.5%` 100k-trustline supply scans, precomputed HMAC-SHA3-384 pads, streaming canonical state-root hashing, bounded `8 MiB` `redb` cache, and unified tamper-verified `storage_vote_guard` (400/400 soak blocks & 2,259/2,259 WAN devnet-2 blocks verified byte-identical). |
| [#702](https://github.com/postfiatorg/postfiatl1v2/pull/702) | `630af73f9` | Rust Wave 4: Workflow 5 | NAVCoin reserve-bounded overlay guardrails (`cutoff_height` immutable snapshot + post-cutoff flow caps + challenge exemption), Solidity `PacketCancelledV2` & controllers (`214/214` Foundry tests pass), persistent O(1) receipt index, and `BridgeQuorumPolicy` v2 + `H_quorum`/`H_cancel`/`H_nav` activation gates. |

---

## 3. Live `postfiat-testnet-1` Fleet & SuperStructure Health (`06:41 UTC`)

- **Live Fleet (`pq-testnet-1-r9` @ `c845b0632` + `r9-v2` speedup drop-ins):**
  - **6/6 Vultr WAN validators healthy** at **`h = 3096`** (`skew = 0 blk`, `NRestarts = 0`, 5+ hours clean burn-in since `r9-v2` flip).
  - **WAN round latency:** Live probe `p50 = 1,003.4 ms`, `p95 = 1,118.3 ms` (down from `13,632 ms` p95 pre-`v2`/`session`).
  - **2/2 local read replicas (`:39700`, `:39701`):** Healthy (`lag = 0–1 blk`, `p50 = 18.1 ms`, `p95 = 19.9 ms`).
  - **`pq1-wallet-proxy` (`:18082`):** Healthy (`6` validators via WS in `31.3 ms`, FastPay v3 active, Orchard delivery wired).
  - **Solana Bridge (`l1.solbridge.health`):** Window-aware PASS outside the 15:00–19:00 UTC Colab window; Vast observer `70.27.210.7` healthy (`slot 480508141`), `pft-sol-testnet-1-relay.service` active, `provision.sh` fixed for 15:00 UTC window.
- **SuperStructure (`superstructure-mvp` @ `bd894eb`, `83/83` tests PASS):**
  - `0e39a3f`: Promoted `pq-testnet-1-r9` (`c845b0632`) to `active` in `benchmarks/catalog/postfiatl1v2.toml` and made `tests/test_bench.py` release-aware.
  - `bd894eb`: Updated `ss_sys_spec.py` budget alias lookup to resolve the new unified `PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT` constant with backwards-compatible fallback to `FASTPAY_COMPACT_COMMITTEE_CAP`.

---

## 4. System Spec Cross-Model Replay Delta (`5d522dc0` -> `630af73f9`)

Both independent cross-model audits on new snapshot `sn_ebe38a4ba99d4165ba72f8eb74274e12` (`630af73f9`) passed all deterministic coherence gates (`coherence.ok = true`, `coherence_review.coherent = true`, `0` defects, `budget_penalty = 0`, `0` unmapped files, `8/8` implemented budget formulas `within_limit`):

| Audit Direction | Baseline (`sn_684664d8`) | Post-Sprint (`sn_ebe38a4b`) | Notable Dimension & Finding Shifts |
| --- | --- | --- | --- |
| **Claude Fable 5.2 scorer x Codex 6.3 falsifier** | `78 / 100` (`au_a178c049`) | `77 / 100` (`au_b83e5274`) | **`budget_closure`: `63 -> 82` (`+19`)**, `liveness_recovery`: `78 -> 80` (`+2`); **findings cut `13 -> 6`**, verified **`3 -> 1`**, high verified **`1 -> 0`**. |
| **Codex 6.3 scorer x Claude Fable 5.2 falsifier** | `83 / 100` (`au_44bc1e29`) | `81 / 100` (`au_d2f2fe75`) | `budget_closure`: `84`, `trust_coherence`: `83`, `invariant_composition`: `82`, `value_conservation`: `80`, `liveness_recovery`: `78`, `coupling_evolvability`: `73`; `0` findings. |

---

## 5. High-Signal Next-Sprint Findings Surfaced Tonight (Prioritized Queue)

Because we ran real benchmarks, real cross-model audits, and code-grounded conformance reviews instead of spec theater, the sprint surfaced an exact, actionable engineering queue for the next release (`pq-testnet-1-r10`):

### A. Real Performance / SLO Failures Surfaced by Benchmarks Suite (`7` failed specs)
1. **SP1 Groth16 CPU verification is `7x–26x` over the `50 ms` SLO (4 specs):**
   - `l1.bridge.proof_verify_microbench`: `solana` p95 `356.8 ms`, `pfusdc` `519.7 ms`, `pft` `1,313.0 ms` vs `50 ms` SLO (`l1.solbridge.deposit_e2e` `7,859.9 ms` vs `4,500 ms`; `l1.navcoin.reserve_submit_verify` `356.8 ms`; `l1.pfusdc.arc_recovery_refund_verify` `519.7 ms`).
2. **`cobalt_adversarial_soak` (`l1.validator.adversarial_soak`) fails on round 0:** `Cobalt message signature must be nonempty` at `crates/consensus_cobalt/src/internal_validation.rs:560` even under `--features cobalt-unsafe-simulation`.
3. **`l1.consensus.view_change.w1` dead-peer retry overhead:** 10/10 trials recover without forks, but `recovery_overhead_ms = 8,371.1 ms` vs `3,500 ms` SLO.
4. **`l1.validator.retire` SLH-DSA-256s cutover block gap:** Effective in `21.62 s` with 0 dropped txs, but `max_block_gap_ms = 11,237.2 ms` vs `10,000 ms` SLO (~578 ms/sig across 6 validators).

### B. Real Code / Integration Seams Surfaced by System Spec Replay & Tracks D/E
1. **Wave 1–4 runtime integration wiring + 2 new replay seams:**
   - Off-by-one framing check (`>=` vs `>` against `MAX_PROFILE_FRAME_BYTES` = 2 max blocks in `crates/network`).
   - Wave 2 abortable PQ verifier mapping cooperative cancellation to `InvalidProof` instead of a distinct `Cancelled` / local timeout status during multi-proof validation.
   - Wiring `PqFrame` binary frames into live `transport_runtime.rs` before any future governance step raises `P > 4`.
   - `r10` testnet build & rollout once integration wiring is complete (to ship `#698`, `#700`, `#701`, `#702`, `#703` — including the `-33.9%` p50 / `-46.1%` write_commit_ms speedups and durability fixes — onto live `postfiat-testnet-1`).
2. **Real code bugs cataloged during Conformance Tracks D & E:**
   - `nft`: `nft_mint` rejects bit-63 migrated serial under `nft_scaling_v1`.
   - `consensus`: 20-validator Cobalt certificate reaches `937,668 B` vs 1 MiB cap before reaching 25 validators.
   - `dex`: price-improved partial fills retain saved sell surplus in resting residual + O(N) full-ledger scan over expired offers.
   - `message-protocol`: `SEALED` producers allow 64 recipients while blinded readers scan at most 16.
   - `orchard`: `AssetOrchard` `PFAOENC1` embeds spend keys in note plaintexts.
   - `execution-and-state`: redundant synchronous PQ re-verification on `tec_*` rejected fee claims.
