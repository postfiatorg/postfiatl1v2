# Code P0 Sweep, Prod Soak, r7 WAN Rollout, and MVR Triage

- **Operator:** Antigravity Multi-Model Orchestrator (`antigravity`, for Alex)
- **Date:** 2026-12-10 UTC

## BLUF

Closed all 22 verified codebase P0s across 10 components via opposite-model cross-review (`PRs #649`–`#661`), shipped a real 4-validator / 8-process production soak harness (`scripts/run-prod-soak`), integrated all 9 live WAN `release/pq-testnet-1-r6` operational fixes into `public/main` (`PR #662`, `fbbf809df`), and completed a zero-downtime rolling deployment of **`pq-testnet-1-r7`** across all 6 global WAN validators with a live probe confirming 66 consecutive healthy blocks (`h = 430 → 496`), 4.5–5.0× faster `local_apply_ms`, and `0` un-cut WAL backlog. Also updated SuperStructure (`6897be6`) with the 4-stage `SPEC · CODE · SOAK · LIVE` readiness strip, audited all 85 conformance reports (`< 60` / `material_value_risk`) against `fbbf809df` into a prioritized Tier A / B / C queue, and recovered host `/` disk space from `3.2 GB` to `191 GB` free. See [Current State](../status/chain-state-current.md) for standing fleet status.

## Current state

### Deployment & Repository Lineage (Live Probe Performed)

- **Repository branch & HEAD:** `public/main` @ `fbbf809df` (`PRs #649`–`#662` merged on 2026-12-09/10 UTC).
- **Deployed WAN release & binary lineage:** `pq-testnet-1-r7` built `--release --features new-devnet-accounts` from `public/main` (`fbbf809df`), `postfiat-node` SHA-256 `33ddeaceec59744f88ebdfb252b32dc9739f3cc1c46dd6048f6445c013d88695`, signed ML-DSA-87 deployment manifest verified on all 6 hosts (`/home/postfiat/var/pq-testnet-1-r7/`; `r6` rollback units backed up at `/etc/postfiat/releases/pq-testnet-1-r6/rollback-units/`).
- **Last observed live fleet state (direct live SSH/HTTP probe at `2026-12-10 02:28 UTC`):** All 6/6 WAN validators (`validator-0` `64.176.220.75`, `validator-1` `95.179.184.122`, `validator-2` `66.42.48.39`, `validator-3` `149.28.63.106`, `validator-4` `95.179.179.206`, `validator-5` `45.32.110.170`) converged at `height = 496` (+66 clean consecutive blocks since rollout at `h = 430`, zero stalls):
  - **`local_apply_ms`:** `694–763 ms` (`r6`, `h = 420–426`) → **`153.4–167.5 ms`** (`r7`, `h = 432–492`) (**4.5×–5.0× faster**)
  - **`vote_requests_ms` (WAN quorum):** `942–12,951 ms` → **`680.5–730.1 ms`** (**up to 19× faster**)
  - **Full WAN consensus `round_ms` (`view=0`):** `11,545–23,494 ms` → **`4,634–4,775 ms`** (**2.5×–5.0× faster**; idle empty blocks still emit every ~60s per `--heartbeat-ms 60000`)
  - **Un-cut `ledger-engine` WAL backlog:** `153` blocks (`CURRENT` stuck at `h = 257` on `r6`) → **`0` blocks** across all 6 hosts
- **Merged but undeployed / pending local services:**
  - All 6 WAN validators are on `fbbf809df` (`r7`), carrying all new governed features dormant until scheduled via Cobalt governance (`dex_fill_budget_v1`, `escrow_security_v2`, `vault_bridge_deposit_liveness_v1`, `pfusdc_arc_header_sync`, `fastpay_pruning_v1`, `orchard_deposit_binding_v1`, plus existing `navcoin_vault_safety_v1`). Historical replay and `genesis_hash` are byte-identical (`skip_serializing_if = "Option::is_none"`).
  - Local `pq-testnet-1-replica` (port `39700`) and `pq-testnet-1-replica-2` (port `39701`) remain on `pq-testnet-1-r1`, and local `/home/postfiat/var/r10-wallet-proxy` remains on Dec 3 `e1bdf889e` (PR `#650` is merged on `public/main` but not yet rolled to that local proxy process).
  - Earlier spec sweep PRs `#639`–`#648` remain isolated on `public/superstructure/manifests` (not on `public/main`).

