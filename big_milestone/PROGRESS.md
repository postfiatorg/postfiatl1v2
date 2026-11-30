# Big Milestone — Live Execution Progress

> **Superseded.** This sheet was written on 28 November 2026 and is kept as the record of that day. The current status is in [HANDOFF-2026-11-30.md](HANDOFF-2026-11-30.md). Several lines below are out of date: `postfiatl1v2#328` was closed, `#325`, `#327`, `#329` and `#334` are merged, release `v0.5.0-devnet2` is out, and pillars 1 and 4 have since been run by a real user.

> **Status (2026-11-28 17:00 UTC):** **Pillar 2 (Message Protocol, FastPay v3 & x402) is effectively DONE!** Gates 1, 3, and 4 are complete & live on `postfiat.org` (including **two TIH-optimized blog posts**, `/docs/fastpay/`, `/agents/fastpay.md`, and `/docs/message-protocol/`), and **`train-a-r8`** (`postfiatl1v2#328`) is **deployed 6/6 on live `postfiat-wan-devnet-2` (height `2035`)** with zero hot-path `redb` opens across 19 live blocks (`273 / 307 ms` 1-RTT, `322 / 350 ms` x402, `9.33 calls/s` at `K = 8`). Only merging `postfiatl1v2#328` onto `main` + a quick Founder UAT sign-off remain to check off Pillar 2 Gate 2. Meanwhile **Pillar 3** core PRs + review fixes (`#330`, `#331`, `tasknode#461`) landed on `main` (seeding `#334` + upgrade fixes `#329` open), and **100% of Gate 1 code is merged on `main` for Pillars 1, 2, 4, and 5**, with Gate 3 docs live for all 10 pillars!
>
> **Last updated:** 2026-11-28 17:00 UTC  
> **Live dashboard (Tailscale):** `http://100.89.219.44:8844/`  
> **Purpose:** Single unambiguous status sheet separating what is **merged on `main` & live**, what is **built in open PRs**, **next merge order**, and what is **NOT done yet** (human review/merges, live validator rollouts, Founder UAT, and external gates). Each individual pillar doc (`pillars/01–10`) has its own matching **Current Status Report** at the top of the page.

---

## Executive summary (2026-11-28 17:00 UTC)

