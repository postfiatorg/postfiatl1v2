# Handoff for Domagoj — `postfiat-testnet-1` NAVCoins (`B24` & `BMNRC`), Lean 4 Phase 0 CI Gates, ZOZ Option D Stack, Docs Refresh & Full Devnet Task Node (PR 1–3)

- **Date:** 2026-12-09 (UTC)
- **Author:** `postfiatchad` (Alex + Antigravity session)
- **Audience:** Domagoj (`dravlic`)
- **Live Network:** `postfiat-testnet-1` (`pq-testnet-1-r3`, 6 Vultr validators, Option D PQ: `SLH-DSA-SHA2-256s` root `pf<64-hex>` + appointed `ML-DSA-87` everyday keys; genesis `80f4659518a4c8addc1e265a2c26bfab4cf055e75d5b66cf17342df897e5c614d8023a818c839002286ff7dd05171a98`)
- **Accompanying In-Repo Plans Pushed With This Handoff:**
  - `docs/specs/lean4-milestone-verification-plan.md` — full theorem-level Lean 4 gap plan across all 12 milestones (418 lines)
  - `docs/specs/devnet-tasknode-and-zoz-migration-plan.md` — full 3-pillar Devnet Task Node (`postfiatd` deprecation) & ZOZ NFT Option D migration execution spec

---

## 0. Standing Safety Boundaries & Live Infrastructure State

Please preserve these operational guardrails while picking up:

1. **Live `postfiat-testnet-1` 6-Validator Fleet & Local Replica:**
   - Validators `validator-0..5` (`64.176.220.75`, `95.179.184.122`, `66.42.48.39`, `149.28.63.106`, `95.179.179.206`, `45.32.110.170`) are live at **`h=172`** (`h=173` in flight carrying `BMNRC` primary-market route activation).
   - Local read replica on `127.0.0.1:39700` and explorer on `127.0.0.1:18086`; always query `39700` for read RPCs (`status`, `account`, `asset_info`, `nav_reserve_proof_status`, `asset_fee_quote`) and submit txs to a non-proposer validator (e.g. `:39651`).
   - **Governance batch round lesson verified at `h=168` and `h=172`:**
     - Stop `postfiat-validator-${PROP}.service` right when `WAIT_H` commits (before `PROP` can spend `H4 view 0`).
     - **Omit `--quorum-early-full-propagation`** on `transport-peer-certified-batch-round` so peer votes get the full `--timeout-ms 120000` instead of the 10s `PeerVotePhase` deadline (Vultr peer verification takes ~12–16s).
     - `FastSwapGovernanceBootstrapPayloadV1.activation_height` MUST be strictly **`> finalized_height`** (`crates/execution/src/fastswap_control.rs:92`).
     - Governance `profile_governance_nonce` is now **`5`** (consumed at `h=172`; next governance batch uses **`nonce = 6`**).
2. **Live Warm 4× RTX 5090 Solana Bridge Prover (`68.164.57.10:40120`):**
   - Temporarily borrowed 1 GPU for `B24` SP1 Groth16 proving (`109.45s`) and **restored cleanly** (`host-live`, 4× `sp1-gpu-server`, `prover.sock`, and `pft-sol-prover-tunnel-testnet-1.service` active).
   - Do **not** touch the two unrelated Vast instances (`strata-qwen4-test`, `strata-qwen4-test-3`).
3. **AWS Nitro Enclave (`B24`):**
   - Live capture succeeded (`runId: b23-tee-testnet1-20261209-001139`, `i-0a3b4d953f7eb5403`, 5m02s, `~$0.016`).
   - Verified cleanup: `cleanupComplete: true`, `errors: []`, `noOwnedBillableComputeRemaining: true`, systemd cleanup timer disabled.
4. **StakeHub Perimeter A (`BMNRC`):**
   - Never route `BMNRC` through `0x1455` (`hyperliquid-main`), never modify `bmnrc-executor.service` or `~/.stakehub/vault.enc`, and never overwrite `~/.config/postfiat/sol-bridge/vault.json`.
