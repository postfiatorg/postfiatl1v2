# Handoff for Domagoj — End-of-Session Closeout (2026-12-09 UTC)

- **Date:** 2026-12-09 (UTC)
- **Author:** `postfiatchad` (Alex + Antigravity session)
- **Audience:** Domagoj (`dravlic`)
- **Live Network:** `postfiat-testnet-1` (`pq-testnet-1-r3`, 6 Vultr Option D PQ validators; genesis `80f4659518a4c8addc1e265a2c26bfab4cf055e75d5b66cf17342df897e5c614d8023a818c839002286ff7dd05171a98`)
- **In-Repo Specs Already Merged on `main`:**
  - `docs/specs/lean4-milestone-verification-plan.md` — full 12-milestone theorem-level Lean 4 gap plan
  - `docs/specs/devnet-tasknode-and-zoz-migration-plan.md` — 3-pillar Full Devnet Task Node (`postfiatd` deprecation) & ZOZ NFT Option D migration spec

---

## 0. Standing Safety Boundaries & Live Infrastructure State

1. **Live `postfiat-testnet-1` 6-Validator Fleet & Local Replica:**
   - Validators `validator-0..5` (`64.176.220.75`, `95.179.184.122`, `66.42.48.39`, `149.28.63.106`, `95.179.179.206`, `45.32.110.170`) live at `h >= 173`.
   - Local read replica on `127.0.0.1:39700`, explorer on `127.0.0.1:18086`; always query `39700` for read RPCs and submit txs to a non-proposer validator (e.g. `:39651`).
   - Governance `profile_governance_nonce` is **`5`** (consumed at `h=172` by `FastSwapCommitteeV1` Batch 5; next governance batch uses **`nonce = 6`**).
   - **Governance batch round rule verified at `h=168` & `h=172`:** Stop `postfiat-validator-${PROP}.service` right when `WAIT_H` commits, **omit `--quorum-early-full-propagation`** so peer votes use the full `--timeout-ms 120000`, and keep `FastSwapGovernanceBootstrapPayloadV1.activation_height > finalized_height`.
2. **Warm 4× RTX 5090 Solana Bridge Prover (`68.164.57.10:40120`):** Restored cleanly after `B24` SP1 proving (`host-live`, 4× `sp1-gpu-server`, `prover.sock`, `pft-sol-prover-tunnel-testnet-1.service` active). Do not touch `strata-qwen4-test` or `strata-qwen4-test-3`.
3. **AWS Nitro Enclave (`B24`):** Capture succeeded (`$423,556.83`, `~$0.016`); verified teardown `cleanupComplete: true`, `noOwnedBillableComputeRemaining: true`.
4. **StakeHub Perimeter A (`BMNRC`):** Never route through `0x1455` (`hyperliquid-main`), never modify `bmnrc-executor.service` or `~/.stakehub/vault.enc`, never overwrite `~/.config/postfiat/sol-bridge/vault.json`.
5. **Host & Repo Guardrails:** Serialize Cargo builds at `CARGO_BUILD_JOBS=4`; never modify `/home/postfiat/repos/navstrategies*` or delete `l1-superstructure` / `tn-superstructure`.

---

## 1. Complete Merged & Open PR Inventory (16 PRs Merged, 1 Open)

### A. Merged into `postfiatorg/tasknode` `main` (7/7 — ALL 4/4 CI GREEN)