### Local 4-Validator Production Soak (`scripts/run-prod-soak` on `34c4c63f8`, pre-WAN merge)

- **Result:** `PASS` (`120` blocks finalized, `4` live validators / `8` processes)
- **Block apply latency:** `p50 = 21.37 ms`, `p95 = 27.94 ms` (down from `47.51 ms` / `75.73 ms` pre-fix)
- **Height scaling slope:** `-0.0135 ms/block` (late `20.29 ms` vs early `22.61 ms` — flat `O(1)`)
- **Crash recovery:** `PASS` (`validator-3` killed at `h = 60` → caught up `h = 62` → proposed `h = 63`)

### Merged PRs on `public/main` (`#649`–`#662`)

| PR | Commit | Box | Author → Reviewer | Summary & Key Files |
|---|---|---|---|---|
| **#649** | `0732c72c1` | `wallet` | Gemini → Claude `APPROVE` | Enforce BFT committee size & canonical quorum in `fastPayValidatorContext` (`wallet-web/src/lib/tx-builder.js`; 361/361 tests). |
| **#650** | `9c87f565e` | `wallet-proxy` | Gemini → Codex `APPROVE` | Fix 4-byte `"null"` WS crash & malformed HTTP URL crash; add global/per-IP WS caps, `wallet_subscribe` bounds, fail-closed `TRUST_PROXY`/`TRUST_PROXY_IPS`, and pinned `wallet-edge` backend IP in `docker-compose.wallet-public.yml` (63/63 tests). |
| **#651** | `bf97bbe61` | `dex` | Codex → Claude `APPROVE` | Gate fill-vs-scan cross-budget counting behind `dex_fill_budget_v1` so skipped coprime offers don't burn the 64-cross budget (`crates/execution/src/fees_offer_planning.rs`; 13/13 offer tests; removed direct `itertools`). |
| **#652** | `50dc595b5` | `soak-harness` | Codex → Claude `APPROVE` | Real 4-validator / 8-process cluster soak & `f`-node crash-recovery harness (`scripts/run-prod-soak`, `crates/node/tests/prod_soak_harness.rs`, `benchmarks/prod-soak/{smoke-60,height-200}.json`). |
| **#653** | `842dec9f9` | `orchard` | Claude → Codex `APPROVE` | Cache fixed native Orchard `VerifyingKey` via `OnceLock` (`crates/privacy_orchard/src/verify.rs:cached_orchard_verifying_key`), eliminating ~11.3s/tx CPU DoS. |
| **#654** | `59e7e8891` | `networking` | Claude → Codex `APPROVE` | Fix 1,024 `proposal-requests/` permanent validator brick with RAII guard + active in-flight prune protection + dir-only cap count (`transport_runtime.rs`, `validator_loop.rs`); harden FastPay RPC v2 with per-IP/global `ConnLimiter`, 5s TLS handshake timeout, and spawn-safe `ConnGuard` (`fastpay_rpc_v2.rs`). |
| **#655** | `497cdc981` | `nft` | Codex → Claude `APPROVE` | Behind `escrow_security_v2`, require canonical 96-char SHA3-384 `condition` on create + `escrow_condition_hash` preimage check on finish (keyed on `escrow.created_height` so pre-activation escrows never strand) and reject `block_height >= cancel_after` (`nft_escrow_asset_execution.rs`; 26/26 tests). |
| **#656** | `b87db0a67` | `pfusdc-bridge` | Claude → Codex `APPROVE` | Behind `vault_bridge_deposit_liveness_v1`, allow multi-deposit per Arc block + settled same-epoch blocks, retain bounded `authenticated_rotations` `(height, hash, in, out)` so delayed deposits from `A→B` blocks survive `B→B`, enforce cross-asset `(route, deposit_id)` uniqueness, and allow in-place renewal of expired unclaimed deposits (`pfusdc_tier4_types.rs`, `nav_vault_asset_execution.rs`). |
| **#657** | `9639ff085` | `validator-service` | Claude → Codex (2 cycles) | Memoize 800 KB `genesis_hash` with structural equality (**335 ms → 0.37 ms, 913× speedup**); tighten `CUT_INTERVAL_BLOCKS = 32` / `CUT_SYNC_LAG_BLOCKS = 8`; add `reclaim_unchanged()` checking `GENESIS`/`CURRENT`/tip + WAL `(dev, ino, len, mtime, mtime_nsec)` so read-only sibling opens cause `0` full `Pack::open` reopens (`tx_hashing.rs`, `keyed_ledger/runtime.rs`, `state_engine/src/store.rs`). |
| **#658** | `a79274947` | `pfusdc-bridge` | Codex → Claude `APPROVE` | Add deposit-free Arc header-sync SP1 guest ([`programs/pfusdc-arc-ingress/src/header_sync.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/programs/pfusdc-arc-ingress/src/header_sync.rs), ELF `pfusdc-arc-header-sync`) + L1 cancellation & trustless `ERC20BridgeVaultV2.sol` `refundRejectedDeposit` (`programs/pfusdc-egress/src/arc_refund.rs`, ELF `pfusdc-arc-refund`; Forge 23/23, `pfusdc_proofs` 19/19, `types` 11/11, `execution` 7/7). |
| **#659** | `134378772` | `fastpay` | Codex → Claude `APPROVE` | Behind `fastpay_pruning_v1`, deterministically prune settled/superseded `fastpay_version_fences` (`65,536` halt) and finalized `fastpay_recovery_reveals` (`4,096` halt), with monotonic mint floor + mint-above-live-fence (`max(floor, highest_fenced + 1)`) preventing legacy-ID re-mint fence leaks (`owned_transfer_recovery.rs`, `owned_transfer.rs`; 51/51 `owned_transfer` tests). |
| **#660** | `8a60bb828` | `orchard` | Claude → Codex `APPROVE` | Behind `orchard_deposit_binding_v1`, bind native Orchard deposit funding transfers' signed bytes to output commitments (rejecting standalone transparent execution without fee charge), require `burn.orchard_delivery` on all profiles including `root_account_hash: None`, and strictly gate production/acceptance at `block_height >= activation_height`. |
| **#661** | `34c4c63f8` | `ledger-state` | Claude → Codex (2 cycles) | Guard default-redb 256 MiB state cap across all admission paths (admitting neutral/shrinking txs, splitting jump-over-cap batches in `block_state_work.rs`), and replace whole-process `VmRSS` halting with engine-owned memory accounting + held-checkpoint overlay entry charging + pre-publication host-state budget checks (`state_engine/src/{resources,store}.rs`, `keyed_ledger/runtime.rs`; 60/60 tests). |
| **#662** | `fbbf809df` | `wan-merge` | Antigravity → Codex `APPROVE` | Integrate all 9 live WAN `release/pq-testnet-1-r6` (`29dd457df`) fixes into `public/main`: keep-open sessions, 60s peer vote wait (preserving 10s `TRANSPORT_INBOUND_FRAME_READ_CAP_MS`), re-proposal commitment lookup, saved-TC view resume, and `with_genesis_hash_memo` pointer fast-path backed by structural memoization (`validator_session` 5/5 `--release`, `proposal_request_staging_dirs` 3/3). |