5. **Host Build & Repo Boundaries:**
   - Never run parallel Cargo builds on the build host; serialize at `CARGO_BUILD_JOBS=4`.
   - Never modify `/home/postfiat/repos/navstrategies*` or delete `l1-superstructure` / `tn-superstructure` worktrees.
   - Live `navcoin-relay.service` (`systemctl --user`) runs out of `/home/postfiat/repos/_bm_worktrees/tasknode-pq-testnet-1` and was already reloaded with the merged `postfiatorg/tasknode#514` `server/l1/navcoin-metadata.json`.

---

## 1. Master PR & Merge Inventory (All 6 Workstreams)

### A. Already Merged to `main` (or `superstructure/manifests`) Today

| Repo / PR | Workstream | Head / Merge | Summary & Verification |
| --- | --- | --- | --- |
| **`postfiatorg/postfiatl1v2#619`** | #4 Docs & SuperStructure | Merged into `superstructure/manifests` | Refreshed L1 new-chain status & pillar docs to `postfiat-testnet-1`; `superstructure-refresh.service` triggered. |
| **`postfiatorg/postfiatorg.github.io#99`** | #4 Public Docs | Merged into `main` | Refreshed validator status banner & public site overviews to `postfiat-testnet-1`. |
| **`postfiatorg/tasknode#513`** | #6 ZOZ NFT Option D | Merged (`c0c267d`, 4/4 CI green) | Ported full ZOZ NFT migration stack (`message-protocol.js`, `nft-protocol.js`, `nft-burn-migrator.js`, `nft-carryover.js`, `nft-migration-relay*.js`, `l1-nft-settle.py`, `zoz-carryover-plan.mjs`) to Option D (`pf<64-hex>`, `ML-DSA-87`, `postfiat-testnet-1`). 64/64 tests + 195-item dry run against `/home/postfiat/var/nft-migration/relay-ledger.json` passed. |
| **`postfiatorg/postfiatl1v2#620`** | #3 Lean 4 Phase 0 CI Gates | Merged (`2d80c1a98`, **22/22 CI green**) | Hardened Lean 4 formal verification CI with Gates 9 (`PFSH02` Mathlib check), 10 (`lean4checker` axiom/symbol verification), and 12 (modeled-source drift report). All 4 Lean CI jobs + full Rust/PQ test suite passed. |
| **`postfiatorg/tasknode#514`** | #1 & #2 NAVCoins Gallery | Merged (`cf5f27cb`, **4/4 CI green**) | Registered live `postfiat-testnet-1` `B24` and `BMNRC` asset IDs, methodologies, and 6-decimal USD scales in `server/l1/navcoin-metadata.json`. Verified live against `tcp://127.0.0.1:39700` via `discoverRegistry`; live `navcoin-relay.service` reloaded. |

### B. Open PRs Pushed & Ready for Review / CI Completion / Merge