| PR | Workstream | Summary |
| --- | --- | --- |
| **`#513`** | #6 ZOZ NFT Option D | Ported ZOZ NFT migration stack (`message-protocol.js`, `nft-protocol.js`, `nft-burn-migrator.js`, `nft-carryover.js`, `nft-migration-relay*.js`, `l1-nft-settle.py`, `zoz-carryover-plan.mjs`) to Option D (`pf<64-hex>`, `ML-DSA-87`, `postfiat-testnet-1`). 64/64 tests + 195-item dry run passed. |
| **`#514`** | #1 & #2 NAVCoins Gallery | Registered live `postfiat-testnet-1` `B24` & `BMNRC` asset IDs, methodologies, and 6-decimal USD scales in `server/l1/navcoin-metadata.json`. Verified live against `:39700`; live `navcoin-relay.service` reloaded. |
| **`#515`** | #5 Devnet Task Node **PR 2** | Unified Option D `pf.msg.v1` / `pf.ptr` v5 codec (`shared/l1-message-protocol.js`, `cek_commitment`, blinded `SEALED`, `MessageKeyBinding`, 16 MiB `Manifest`, zero-dep SHA-256/HKDF, zero inference-path regexes), raw CIDv1 IPFS (`server/context-ipfs-raw.js`), migration `181_account_l1_wallets.sql`, Option D `wallet-proof.js` + `account-wallets.js`. |
| **`#516`** | #5 Devnet Task Node **PR 3** | FastPay-first primary `Wallet` tab (`PrimaryWalletView.jsx` + non-destructive legacy XRPL archive toggle), FastPay RPC allowlist (`rpc-methods.js`, `gateway.js`), Option D FastPay engine (`fastpay.js`: `N <= 7`, `<= 16` inputs, `131,072 B` cap, Sui fee floor, wrap/send/merge/unwrap), Solana/Ethereum bridge copy polish. |
| **`#517`** | #5 Devnet Task Node **PR 4** | Option D `ML-DSA-87` FastPay task reward payouts (`fastpay-payout.js`, `fastpay-order.js`, `fastpay-config.js`), `task-review-worker.js` `fastpayDriver` wiring, zero-XRPL-seed `TASKNODE_L1_ONLY` bypass in `task-review-reward.js`, L1 `order_hash` reconciliation, and FastPay daily airdrops. |
| **`#518`** | #5 Devnet Task Node **PR 5** | Quantum-resistant Context Doc (`server/l1/context-pq.js`, single-block & `> 1 MiB` Manifest up to `16 MiB`), PQ Docs Library & Prompts key-wrapping + Option D collaboration challenges (`pq-doc-grants.js`, `pq-doc-grants-browser.js`), Task payload PQ envelopes + `pf.task.transition_signature.v2` (`ML-DSA-87`), and L1 `server/l1/tx-indexer.js`. |
| **`#519`** | #5 Devnet Task Node **PR 6A** | Opt-in `TASKNODE_LEGACY_PFTL_WRITES_DISABLED` `410 Gone` freeze gate (`legacy-write-gate.js` wired into `wallet-send.js`, `pftl-faucet.js`, `profile-nft-mint.js`), Option D Hive Governance & `postfiat-testnet-1` explorer URL helpers, unified Option D L1+FastPay terminal `/balance`, and standalone `scripts/check-legacy-xrpl-surface.mjs` audit script (baseline: 41 files / 103 refs). |

### B. Merged into `postfiatorg/postfiatl1v2` (`main` / `superstructure/manifests`) & `postfiatorg.github.io` (9 Merged)