- **Pillar 2 — Shipped End-to-End (Live 6/6 on `postfiat-wan-devnet-2` & Live on `postfiat.org`):**
  - ✅ **100% M1–M6 + all review blockers MERGED on `main`** across all 4 repos (`postfiatl1v2#288–#319`, `tasknode#450/#454/#457/#458`, `tasknode-apple#40–#43`, `postfiatorg.github.io#56–#87`).
  - ✅ **Live 6-validator `train-a-r8` rollout (`postfiatl1v2#328`, commit `1779951c8`, height `2035`):** Atomic post-block `fastpay_ledger_snapshot.v1.json` sidecar + commit-time WAL pruning + synchronized single-per-tip pre-warmer + `300 s` persistent TLS 1.3 Protobuf v2 idle read timeout.
  - ✅ **Live 3-continent WAN verification (`132` measured payments across `19` live consensus blocks `2016 → 2035`, `0` `redb` opens & `0` cache misses across `1,370` server RPCs):**
    - Co-located `validator-2` `owned_sign_v3`: **`11.7 ms` p50 / `18.3 ms` p95** (down `19.3×` from `352.3 ms` p95).
    - Direct 1-RTT (`N = 50`): **`273.0 ms` p50 / `306.6 ms` p95** (down `12.3×` from `3,777.6 ms` p95).
    - Direct 2-RTT (`N = 50`): **`563.8 ms` p50 / `596.0 ms` p95** (down `7.2×` from `4,288.8 ms` p95).
    - Full x402 `402 → 200` (`N = 50`): **`321.7 ms` p50 / `350.2 ms` p95** (down `4.3×` from `1,510.0 ms` p95).
    - Concurrent `OwnedObjectPool` x402 burst (`K = 8` × 4 waves = `32` calls): **`9.33 calls/s` mean** (`32/32` OK).
  - ✅ **Two TIH-optimized public blog posts + complete agent/developer docs LIVE on `postfiat.org`:**
    - [Post-Quantum Messaging on the Post Fiat Ledger](https://postfiat.org/blog/post-quantum-messaging-fastpay-x402/) (`86.67` TIH avg)
    - [Sub-Second Post-Quantum Payments: FastPay v3 & x402](https://postfiat.org/blog/sub-second-post-quantum-fastpay-x402/) (`85.17` TIH avg)
    - [FastPay Guide](https://postfiat.org/docs/fastpay/), [Agent Spec (`/agents/fastpay.md`)](https://postfiat.org/agents/fastpay.md), [Message Protocol Guide](https://postfiat.org/docs/message-protocol/), [`/llms.txt`](https://postfiat.org/llms.txt), and [`r8` Evidence JSON](https://postfiat.org/evidence/message-protocol/devnet2-wan-fastpay-x402-20261128-r8.json).
- **Pillar 3 — Core Code & Review Fixes Landed (`2026-11-28`):**
  - ✅ Merged onto `main`: `postfiatl1v2#286`, `#290`, `#321`, `#326`, `#330` (uptime observers), `#331` (replicas), `tasknode#459`, `tasknode#461` (enforcement fixes).
  - ⏳ Open on checks: `postfiatl1v2#329` (upgrade/release fixes), `#334` (new-node seeding `#320`), `#327` (HTTPS redirects), `tasknode#460`, `postfiatorg.github.io#84`. Release withdrawn pending fixes & seeding.
- **Pillars 4, 5 — 100% Gate 1 Code Merged on `main`** (Pillar 1 downgraded to **INCOMPLETE** — missing real Vast.ai + SGLang reproducible GPU runner & live room facilitator):
  - ✅ `tasknode#450`+`#454` (P4 NFT inventory/migrator), `postfiatl1v2#295`+`#302` (L1 Train A), `postfiatl1v2#303` (`wallet_wasm`), `tasknode-apple#39–#43` (P5 Mac app `PFSH03` + SwiftUI parity + Make Private).

---

## Next Recommended Merge Order (as of 2026-11-28 17:00 UTC)

### Batch 1 — Finish Pillar 2 & Pillar 3 (`main` parity)
1. **Pillar 2 cleanup (`postfiatl1v2`):** Merge **[`postfiatl1v2#328`](https://github.com/postfiatorg/postfiatl1v2/pull/328)** (`train-a-r8` FastPay zero-`redb` hot path + `300 s` idle timeout + MkDocs & handoff) → `main`, and close superseded [`#325`](https://github.com/postfiatorg/postfiatl1v2/pull/325).
2. **Pillar 3 remaining fixes:** Merge [`postfiatl1v2#329`](https://github.com/postfiatorg/postfiatl1v2/pull/329), [`#327`](https://github.com/postfiatorg/postfiatl1v2/pull/327), [`#334`](https://github.com/postfiatorg/postfiatl1v2/pull/334) (new-node seeding), [`tasknode#460`](https://github.com/postfiatorg/tasknode/pull/460), and [`postfiatorg.github.io#84`](https://github.com/postfiatorg/postfiatorg.github.io/pull/84) (plus validator guide hardening PRs `#73`/`#78`/`#80` as reviewed).

### Batch 2 — Finance Hub (P9), Hive Mind (P10) & Non-Consensus SDKs (P7/P8)
3. **`tasknode` (P9 & P10):**
   - Merge [`#452`](https://github.com/postfiatorg/tasknode/pull/452) → [`#446`](https://github.com/postfiatorg/tasknode/pull/446) → `main` (Finance Hub contracts).
   - Merge [`#455`](https://github.com/postfiatorg/tasknode/pull/455) → [`#447`](https://github.com/postfiatorg/tasknode/pull/447) → `main` (P9 Finance Hub isolation, Today desk, Publish API, Top-30).
   - Merge [`#449`](https://github.com/postfiatorg/tasknode/pull/449) → `main` (P10 Information Hive Mind).
4. **`postfiatl1v2` non-consensus:** Merge [`#287`](https://github.com/postfiatorg/postfiatl1v2/pull/287) (Train A/B contracts), [`#293`](https://github.com/postfiatorg/postfiatl1v2/pull/293) (P7 Open NAVCoin SDK + 120 vectors), and [`#294`](https://github.com/postfiatorg/postfiatl1v2/pull/294) (FX Fix, Hyperliquid Solana bridge, VC/ZK-Passport adapters).

### Batch 3 — L1 Consensus Upgrade Train B (P6, P7, P8)
5. Review & merge **[`postfiatl1v2#307`](https://github.com/postfiatorg/postfiatl1v2/pull/307)** (Train B: P6 `identity_set`, P7 `NavFeeScheduleV1`, P8 Credentials/`did:pftl`/permissionless DEX) → `main`, pair with [`tasknode#456`](https://github.com/postfiatorg/tasknode/pull/456) (P6/P7/P8 UI & Registrar), rebuild/rotate SP1 `pft-lane-export` ELF once, and roll a unified `main`-lineage release to devnet-2.

---

## Pillar-by-Pillar Gate Status (All 10 Pillars + Near-Term)

| Pillar | Gate 1 · Code / Executed | Gate 2 · Founder UAT | Gate 3 · Docs | Gate 4 · Blog Post |
| --- | --- | --- | --- | --- |
| [**P1 · Hive Governance**](pillars/01-hive-governance.md) | **Dual-4×B200 DeepInfer Vast Controller DEPLOYED (`tasknode#467`, `484e88d`)** — Migration 173, live Vast.ai 2×4×B200 quoting, pinned `deepseek-ai/DeepSeek-V4.1-Flash-1017` (`1bae0e10…`) + `inferencekey/deepinfer-sm100-cu132` (`6c4ae0ee…`) portable runner, 8-rank byte-parity verifier, `worker-hive` Stop/Teardown watchdog, Entry 001 baseline, and non-hardcoded `#hive-governance` UI live with `VAST_API_KEY` | **Pending Paid Live Run** (quote works free now; needs live dual-4×B200 qualification run & Vast credit top-up above `$74.79` for full `$150` cap) | **Guide LIVE** (`site#57`; update for `#467` DeepInfer flow) | **Draft Ready** (`draft: true`, `site#57` + Nov 9 `replayable-governance.md`) |
| [**P2 · Message Protocol, FastPay & x402**](pillars/02-message-protocol.md) | **✅ DONE — MERGED ON `main` + `train-a-r8` LIVE 6/6** (`l1#288–#319`, `l1#328` open to merge; `tasknode#450/#454/#457/#458`; `apple#40–#43`; `site#56–#87`) | **Live 6/6 E2E Verified** (Blocks `1923–1933` messaging + Blocks `2016–2035` `train-a-r8` WAN FastPay/x402/`K=8` pool); ready for quick Founder UAT sign-off on Task Node payout + Explorer badge | **✅ DONE — LIVE** (`/docs/message-protocol/`, `/docs/fastpay/`, `/agents/fastpay.md`, `/llms.txt` + L1 MkDocs in `l1#328`) | **✅ DONE — 2 TIH BLOGS LIVE** (`/blog/post-quantum-messaging-fastpay-x402/` `86.67` + `/blog/sub-second-post-quantum-fastpay-x402/` `85.17` + `r8` evidence JSON) |
| [**P3 · Validator Program**](pillars/03-validator-program.md) | **Core Merged, Final Fixes Open** (`l1#286/#290/#321/#326/#330/#331`, `tasknode#459/#461` merged; `l1#329/#334/#327`, `tasknode#460`, `site#84` open); seeding `#320`, release & 2 public RPCs pending | Not Started | **Guide LIVE** (`site#56`; hardening in `site#84`) | **Draft Ready** (`draft: true`, `site#57`) |
| [**P4 · NFT System**](pillars/04-nft-system.md) | **100% Gate 1 Code MERGED** (`l1#288`, `l1#295`+`#302` Train A, `l1#303`, `tasknode#450`+`#454`, `apple#40–#43`, `site#56`) | Not Started | **DONE — LIVE** (`site#56`, `site#57`) | **Draft Ready** (`draft: true`, `site#57`) |
| [**P5 · Local Task Node (Mac)**](pillars/05-local-task-node.md) | **100% Gate 1 Code MERGED** (`l1#280`, `tasknode#444`, `apple#39–#43`); Apple notarization Not Started | Live `PFSH03` E2E proved (Blocks `1910–1914`); notarized clean-Mac beta Not Started | **DONE — LIVE** (`site#57`) | **Draft Ready** (`draft: true`, `site#57`) |
| [**P6 · Hive Identity**](pillars/06-hive-identity.md) | **Signing guard, Relay & `wallet_wasm` MERGED** (`tasknode#448`+`#453`, `l1#289`, `l1#303`, `apple#40–#43`); `tasknode#456`, `l1#287`, `l1#307` Train B open | Not Started | **DONE — LIVE** (`site#57`) | **Draft Ready** (`draft: true`, `site#57`) |
| [**P7 · NAVCoin Fees & SDK**](pillars/07-navcoin-fees.md) | **`wallet_wasm` MERGED** (`l1#303`); `l1#287`, `l1#293` SDK + 120 vectors, `l1#307` Train B, `tasknode#456` open | Not Started | **DONE — LIVE** (`site#57`) | **Draft Ready** (`draft: true`, `site#57`) |
| [**P8 · On-chain Identity & KYC**](pillars/08-onchain-identity.md) | **Train A M1 `asset_gate` & `wallet_wasm` MERGED** (`l1#295`, `l1#303`); `l1#294` VC/ZK-Passport, `l1#307` Train B, `tasknode#456` open | Not Started | **DONE — LIVE** (`site#57`) | **Draft Ready** (`draft: true`, `site#57`) |
| [**P9 · Finance Hub**](pillars/09-finance-hub.md) | **PRs Open** (`tasknode#446`+`#452`, `tasknode#447`+`#455`; Mac side merged in `apple#40–#43`); Goodbrief rights check Not Started | Not Started | **DONE — LIVE** (`site#56`) | **Draft Ready** (`draft: true`, `site#57`) |
| [**P10 · Information Hive Mind**](pillars/10-information-hive-mind.md) | **PR Open & 4/4 CI Green** (`tasknode#449`); live DB/bundle/ZDR LLM wiring & equity legal sign-off Not Started | Not Started | **DONE — LIVE** (`site#57`) | **Draft Ready** (`draft: true`, `site#57`) |
| **Near-Term · Hyperliquid NAVCoin & FX Fix** | **PR Open** (`l1#294` — scheduled `FxFixPacketV1` + Hyperliquid Solana reserve bridge) | Not Started | **DONE — LIVE** (`site#57`) | **Draft Ready** (`draft: true`, `site#57`) |

---

## Currently Open Big Milestone PRs (2026-11-28 17:00 UTC)

| Repo | PR | Pillar / Scope |
| --- | --- | --- |
| `postfiatl1v2` | [#328](https://github.com/postfiatorg/postfiatl1v2/pull/328) | **P2:** `train-a-r8` FastPay v3 zero-`redb` hot path, `300 s` idle timeout, MkDocs & handoff *(live 6/6 on devnet-2; supersedes `#325`)* |
| `postfiatl1v2` | [#329](https://github.com/postfiatorg/postfiatl1v2/pull/329), [#334](https://github.com/postfiatorg/postfiatl1v2/pull/334), [#327](https://github.com/postfiatorg/postfiatl1v2/pull/327), [#322](https://github.com/postfiatorg/postfiatl1v2/pull/322)–[#324](https://github.com/postfiatorg/postfiatl1v2/pull/324) | **P3:** Validator upgrade/release fixes, new-node seeding (`#320`), HTTPS redirects, rollback/entitlement hardening |
| `postfiatl1v2` | [#287](https://github.com/postfiatorg/postfiatl1v2/pull/287), [#293](https://github.com/postfiatorg/postfiatl1v2/pull/293), [#294](https://github.com/postfiatorg/postfiatl1v2/pull/294), [#307](https://github.com/postfiatorg/postfiatl1v2/pull/307) | **P6/P7/P8 & Near-Term:** Train A/B contracts, Open NAVCoin SDK, FX Fix + Hyperliquid + VC/ZK-Passport, **L1 Train B** |
| `tasknode` | [#446](https://github.com/postfiatorg/tasknode/pull/446) (`#452`), [#447](https://github.com/postfiatorg/tasknode/pull/447) (`#455`), [#449](https://github.com/postfiatorg/tasknode/pull/449), [#456](https://github.com/postfiatorg/tasknode/pull/456), [#460](https://github.com/postfiatorg/tasknode/pull/460) | **P9/P10/P6/P7/P8/P3:** Finance Hub contracts & app, Information Hive Mind, Identity/NAVCoin/Compliance UI, atomic validator rewards |
| `postfiatorg.github.io` | [#84](https://github.com/postfiatorg/postfiatorg.github.io/pull/84), [#73](https://github.com/postfiatorg/postfiatorg.github.io/pull/73), [#78](https://github.com/postfiatorg/postfiatorg.github.io/pull/78), [#80](https://github.com/postfiatorg/postfiatorg.github.io/pull/80), [#59](https://github.com/postfiatorg/postfiatorg.github.io/pull/59), [#61](https://github.com/postfiatorg/postfiatorg.github.io/pull/61), [#67](https://github.com/postfiatorg/postfiatorg.github.io/pull/67) | **P3:** Validator guide verification & hardening updates |

---

### What is NOT done yet (human review, rollouts, UAT, or external gates)

- [ ] **Merge `postfiatl1v2#328`** (`train-a-r8` FastPay perf + docs, already running 6/6 on devnet-2) and close superseded `#325`.
- [ ] **Merge remaining open PRs** across Pillar 3 (`#329`, `#334`, `#327`, `tasknode#460`, `site#84`), Pillars 9–10 (`tasknode#446/#447/#449` + fix PRs `#452/#455`), and Train B (`postfiatl1v2#307`, `#293`, `#294`, `tasknode#456`).
- [ ] **Cut a unified `main`-lineage validator release** (after `#328`, `#329`, `#334`, and Train B `#307` land) + rebuild/rotate SP1 `pft-lane-export` guest ELF once.
- [ ] **Live Postgres/RPC wiring** for Wave 2–3 Task Node features (`--execute` NFT migrator, live Finance Hub bundle & ZDR LLM for Pillar 10).
- [ ] **Gate #2 (Founder UAT)** — quick sign-off to close **Pillar 2** (live Task Node FastPay payout + Explorer `"Task reward"` badge), plus remaining Pillars 1 & 3–10.
- [ ] **External / calendar gates:** Goodbrief content-rights check (P9), legal counsel sign-off for perp-backed equity interviews (P10), Apple Developer ID notarization & 8 GB MacBook Air benchmarks (P5), recruiting outside `G0` validator cohort & standing up 2 Foundation public RPCs (P3).
- [ ] **Flip remaining Gate #4 blog posts from `draft: true` to live** (`postfiatorg.github.io`) after post-UAT live tx hashes & screenshots (Pillars 1 & 3–10; Pillar 2's 2 blog posts are already live!).