| Repo / PR | Branch & Commit | Workstream | Local Verification | CI Status (at Handoff) | Next Action |
| --- | --- | --- | --- | --- | --- |
| **`postfiatorg/postfiatl1v2#621`** | `feat/navcoin-testnet1-ops` (`700dfc1b`) | #1 `B24` Schwab TEE Ops | `pytest tools/nav-reserve-proof/schwab-tee/operator/` **76/76 pass** + live Nitro Enclave capture & teardown | 0 failures; `evm-contracts`, `wallet-and-proxy`, `collection-dependency`, `rust-supply-chain` passed; Rust jobs running | Review & squash-merge once CI finishes green. |
| **`postfiatorg/postfiatl1v2#622`** | `feat/devnet-tasknode-option-d-pr1` (`9b8d5b709`) | #5 Devnet Task Node **PR 1** | `test-message-protocol-vectors.py --require-protoc` (11 vectors), Python 16/16, `wallet-wasm` 22/22 + `wasm32` clean, `rpc-sdk` 4/4, `x402-facilitator` all pass (incl. new partial-ack quorum refusal), `wallet-proxy` 62/62 | 0 failures; CI running | Review (check `ML-DSA-87` + `sender_key_epoch` additive proto fields, WASM exports, x402 quorum fix, `pf<64-hex>` withdrawal burn owner) & squash-merge when green. |
| **`postfiatorg/tasknode#515`** | `feat/devnet-tasknode-pfmsg-v5-pr2` (`5996e9c9`, cleanly rebased onto `main` `#514`) | #5 Devnet Task Node **PR 2** | **Previously 4/4 CI GREEN** on `ef9d5e65`; rebased cleanly onto `#514` (`cf5f27cb`). `check:fast`, `inference-no-regex-check`, `runtime-role-boundary-smoke`, `test:l1` 336/336, `migration-registration-smoke`, `build`, `test:e2e` all pass | Re-running after rebase onto `#514` (0 failures) | Squash-merge as soon as post-rebase 4/4 CI turns green. |
| **`postfiatorg/tasknode#516`** | `feat/devnet-tasknode-fastpay-wallet-pr3` (`da0f8176`) | #5 Devnet Task Node **PR 3** | `check:fast`, `inference-no-regex-check`, `fastpay.test.mjs` (against real Option D WASM), `test:l1` 336/336, `test:unit`, `test:integration`, `test:smoke`, `build` + `bundle-budget-check` (`135.30 kB / 140 kB`), `test:e2e` all pass | 2/4 already green (`container`, `supply-chain`), `check` + `recovery` running | Review FastPay-first primary Wallet tab UX & gateway allowlist, then squash-merge after `#515` (check for zero rebase conflicts). |
| **This Handoff PR** | `docs/handoff-20261209-domagoj` | Handoff + Specs | Docs-only PR pushing this handoff + `docs/specs/lean4-milestone-verification-plan.md` + `docs/specs/devnet-tasknode-and-zoz-migration-plan.md` | — | Merge once reviewed. |

*(Every local worktree under `/home/postfiat/repos/_bm_worktrees/` was audited prior to handoff: zero uncommitted feature changes remain.)*

---

## 2. Workstream-by-Workstream Detailed Status

### Workstream #1 — `B24` Schwab AWS Nitro Enclave NAV Proof (`postfiat-testnet-1`) — **LIVE & FINALIZED**

- **Live On-Chain State:**
  - `B24_ASSET_ID`: `fbaf50d057e856a392f28f71e6706166c133bacf012651f142d0371b877c3831c0c7b94b899daab8f7bc03ba9f2009dc`
  - `B24_PROFILE_ID`: `230f9af1340b24bdf16adf6a4dabdbc2102f695b781a72fda654c48092b4734ac267e13384c07cc8652c90f05cb61b96` (`challenge_window_blocks = 0`)
  - Issuer: `pf7f807c44fab740f827a35b1bf3813d5e14ef8d0d4b76d7c7b01bf8f4620c3679` (`b24-issuer`, `epoch=1`, `ML-DSA-87`)
  - Operator: `pff97427db19754bf9e2ab186e8d0777a07d58cc566ed65b3a7e9b612a3c96289c` (`b24-operator`, `epoch=1`, `ML-DSA-87`)
  - **Epoch 1 Finalized at `h=169`:** Verified Schwab Net Liquidation Value **`$423,556.83`** (`423,556,830,000` micro-USD atoms, `valuation_unit = "USD"`, `controlled_value = 0`, `nav_per_unit = 1_000_000`, `state = "finalized"`).
  - SP1 Groth16 Proof (`sp1-nav-reserve-v1`): `356` proof bytes, `584` public values bytes, `vkey = 0x00937936...`, `independently_verified: true`.
  - Encrypted Nitro Enclave archive verified (`3/3` artifacts authenticated; Schwab OAuth refresh token current on `heartcenter@100.115.20.115` `pfrp2`).
- **Operational Code Fixes:** `postfiatorg/postfiatl1v2#621` (dynamic STS caller ARN, skip inaccessible KMS keys, default `pfrp2` Schwab host).
- **Gallery:** Registered via merged `postfiatorg/tasknode#514` and live in `navcoin-relay.service`.