### SuperStructure & Host Hygiene

- **SuperStructure (`superstructure-mvp` `66fae23` & `6897be6`, live on `http://100.89.219.44:8875` & `127.0.0.1:8876`):** Enforced server-side `file:line` non-doc validation in `ss_code_p0.py` (`0` open Code P0s), added `ss_soak.py` + 4-stage `SPEC · CODE · SOAK · LIVE` readiness strip (`4` boxes GREEN on `SOAK` + `LIVE`: `consensus`, `validator-service`, `networking`, `ledger-state`), and calibrated conformance badges (slate `ROADMAP REVIEW` for 0-file unbuilt boxes, amber `SPEC REVIEW` for `material_value_risk`, unreadable `score=0` paywalled sources excluded).
- **Host disk space:** `/` (`/dev/sda1`) recovered from `3.2 GB` to **`191 GB` free (`65%` used)**; `/mnt/HC_Volume_106212907` has **`283 GB` free (`70%` used)**. Reclaimed ~133 GB including 87.8 GB of leaked failed `market_lens_publishing` cron clones. All temporary `fix-*` / `soak-*` / `merge-*` worktrees and `.l1-targets` caches were removed.

## Next decision or action

From the 4-subagent audit of all 85 conformance reports across the 19 `< 60` / `material_value_risk` boxes against `public/main` (`fbbf809df`), roughly 40% were already fixed by today's PRs or stale/paywalled paper URLs. Recommended next actions in priority order:

### Tier A — Immediate `S`-Effort Code & Ops Quick Wins
1. **Consensus v2 atomic view abort + Cobalt full-linkage inequality (`S`):**
   - `crates/ordering_fast/src/consensus_v2.rs:1442` (`require_consensus_v2_monotone_round`): change `highest > round` → `highest >= round` to forbid same-view timeout-then-precommit.
   - `crates/consensus_cobalt/src/trust_graph_governance.rs:754`: add missing `t_S <= n_S - q_S` check alongside `t_S < 2q_S - n_S` and `2t_S < q_S`.
2. **FIPS 203 §7.2 encapsulation-key modulus check (`S`, `pq-privacy`):**
   - `crates/types/src/pq_address.rs:24-42` (`decode`): verify every 12-bit coefficient of `ek[..1536]` is `< 3329` (protects `wallet_wasm::pq_check_address` and `privacy_binius_wallet`), plus add NIST ACVP ML-KEM-1024 KAT CI vectors.
3. **`wallet-proxy` hardening + local rollout (`S`):**
   - Wire PR `#650`'s `resolveWsClientIp` into `fenceStatusSource` (`wallet-proxy/server.js:1651`) & `native-session.js:394,405`; gate `X-Forwarded-Host` in `websocketOriginAllowed` (`server.js:112`) on `TRUSTED_PROXY_IPS`; reject `/api/bridge/local-session` on any `X-Forwarded-*` + deny in `wallet-caddy/Caddyfile.production`; bound `mutationAdmissionByPrincipal` (`server.js:699`); send WS `1001` Close before `terminate()`.
   - Roll local `/home/postfiat/var/r10-wallet-proxy` (`e1bdf889e`) and local replicas (`pq-testnet-1-replica`, `pq-testnet-1-replica-2` on `r1`) to `r7` / `public/main`.
4. **Solana bridge epoch-anchor expiry & fast-finality enforcement (`S`):**
   - Expire `SolanaRouteState::epoch_history` past `MAX_EPOCH_LAG` (`crates/types/src/solana_bridge.rs:171,377-405`) behind governed activation; preserve `fast_finality` (`header[56]`) in `SolanaDepositPublicValues::decode` (`L212-230`).
5. **Wallet WASM signing hygiene (`S`):**
   - Add W24 caller-request binding to `wallet_sign_{asset,escrow}_transaction` (`crates/wallet_wasm/src/lib.rs:472-535`), `Zeroizing<String>` inputs (W10), and FIPS 204 Final KAT golden vectors.
6. **NAVCoin `valuation_unit_scale` + G7 governance activation (`S`):**
   - Replace settlement-dependent `valuation_unit_scale` (`crates/execution/src/nav_vault_asset_execution.rs:151-163`) with explicit canonical decimal scale + reject unknown units (G11), and schedule `navcoin_vault_safety_v1_activation_height` (G7) via governance.
7. **Supply-chain & cron hygiene (`S`):**
   - Enable GitHub branch protection on `main`, add `actions/attest-build-provenance` (SLSA Build L2/L3) + `ubuntu-24.04-arm` replay test to `.github/workflows/release-build.yml`, and patch `/home/postfiat/repos/navstrategies/scripts/publish_market_lens.sh:L60` to clean failed `run_root` clones in its `ERR` trap.
   - Renew `claude` CLI login (`claude auth login`) before 2026-12-13.

