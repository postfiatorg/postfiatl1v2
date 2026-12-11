# Post Fiat L1 & Task Node — Engineering Handoff for Domagoj

- **Date:** 2026-12-11 (~01:20 UTC)
- **Live L1 Chain:** `postfiat-testnet-1` (`pq-testnet-1-r8` @ `84a71dad5`, genesis `80f4659518a4c8addc1e265a2c26bfab4cf055e75d5b66cf17342df897e5c614d8023a818c839002286ff7dd05171a98`)
- **`postfiatl1v2` `public/main`:** `247b96904` (open PR queue cleaned from 66 → **5**)
- **`tasknode` `origin/main`:** `d207ebf` (deployed live to production `https://tasknode.postfiat.org` / Fly `tasknodeofficial-dev`)
- **SuperStructure Live Board:** `http://100.89.219.44:8875/` (automated live probes via `ss_live_probe.py` hooked into `superstructure-refresh.service`)

---

## 1. Current Live State (`postfiat-testnet-1`)

| Surface | Live State | Exact Details / Notes |
|---|---|---|
| **6-Validator WAN Fleet (`r8`)** | 5/6 at tip `h=1747`, **`validator-3` lagging at `h=1700`** | **Immediate item for you:** `validator-0,1,2,4,5` are at `h=1747` (`0` skew, warm WAN finality `1.7–2.3s`, >19h uptime), while **`validator-3` (`:39653`) is stuck 47 blocks behind at `h=1700`** (`skew=47`). Quorum (`5/6`) is still producing blocks normally, but `ss_live_probe.py` flagged `consensus/validator-service/networking` degraded until `validator-3` catches up. |
| **Local Read Replicas (`:39700`, `:39701`)** | 🟢 `LIVE PASS` | Both at `h=1747`, lag `0`, `p50 = 7.0 ms`, `p95 = 9.0 ms`. |
| **Multi-Tx Load & DEX** | 🟢 `LIVE PASS` | Live stress test on `postfiat-testnet-1` finalized **51/51** real signed txs (transfers + full DEX `trust_set → offer_create → offer_cancel`, 0 dropped, warm WAN `round_ms p50 = 2,288 ms`, `local_apply_ms p50 = 201 ms`). Evidence: `live_tx_load_test_dec10.json`. |
| **Wallet Proxy (`pq1-wallet-proxy`, `:18082`)** | 🟢 `LIVE PASS` | Rolled forward to `public/main` **`247b96904`** (contains PR `#682` `orchard_delivery` + PR `#683` proposer-aware submit routing & unauthenticated public DEX reads `account_offers`/`offer_info`). `FASTPAY_CERTIFICATE_FINALITY_ENABLED=true`. Rollback copy preserved untouched at `/home/postfiat/var/r10-wallet-proxy`. |
| **FastPay v3 (Recovery Committee + Live E2E)** | 🟢 `LIVE PASS` | **Bootstrapped on-chain via Governance Batch #6 at block `1523`** (`6/6` votes, activated at `1524`, `committee_epoch = 1`, `quorum = 5/6`, `registry_root = d558ce29ef60f97f5e8eaeb434d981f4f3703bf7ec10b168571270aa72f4e378b3a46a94bb4cf7c6751b84d8d475ae60`). Live E2E verified (`wrap → transfer 4.14s (6/6) → unwrap 3.93s (5/6)`). `fastpay-committee-check` exits `0`. Artifacts in `/home/postfiat/var/pq-testnet-1-navcoins/gov-fastpay/`. |
| **Orchard** | 🟢 `LIVE PASS` | PR `#682` wired `orchard_delivery` into node status, `wallet-proxy/navswap-shielded.js`, and `wallet-web/src`, passed 18/18 CI, merged (`797bd1040`), and is live in `pq1-wallet-proxy`. |
| **Solana Bridge (`solana-mainnet-usdc-v1`)** | 🟢 `LIVE PASS` | **Restored & re-anchored to Solana epoch `1111` via Governance Batch #7 at block `1612`** (`6/6` votes, `route_epoch = 2`, `anchor_epoch = 1111`, `anchor_slot = 479952000`, `profile_hash = 2391ad2e6851a8ccfb7d73fc554887b178c402cfd506be35ff11b1e7920ed08a8938e951eb303cd45f407a4b9665fc2e`). |

---

## 2. Solana Bridge & Cloud Infrastructure Changes