### Workstream #2 — `BMNRC` StakeHub Perimeter A NAVCoin (`postfiat-testnet-1`) — **FINALIZED ON-CHAIN, PRIMARY MARKET ACTIVATING AT `h=173`**

- **Live On-Chain State:**
  - `BMNRC_ASSET_ID`: `a06661c7f8d40f69513fef41e38ead219dfe0cb586ecb45ae6b894859365f8e580c9b997075817742f128052f3ae41d6`
  - `BMNRC_PROFILE_ID`: `0b0b43d6f60b74f035fb9b1fe87e183e0fd939592ab22071eed565516f3112d12df0370e6c09fb1020738c6e95271020` (`challenge_window_blocks = 0`)
  - Issuer: `pf6810385f9a0e97c6221cd38069276582ddbaa6d9108ba5112455f98f3efe48c1` (`bmnrc-issuer`, `epoch=1`, `ML-DSA-87`)
  - Operator: `pfe6379019338f224d3d1ba67e4542f18ccd1b2c3ec0f2af91c522d71179d3f0d7` (`bmnrc-operator`, `epoch=1`, `ML-DSA-87`)
  - Holder: `pf9a409cd052d415b4294e56e2199e4517af7435a9def113cd61a574c8df109040` (`bmnrc-holder`, holds `650,475,674` `BMNRC` opening supply + trustlines for `BMNRC` and bridged Solana `PFUSDC` `53fa3781...`)
  - **Epoch 1 Finalized at `h=170`:** Verified Perimeter A NAV **`$650.475674`** (`spot+cash = $213.544978` from live Ethereum mainnet EIP-1186 `BMNRon`/`USDC` storage proofs + Felix `$11.51185968` quote; `hl_isolated = $436.930696` from live Hyperliquid `xyz:BMNR` isolated equity; `controlled_value = 0`, `circulating_supply = 650_475_674`, `nav_per_unit = 1_000_000`, `state = "finalized"`).
  - SP1 Groth16 Proof (`sp1-nav-reserve-v1` via `ed25519-attestation-v1` with 2 pinned attestors binding the live EIP-1186 + Felix + HL `disclosure_commitment`): `356` proof bytes, `584` public values bytes, `program_vkey = 0x000c7271e0711abce0c61d293222fd4a144599a779db8cadadc4df35e31a4100`, `valid: true`, `reportedOnly: false`.
  - **`FastSwapCommitteeV1` Governance Bootstrap ACCEPTED 6/6 at `h=172`:** `batch_id = 036da30c...`, `nonce = 5`, `activation_height = 173`, `committee_root = 5eb93c7bf9b8f734b88c21d0e239efbecd30b593f8ec3e896c5d841a892fe75c0fea7d4b9d72915e25b56469426f40f0`, receipt `"FastSwap governance bootstrap applied"` (`accepted_count = 1, rejected_count = 0` across all 6 validators).
  - **Primary Market Route Activation (In Flight at `h=173`):** `pftl_uniswap_route_init_v2` (`seq = 6`) + `pftl_uniswap_route_epoch_advance` (`seq = 7`, `route_id = "pftl-bmnrc-testnet1-primary-v1"`, `live_value_enabled: true`, `settlement_source_asset_ids: ["53fa3781d1589dbb7ce0fea3bf9c477d48bb927d82dc469b686a453dc76bb0db8e41a599deee86ea6549ee671de02e4e"]`) were admitted to `:39651` at `h=172`.
  - **Quick Verification Command for Domagoj:**
    ```bash
    # Confirm pftl-bmnrc-testnet1-primary-v1 has live_value_enabled=true and Task Node discoverRegistry flips create/cash_in/book=true:
    cd /home/postfiat/repos/_bm_worktrees/tasknode-navcoin-testnet1 && node -e '
      import("./server/l1/navcoin-registry.js").then(async ({ discoverRegistry }) => {
        const { localRpc } = await import("./server/l1/read-rpc.js");
        const { readFileSync } = await import("node:fs");
        const meta = JSON.parse(readFileSync("./server/l1/navcoin-metadata.json", "utf8"));
        const coins = await discoverRegistry(localRpc({ L1_HISTORY_RPC_URL: "tcp://127.0.0.1:39700" }), meta);
        for (const c of coins) console.log(c.slug, c.capabilities.create, c.capabilities.cash_in, c.capabilities.book);
      });
    '
    ```
    *(All ops scripts and non-secret artifacts live in `/home/postfiat/var/pq-testnet-1-navcoins/`.)*