| Repo / PR | Merge SHA | Workstream | Summary |
| --- | --- | --- | --- |
| **`postfiatl1v2#619`** | `superstructure/manifests` | #4 Docs & SuperStructure | Refreshed L1 new-chain status & pillar docs to `postfiat-testnet-1`; `superstructure-refresh.service` triggered. |
| **`postfiatorg.github.io#99`** | `main` | #4 Public Docs | Refreshed validator status banner & public site overviews to `postfiat-testnet-1`. |
| **`postfiatl1v2#620`** | `2d80c1a98` | #3 Lean 4 Phase 0 CI Gates | Hardened Lean 4 CI with Gates 9 (`PFSH02` Mathlib 112 thms), 10 (`lean4checker` / zero `[[allow]]`), and 12 (modeled-source drift report). 22/22 CI green. |
| **`postfiatl1v2#621`** | `066334c23` | #1 `B24` Schwab TEE Ops | Dynamic STS caller ARN, skip inaccessible KMS keys, default `pfrp2` Schwab host (76/76 pytest + live Nitro run, 18/18 CI green). |
| **`postfiatl1v2#622`** | `bc441e38a` | #5 Devnet Task Node **PR 1** | Option D `ML-DSA-87` + `sender_key_epoch` in `message.proto`/vectors/Python/JS, typed WASM FastPay & C1 message-key seed/binding/envelope helpers (`wasm32` clean), `x402` partial-ack quorum fix, `pf<64-hex>` withdrawal burn owner support. |
| **`postfiatl1v2#623`** | `bd2977c35` | Handoff + Specs | Initial Dec 9 handoff + `docs/specs/lean4-milestone-verification-plan.md` + `docs/specs/devnet-tasknode-and-zoz-migration-plan.md`. |
| **`postfiatl1v2#624`** | `4ebc34000` | #3 Lean 4 Phase 1A | `ConsensusV2/CompactVotes.lean`: **28 public theorems** (`#547/#579` compact votes + BFT commit agreement; 3/3 source pins matched, 0 drift). |
| **`postfiatl1v2#625`** | `fe2dd7efb` | #3 Lean 4 Phase 1B | `FastPayV3/CompactRecovery.lean`: **27 public theorems** (`#604` 25v/64-input `116,398 B / 116,425 B <= 131,072 B` exact arithmetic + Option D R3 key rotation + Sui fee floor matching 5 Rust vectors; 7/7 source pins matched, 0 drift). |
| **`postfiatl1v2#626`** | `a731e5a67` | #3 Lean 4 Phase 1C | `BridgeFinality/OptionDSolanaAndGenesis.lean`: **39 theorems** (`#586` genesis-bound activation height + `#608` governance payload exclusivity + `#571` `PFSOLRC2` 32-byte Option D recipients & bridge hold conservation). |
| **`postfiatl1v2#627`** | `b8f99db3d` | #3 Lean 4 Phase 1D | `NavcoinVault/OptionDAndFeeSchedule.lean`: **14 theorems** (Option D issuer/operator separation, `create_then_redeem_no_arbitrage`, settlement conservation, finalized NAV route binding; 9/9 source pins matched, 0 drift). |

*Combined `postfiatl1v2` `main` (`bd2977c35`) verified locally with `scripts/check-lean-formal-proofs`: **PASS — 4 Lean packages, 512 manifest-verified theorems, 1,675 definitions**, zero `sorry`, zero custom axioms, 100% kernel-replayed by `lean4checker v4.20.0`.*

### C. Open PRs (Waiting on Final CI)

| Repo / PR | Branch | Summary |
| --- | --- | --- |
| **`postfiatorg/postfiatl1v2#628`** | `feat/lean4-account-gov-v1-suite` (`66ba2af27`) | **Lean 4 Phase 2A — Brand-new 5th package `formal/lean/account-gov-v1/`:** **58 manifest-verified theorems** (31 headline theorems proving Option D `SLH-DSA-SHA2-256s` root + `ML-DSA-87` everyday key governance, epoch monotonicity, revocation/rotation exclusivity, `SpendingMeter`, `FastPayGuardEdit`, R1 `DepositWitness`, replay impossibility; auto-discovered by `scripts/check-lean-formal-proofs`, 6 modules replayed by `lean4checker v4.20.0`, 5/5 source pins matched, 0 drift). Once merged, `main` reaches **570 no-Mathlib theorems + 112 PFSH02 Mathlib theorems = 682 Lean 4 theorems**. |
| **This Final Handoff Update PR** | `docs/handoff-20261209-final-update` | Syncs this handoff with all 16 merged PRs, live confirmed `BMNRC` `h=173` primary market route, and `#628`. |

---