### Tier B — Factual Spec & Research Link Refresh (`S`, Zero Consensus Risk)
- Sync specs to code already live on `public/main`: `pfusdc-arc-tier4-spec` (`#656`/`#658`), `solana-bridge` (`slot_epoch`, `ancestry.rs`, `handoff.rs`), `networking-v1.md` (already-shipped ML-KEM-1024 `transport_session.rs` + `#654`), `consensus` box target spec (re-point away from Aug 2026 `cobalt-research-spec.md`), `xrpl-dex-v1-design.md` (`#651`), `wallet-v1.md` (`#542`/`#616`), `wallet-proxy-v1.md` (`#650`), `docs/release-process.md`.
- Replace broken/paywalled SuperStructure research URLs (Zhu '14 MySloan paywall, retired SLSA v1.0, FIPS 204 landing page) and remove mismatched JSON-RPC 2.0 paper from `wallet-proxy`.

### Tier C — Pre-Mainnet Hardening Backlog (`M`–`L`)
- **`navcoin` (`L`):** Enforce R1 (`A·U >= S·F`), `max_mint_atoms`, reconciled global supply/liabilities, and packet TTL across `nav_mint_at_nav` (`nft_escrow_asset_execution.rs:3447`), `b23_facility.rs:60`, and subscribe paths (G6/G12/G13/M1/M2).
- **`pft-token-bridge` (`M`):** Decouple emergency zero-cap freeze from 5-of-6 checkpoint signing quorum (`crates/node/src/governance.rs:36-41`, `execution_actions.rs:3440-3460`).
- **`bridge-core` (`M`):** Extend deterministic Docker SP1 CI (`arc-proof-identities.yml`) to `pfusdc-eth-mainnet-ingress`, `pfusdc-sol-mainnet-ingress`, and clean-main `pfusdc-egress`, rotating pinned `program_vkeys`.
- **`networking` + `mempool-and-ordering` (`M`):** Extend ML-KEM-1024 `transport_session.rs` to all validator schemas & close `session.is_none()` plaintext fallback (`transport_runtime.rs:2268,2478`); cap `commit.prior_qcs <= 1` (`consensus_v2.rs:1260`); unbounded Pacemaker (`validator_loop.rs:47`); `NetworkTopology::validate` + peer scoring/mcache.
- **`wallet` + `wallet-proxy` (`M`):** WASM Argon2id (`m=64MiB,t=3,p=4`) unified web/ext vault v2 w/ AAD; split `operator` vs `native-session` auth scopes in `wallet-proxy/server.js:323-370`.
- **`dex` + `pq-privacy` (`M`–`L`):** Conservative integer partial-fill rounding replacing `gcd_u64` (`fees_offer_planning.rs:1203`); constant-time SWAR `kmul16` (`tools/pft-binius-shielded-pq/rust-prover/src/field.rs:182-211`); Path C Brakedown-RS before mainnet capital.

## References

- [Current State](../status/chain-state-current.md) and [Network Status](../status/network-status.md)
- Merged PRs on `postfiatorg/postfiatl1v2`: `#649` (`0732c72c1`), `#650` (`9c87f565e`), `#651` (`bf97bbe61`), `#652` (`50dc595b5`), `#653` (`842dec9f9`), `#654` (`59e7e8891`), `#655` (`497cdc981`), `#656` (`b87db0a67`), `#657` (`9639ff085`), `#658` (`a79274947`), `#659` (`134378772`), `#660` (`8a60bb828`), `#661` (`34c4c63f8`), `#662` (`fbbf809df`)
- Production soak harness: `scripts/run-prod-soak`, `crates/node/tests/prod_soak_harness.rs`, `benchmarks/prod-soak/`
- Live WAN release directory (host): `/home/postfiat/var/pq-testnet-1-r7/`
- SuperStructure updates: `superstructure-mvp` commits `66fae23` & `6897be6` (`http://100.89.219.44:8875`)