### Workstream #3 — Lean 4 Verification Plan & Phase 0 CI Gates — **PLAN COMPLETE, PHASE 0 MERGED (`#620`)**

- Full theorem-level gap plan across all 12 Big Milestone pillars committed at `docs/specs/lean4-milestone-verification-plan.md`.
- **Phase 0 CI Hardening MERGED (`postfiatorg/postfiatl1v2#620`, `2d80c1a98`, 22/22 CI green):**
  - Gate 9: `PFSH02` Mathlib suite (`112` theorems) brought into CI.
  - Gate 10: `lean4checker` zero-sorry / foundational-axiom enforcement verified.
  - Gate 12: Automated modeled-source drift report comparing Rust/Solidity source changes against `formal/lean/` manifests.
- **Next Lean Phases (for Domagoj / verification sprint — see `docs/specs/lean4-milestone-verification-plan.md`):**
  - Retire stale `/home/postfiat/repos/postfiat-lean` snapshot (canonical home is `postfiatl1v2/formal/lean/`).
  - Phase 1 priority gaps: Option D dual-scheme root accounts (`#556/#567/#568`), compact consensus votes (`#547/#579`), 25-validator compact FastPay recovery (`#604`), vote-order-insensitive fence comparison (`#601`), keyed ledger engine lock ordering (`#593/#613`), and `PFTLReceiptFinalityVerifierV2.sol` + `PFSOLRC2` bridge drift (`#530/#571`).

### Workstream #4 — Docs & SuperStructure Ontology Refresh — **100% DONE & MERGED**

- Merged `postfiatorg/postfiatl1v2#619` (`superstructure/manifests`) + `postfiatorg/postfiatorg.github.io#99` (`main`).

### Workstream #5 — Full Devnet Task Node (`postfiatd` Deprecation) — **SPEC COMPLETE, PR 1–3 OPEN, PR 4–6 READY**

Alex confirmed the 3-pillar target architecture (captured in `docs/specs/devnet-tasknode-and-zoz-migration-plan.md`):
1. **FastPay-first Wallet, Rewards & Bridge UX:** Default FastPay wallet in the primary Wallet tab, FastPay task rewards (`PostgresFastPayPayoutStore` + `pf.reward.v1`), and smooth L1 <-> FastPay / Solana / Ethereum bridge UX.
2. **Blog-spec Messaging Protocol (`postfiat.message.v1` / `pf.ptr` v5) with Option D Parity:** `SIGNATURE_ALGORITHM_ML_DSA_87 = 2` + `sender_key_epoch`, `cek_commitment`, blinded `SEALED` tags, `MessageKeyBinding`, and 16 MiB multi-chunk `Manifest`.
3. **Quantum-Resistant Doc System:** Unified `postfiat.message.v1` (X-Wing `ML-KEM-768 + X25519` + XChaCha20-Poly1305 + raw-byte `ML-DSA-87` + deterministic CIDv1 `raw` blocks + 16 MiB `Manifest` + `pf.ptr` v5 anchoring) replacing classical X25519/secp256k1 key-wrapping and `pf.ptr` v4 across Context Doc (`CONTENT_KIND_CONTEXT = 5`), Docs Library/Prompts key-wrapping & collaboration challenges (`CONTENT_KIND_DOCUMENT = 10`), and evidence docs. *(Audit note: no separate `pf.doc` ML-KEM-1024 crate existed; Docs Library & Prompts already use AES-256-GCM locally, so upgrading their key-wrapping & auth challenges to X-Wing + Option D ML-DSA-87 closes the quantum gap cleanly. If Alex wants NIST Level-5 ML-KEM-1024 for archival docs, add `CIPHER_SUITE_XWING_1024_XCHACHA20_POLY1305 = 4` additively to `message.proto`.)*