## 2. Live On-Chain NAVCoins State (`postfiat-testnet-1`) — **BOTH 100% LIVE & VERIFIED**

- **`B24`** (`fbaf50d057e856a392f28f71e6706166c133bacf012651f142d0371b877c3831c0c7b94b899daab8f7bc03ba9f2009dc`):
  - Live Schwab AWS Nitro Enclave capture (`$423,556.83`, `controlled_value = 0`), SP1 Groth16 proved & verified, **Epoch 1 finalized at `h=169`**, live in `navcoin-relay.service`.
- **`BMNRC`** (`a06661c7f8d40f69513fef41e38ead219dfe0cb586ecb45ae6b894859365f8e580c9b997075817742f128052f3ae41d6`):
  - Live StakeHub Perimeter A EIP-1186 + Felix (`$11.51185968`) + Hyperliquid `xyz:BMNR` isolated equity (`$650.475674`, `controlled_value = 0`), SP1 Groth16 proved & verified, **Epoch 1 finalized at `h=170`**.
  - **`FastSwapCommitteeV1` Governance Batch 5 accepted 6/6 at `h=172`** (`nonce = 5`, `activation_height = 173`, `accepted_count = 1, rejected_count = 0`).
  - **Primary Market Route `pftl-bmnrc-testnet1-primary-v1` ACCEPTED at `h=173`** (`pftl_uniswap_route_init_v2` + `pftl_uniswap_route_epoch_advance`, `live_value_enabled: true`, bridged Solana `PFUSDC` `53fa3781...`).
  - **Live `discoverRegistry` verified on `tcp://127.0.0.1:39700`:** `book.available = true`, `create.available = true`, `cash_in.available = true (mode = "subscription")`, and `navcoin-relay.service` reloaded (`active`).

---

## 3. Remaining Follow-Up Items for Domagoj / Next Session

1. **Merge `postfiatorg/postfiatl1v2#628` (`formal/lean/account-gov-v1/`)** + this final handoff update PR once CI clears, and confirm `main` `rust-ci` + `lean-models` runs pass cleanly.
2. **Deploy updated `tasknode` `main` (`#513–#519`) to Fly production** (remembering migration `181_account_l1_wallets.sql`, refreshing `wallet_wasm` bundle from merged `postfiatl1v2#622`, and testing live browser FastPay wrap/send/unwrap + FastPay task reward payout on `postfiat-testnet-1`).
3. **ZOZ NFT Live Carry-Over & Final `postfiatd` Decommission (PR 6B):**
   - Collect signed `pf.nft.owner_map.v1` mappings from the **4 distinct owners** (`rsS2Y6...` 112, `rBTYXw...` 75, `rPo8Gk...` 7, `rKF7zT...` 1) and decide on the 200 remaining unburned live `postfiatd` NFTs.
   - Execute `scripts/zoz-carryover-plan.mjs` on `postfiat-testnet-1`.
   - Flip `TASKNODE_LEGACY_PFTL_WRITES_DISABLED=true`, archive `pftl_transactions`, remove the 41 files / 103 legacy refs tracked by `scripts/check-legacy-xrpl-surface.mjs --fail-on-any`, remove `xrpl` / `ripple-*`, and power down `postfiatd`.
4. **L1 Bridge ML-DSA-87 & Lean 4 Phase 2B+:**
   - Add ML-DSA-87 validator verification inside `crates/pfusdc_proofs` (per Dec 8 handoff `#617`).
   - Next Lean 4 Phase 2 suites (`docs/specs/lean4-milestone-verification-plan.md`): `keyed-ledger-v1` (lock ordering `#593/#613`), `VerifierV2.sol` / `ExportRefund` drift cleanup (5 remaining legacy pins in `bridge-finality`), and Pillars 01/02/03/04/08.
   - Optional follow-up in `agtico/pftdocs` (`src/common/postfiat-wallet-auth.js`) for Option D `ML-DSA-87` login signatures.