1. **Colab Single-GPU Prover Fixed & Live (No 4× 5090 Vast Prover Needed):**
   - Upgraded `google-colab-cli 0.8.0 → 0.8.1` (fixed Dec 4 HTTP 403 `Origin` header breakage on `/colab/ssh`).
   - Added `KillMode=process` to `colab-prover-open.service` and `colab-prover-ensure.service` so systemd stops killing `ControlPersist` SSH tunnels.
   - Stopped & disabled crash-looping `pft-sol-prover-tunnel-testnet-1.service`.
   - Single Colab **G4** (`NVIDIA RTX PRO 6000 Blackwell`, 98 GB, `12.35 CU/hr`, ~`7,321 CU` balance) is warm and verified (`35.0s` Groth16 proofs), serving `/run/user/1000/pft-sol-prover/prover.sock` + withdrawal door `:20628`.
2. **Vast.ai Cost Cleanup & Observer Restored:**
   - Destroyed 3 unused Vast instances (`64672002` redundant 4× 5090 prover `$66/day`, `64621459`, `64658750`).
   - Alex reloaded Vast.ai (`$204.40` credit). Only **`64672008`** (`solbridge-testnet1-observer`, `1× L40S`, `$1.29/hr`, `1.2 TB` disk free) is running — **new IP `70.27.210.7`** (SSH port `54078`, TVU `70.27.210.7:53867`).
   - Updated `/work/g/mainnet-observer.sh` (`.bak` saved) and `/mnt/HC_Volume_106212907/stakehub-hyperliquid/sol-live-testnet-1/sol_testnet_1_relay.py` (`.bak` saved) to `70.27.210.7` and epoch `1111`. `pft-sol-testnet-1-relay.service` is actively logging `[health] HEALTHY` (`observer_slot=480014439 pftl_height=1747`).

---

## 3. `postfiatl1v2` Repository State & Remaining Open PRs (Only 5 Left)

We diff-audited all 66 open PRs (full audit table: `pr_triage_all_66_dec10.md`), merged 9 verified unfixed bugs plus our PRs `#682` and `#683` (waiting for 100% full 18/18 GitHub CI on every merge), and closed only diff-verified superseded / post-testnet Train B PRs (branches preserved).

### The 5 Remaining Open PRs on `postfiatorg/postfiatl1v2`

| PR | Author | Branch | Action Needed |
|---|---|---|---|
| **`#677`** | `DRavlic` | `perf/attendance-relay-on-session` | **P0 for `r9` validator roll.** Eliminates the cold-to-hot idle WAN SLH-DSA re-warm stall we reproduced at `h=1460` (alongside already-merged `#630`). Finish CI & merge, then roll **`pq-testnet-1-r9`** across all 6 validators. |
| **`#604`** | `DRavlic` | `fastpay-compact-recovery-filing` | Compact FastPay recovery filing + 25-validator / 64-input root-key caps. Review/merge for next release. |
| **`#618`** | `bradsbots` | `fix/prune-plan-refuses-noop-boundary` | Updated Dec 10 20:24Z; review & merge when CI is green. |
| **`#477`** | `goodalexander` | `ss/navcoin-mint-backing` | 3 real issuer supply-cap fixes for NAVCoin; needs re-cut cleanly onto current `main`. |
| **`#322`** | `goodalexander` | `fix/p3-validator-release` | Release ELF architecture verification; needs rebase onto current `main`. |

### Live Performance Bottlenecks Observed During Load Testing (For `r9`+)
1. **Cold-to-hot WAN session stall (`h=1460`, 240s view-change + 10–13s SLH-DSA re-warms):** Fixed by `#630` (on `main`) + **`#677`** once rolled in `r9`.
2. **`validator-3` lag (`h=1700` vs `1747`):** Inspect `validator-3` catchup/session logs right now and verify why it fell 47 blocks behind during the FastPay wrap burst.
3. **`validator-2` (`66.42.48.39`) host outlier:** Apply latency is 2–3× slower (`460–711 ms`) than the other 5 validator hosts (`130–200 ms`).

---

## 4. Production Task Node (`postfiatorg/tasknode` @ `d207ebf` → `https://tasknode.postfiat.org`)

Both new-chain Task Node PRs passed 4/4 GitHub CI (plus 2 cycles of opposite-model Codex review and `gitleaks` clean) and merged to `postfiatorg/tasknode` `main` (`d207ebf`), superseding wallet-only PR `#520`:

1. **PR `#521` (`b9a100c`) — Per-Account Network Toggle (`legacy` ↔ `l1_testnet_1`) + Full `pf.msg.v1`/`pf.ptr` v5 Task Lifecycle:**
   - Postgres migration `182_account_network_preferences.sql` (`default = 'legacy'`, so existing `postfiatd` users are 100% untouched).
   - Authenticated `GET/PUT /api/account/network-mode` + clean lazy-loaded sidebar **Post Fiat L1** toggle (replaces old beta wallet button).
   - Opted-in accounts run Wallet (Option D FastPay-first), Tasks (`task-request`, `task-actions`, `task-submission`, `task-review-publication` sealed with X-Wing + `ML-DSA-87` `pf.msg.v1` + `pf.ptr` v5 + CIDv1 `raw`), FastPay v3 task rewards, daily airdrops, PQ Context Doc, Docs/Prompts, Terminal `/balance`, and `postfiat-testnet-1` explorer links.
2. **PR `#523` (`d207ebf`) — 1-Click Historical IPFS Port (`pf.ptr` v4 → `pf.msg.v1` `Manifest` + Post-Anchor Unpin):**
   - Postgres migration `183_account_history_port_checkpoints.sql` + `GET /api/account/history-port/status`, `POST /api/account/history-port/run`, `POST /api/account/history-port/confirm-anchor`.
   - Packs historical v4 Context/Tasks (+ optional browser-decrypted Docs) into an X-Wing + `ML-DSA-87` `CIDv1 raw` / multi-chunk `Manifest` (`<= 16 MiB`), emits 1 `pf.ptr` v5 checkpoint memo, verifies L1 anchor + manifest/chunk pins fail-closed before unpinning legacy v4 blobs (never unpinning unhydrated/client-supplied/shared CIDs).
   - Lazy-loaded **Port history** modal inside the `Post Fiat L1` banner (`9.37 kB` / `3.02 kB` gzip).
3. **Funded Option D FastPay Payout Pool & Fly Secrets (`tasknodeofficial-dev`):**
   - Provisioned dedicated Option D payout account **`pfe9a62843242a9c73191579818af38f0e4c1a8c6ec28ba2009dd1f9b8032fed46`** (keys stored `chmod 700` at `/home/postfiat/var/pq-testnet-1-tasknode-payout/`), funded with `100,000 PFT`, appointed epoch-1 `ML-DSA-87` everyday key, and wrapped **5 owned PFT objects (`10,000 PFT` each = `50,000 PFT` in FastPay pool)**.
   - Staged Fly secrets (`TASKNODE_SERVICE_XWING_SEED`, `TASKNODE_SERVICE_L1_ADDRESS`, `TASKNODE_FASTPAY_PAYOUT_ACCOUNT`, `TASKNODE_FASTPAY_PAYOUT_SEED_HEX`, `TASKNODE_FASTPAY_PAYOUT_KEY_EPOCH=1`, `TASKNODE_FASTPAY_GENESIS_HASH`, `TASKNODE_FASTPAY_REGISTRY_ID`) and deployed live to `https://tasknode.postfiat.org` (`tasknodeofficial-dev`, migrations `182` & `183` applied).

---

## 5. Immediate Next Priorities for Domagoj (In Order)

1. **Unstick `validator-3` (`:39653`, `h=1700` vs `1747`):** Inspect its journal/catchup state so all 6/6 validators return to `skew=0` and `ss_live_probe.py` returns to 8/8 green.
2. **Finish & merge PR `#677` (`perf/attendance-relay-on-session`), then roll `pq-testnet-1-r9`:** Eliminates the idle-to-busy cold-session stall and brings all 6 validators onto current `public/main` (including `#682` `orchard_delivery` status fields and `#630` + `#677` perf fixes).
3. **Ratify dormant protocol activations on `postfiat-testnet-1` post-`r9`:** Schedule governance activations (`orchard_delivery` `#660`, etc.) once all 6 validators run `r9` cleanly.
4. **Ops housekeeping:**
   - Disk is healthy (`180 GB` free on `/`, `283 GB` free on `/mnt/HC_Volume_106212907`; leaked `publish_market_lens.sh` `run.*` trap fixed).
   - Renew `claude auth login` before Dec 13–16.
   - Monitor `colab-prover-close.timer` / Vast observer `64672008` (`$1.29/hr`, `$204.40` credit).