**6-PR Execution Status:**
- **PR 1 (`postfiatorg/postfiatl1v2#622`) — OPEN:** Option D `ML-DSA-87` + `sender_key_epoch` in `message.proto`/vectors/Python/JS, typed WASM FastPay & C1 message-key seed/binding/envelope helpers (`wasm32` clean), `x402` facilitator partial-ack quorum fix, and `pf<64-hex>` burn owner support in `wallet-proxy/pfusdc-withdrawal-jobs.js`.
- **PR 2 (`postfiatorg/tasknode#515`) — OPEN (rebased on `#514`, previously 4/4 CI green):** Unified `shared/l1-message-protocol.js` + `server/l1/message-protocol.js` (`cek_commitment`, blinded `SEALED`, `MessageKeyBinding`, 16 MiB `Manifest`, zero-dep SHA-256/HKDF, zero inference-path regexes), `server/context-ipfs-raw.js` (`pinRawCidv1Block` / `fetchRawCidv1Block`), migration `181_account_l1_wallets.sql`, and Option D `wallet-proof.js` + `account-wallets.js`.
- **PR 3 (`postfiatorg/tasknode#516`) — OPEN (2/4 CI green, 2 running):** FastPay RPC allowlist (`rpc-methods.js`, `gateway.js`), Option D FastPay engine (`fastpay.js` enforcing `N <= 7`, `<= 16` inputs, `131,072 B` cap, Sui-inspired fee floor), unified PFT balance + Wrap/Send/Merge/Unwrap UI, primary `Wallet` tab promotion (`PrimaryWalletView.jsx` + non-destructive legacy XRPL archive toggle), and updated Solana/Ethereum bridge copy (`135.30 kB / 140 kB` bundle budget).
- **PR 4 (Next — `tasknode`):** Upgrade `server/l1/fastpay-payout.js` from `ml_dsa65`/`devnet-2` to Option D `ML-DSA-87` + `key_epoch` + `postfiat-testnet-1`, inject `fastpayDriver` (`PostgresFastPayPayoutStore`, migration `169`) in `server/task-review-worker.js:76`, bypass XRPL seeds in `server/task-review-reward.js:404-422` when `TASKNODE_L1_ONLY=true`, and update `task-reward-reconciliation.js` + `profile-daily-airdrop-issuance.js`. *(Note: after PR 1 `#622` merges, rebuild & publish the updated `wallet_wasm` bundle into `tasknode` if PR 4/5 calls the new typed WASM exports.)*
- **PR 5 (After PR 4 — `tasknode` + `pftdocs`):** Port Context Doc (`context-publish.js`), Docs Library/Prompts key-wrapping & collaboration challenges (`collaboration-client.js`, `DocsLibraryView.jsx`, `PromptDevices.jsx`, `collaboration-routes.js`, `prompt-routes.js`), Task lifecycle (`task-{request,actions,submission,generation-worker,review-publication,transition-signatures}.js`), and deploy `server/l1/tx-indexer.js` replacing `pftl-cache-*`. Follow-up in `/home/postfiat/repos/pftdocs` (`src/common/postfiat-wallet-auth.js`).
- **PR 6 (Final — `tasknode` + Ops):** Execute live ZOZ carry-over (#6), freeze legacy `r...` writes (`410 Gone`), archive `pftl_transactions`, delete `server/pftl-*.js` & `xrpl`/`ripple-*` deps + add CI import guard, and decommission `postfiatd`.

### Workstream #6 — ZOZ NFT Option D Migration (`postfiatd` -> `postfiat-testnet-1`) — **CODE MERGED (`#513`), READY FOR 4 OWNER SIGNATURES**

- `postfiatd` (`wss://ws.testnet.postfiat.org`) is still producing ledgers (`~3.5s/ledger`) but pruned history `< 8650054`, so historical burns (`8479845..8508113`) cannot be re-queried via live RPC and MUST use the carry-over flow merged in **`postfiatorg/tasknode#513`**.
- **195 owed carry-over NFTs** (`194` minted on `devnet-2` + `1` burned `claim_signed_and_pinned` on `rsS2Y6...`) span **only 4 distinct owners**:
  - `rsS2Y6CK9dz9dVFjJvRyD2gBdoLPqjaXRZ`: 112 owed (`2` live unburned on `postfiatd`)
  - `rBTYXwQofjJraScghrzt9CUHCa1gzUxknC`: 75 owed (`2` live unburned)
  - `rPo8GkCA9YMKzuJGTHbj11kdVfPqSJHxNx`: 7 owed (`14` live unburned)
  - `rKF7zToDECjwtYZAM3JLrdQDto9fvTbQSf`: 1 owed (`182` live unburned)
- **Blocker for live execution:** Collect signed `pf.nft.owner_map.v1` attestations mapping each of the 4 owners to their active `postfiat-testnet-1` `pf<64-hex>` account, decide disposition of the 200 remaining unburned live `postfiatd` NFTs (final burn-migrate window vs `pin_only`), sync `/home/postfiat/var/nft-migration/tasknode` to `main`, and execute `scripts/zoz-carryover-plan.mjs`.

---

## 3. Exact Pickup Order for Domagoj

1. **Confirm `BMNRC` `h=173` primary market activation** (run the 5-line `discoverRegistry` snippet in §2 Workstream #2 above; if `h=173` didn't carry both Stage `c` txs, check `http://127.0.0.1:18086/api/explorer/v1/block/173` and re-run `submit_final_stages.py --stage c --port 39651` for any unexecuted op).
2. **Merge the 4 already-pushed green/in-flight PRs (with independent review per Rule 1):**
   1. `postfiatorg/tasknode#515` (Workstream #5 PR 2 — rebased onto `#514`, waiting on re-run of 4/4 CI)
   2. `postfiatorg/tasknode#516` (Workstream #5 PR 3 — FastPay-first primary Wallet tab & Bridge UX; rebase cleanly after `#515` if needed)
   3. `postfiatorg/postfiatl1v2#621` (Schwab TEE operator fixes — 76/76 pytest + live Nitro run)
   4. `postfiatorg/postfiatl1v2#622` (Workstream #5 PR 1 — Option D `message.proto`, WASM FastPay/X-Wing helpers, x402 quorum fix, `pf<64-hex>` withdrawal burn owner)
3. **Continue Workstream #5 with PR 4 -> PR 5 -> PR 6** (`docs/specs/devnet-tasknode-and-zoz-migration-plan.md`):
   - **PR 4 (`tasknode`):** Option D FastPay task reward payouts (`fastpay-payout.js` -> `ML-DSA-87`/`postfiat-testnet-1`, wire `fastpayDriver` in `task-review-worker.js:76`, remove unconditional XRPL seed check in `task-review-reward.js:404-422`).
   - **PR 5 (`tasknode` + `pftdocs`):** Quantum-resistant Context Doc, Docs Library/Prompts key-wrapping & collaboration challenges, Task lifecycle `pf.msg.v1`/`pf.ptr` v5 cutover, and `server/l1/tx-indexer.js`.
   - **PR 6 (`tasknode` + Ops):** ZOZ 195-item live carry-over (once 4 owner signatures are collected) + `postfiatd`/`xrpl` removal.
4. **Coordinate on L1 Bridge ML-DSA-87 & Lean 4 Phase 1:**
   - Note from your Dec 8 handoff (`#617`): bridge SP1 proofs (`crates/pfusdc_proofs`) still only accept ML-DSA-65 validators today and need ML-DSA-87 support to verify `postfiat-testnet-1` consensus blocks directly.
   - Lean 4 Phase 1 highest-ROI targets (`docs/specs/lean4-milestone-verification-plan.md`): Option D dual-scheme root accounts, compact votes (`#547/#579`), 25v compact FastPay recovery (`#604`), and keyed ledger lock ordering (`#593/#613`).
