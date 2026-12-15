# Post Fiat L1 & SuperStructure — Engineering Handoff (Dec 15, 2026) & Overnight Execution Plan (07:30 CET Cutoff)

- **Written:** `2026-12-15 01:15 UTC` (`02:15 CET` Croatia time)
- **Hard Overnight Cutoff:** **`2026-12-15 06:30 UTC` (`07:30 AM CET` Croatia time)** — `~5h 15m` execution window
- **Authors:** Antigravity (Neon coordinator) + Astra 6.3 engineering workers
- **Audience:** Alex (`goodalexander`) & Domagoj (`DRavlic`)
- **Live chain tip at writing:** `postfiat-testnet-1` on **`pq-testnet-1-r10`** (`v0.6.0-testnet1`, rev `9c0d54e30`) — `6/6` validators + `2/2` read replicas healthy in lockstep at `6,807+` (read-only check at `01:15 UTC` reached **`6,870`**).
- **Public main HEAD at writing:** `13a1affac` (tag `v0.6.2-testnet1`, SLSA `release-build` run `49434597530` **IN PROGRESS**)

---

## 1. Executive Summary (As of `01:15 UTC` / `02:15 CET`)

**`r10` is live.** The signed release passed replay and all six validators moved over one at a time without stopping the chain. Both read replicas caught up. The Solana prover now handles a real Mainnet block on the existing L40S, but the council's epoch `1114` update failed at block `6,506`. The relay is healthy on **epoch `1111`**. The fix is on `public/main` and still needs the `r11` rollout.

**SuperStructure now has two independent TIH scores behind every spec.** All `27/27` boxes have archived Fable + Neon runs, and every card agrees with its detail panel. The biggest gap is what we can actually show running on the network — only **`5/27`** boxes have current `LIVE` coverage.

**By `07:30 CET`** the first priority is to verify `r11` and get the epoch `1114` anchor accepted on-chain. Then run the features, measure what each one costs, and take the fee numbers, isolated Cobalt test results, updated scores and Hive evidence packet into the morning sync. Section 6 will record what actually shipped.

---

## 2. Everything Completed Today (`2026-12-14 00:00 UTC` → `2026-12-15 01:15 UTC`)

### A. Overnight Wave D Polish Train & Dec 14 Morning Delta

- **Wave C + Wave D (`#740`, `4c467cf3f` → `#742`, `d9b38c6ca`):** Landed signed PFNET admission, the 8-spec `TIH`/`LIT` uplift and the sixth Rust↔Lean differential oracle (`PFSH02`). **All 6 Lean models + 6 oracles green.** Synchronized the crash-recovery test with post-commit pruning, moved compact Prepare QC timing out of consensus sources and added `ops/testnet-1/r10-rollout-runbook.md`.
- **`#741` (`554b253c3`):** Published the [Dec 14 handoff & 07:00 CET Morning Delta](2026-12-14___antigravity__three_day_l1_hardening_superstructure_4pillar_and_0700_cet_overnight_plan.md), including the [5,484-block rehearsal](../evidence/pq-testnet-1-r10-replay-rehearsal-20261214.md) and [local performance baseline](../evidence/post-wave-c-benchmark-baseline-20261214.md). The signed binary got a fresh replay before the live roll below.

### B. Signed SLSA Release Pipeline & Domagoj's Validation PRs

- **`#744` (`ed4de2b4b`):** Added reproducible candidate + rebuild jobs for `postfiat-node-testnet1-linux-x86_64` (`--features new-devnet-accounts`), checksum comparison, SLSA attestation and `--variant testnet1` verification. Enabled GitHub tag protection ruleset `29491077` (`Protect release tags (v*)`) on `postfiatorg/postfiatl1v2`.
- **`#746` (`9c0d54e30`):** Fixed the pfETH exit receipt mismatch at height `959`. The cutover preserves pre-funding history only on the pinned devnet-2 genesis through height `2,259`. **`2,259/2,259` archived blocks replayed cleanly.**
- **Domagoj's `#745` (`95099fcc2`):** Kept crash-restart test ports below the ephemeral range so an outgoing connection can't take a restarting validator's port.
- **[Domagoj's validation handoff](2026-12-14___dravlic__r10_roll_answer_crash_test_port_repair_and_wallet_check.md) (`#747`, `8e02d5389` → `#748`, `580c788ba` → `#749`, `6c3f49599`):** Mixed `r9/r10` payments, a forced `tc-v3` timeout certificate and a six-machine multi-region roll gave the go-ahead for a single rolling window. Once a `tc-v3` block finalized, `r9` failed to reopen that history on the six-machine test. Existing wallet addresses survived `#740` (`17/17` web/extension cases + `4/4` Option D cases). The new 24-word derivation intentionally gives a different address.

### C. Live Zero-Downtime Upgrade of `postfiat-testnet-1` to `pq-testnet-1-r10` (`v0.6.0-testnet1`)

- **SLSA `release-build` run `49325193300` — `14/14` green.** The rollout notes recorded `28m30s` for the build. GitHub recorded `28m56s` end to end. The admitted `postfiat-node-testnet1-linux-x86_64` SHA-256 was `2684bd2cae517bec4fad1035ad8cf674be1625875466bced9f97df0cf3642088`.
- **Replay before rollout:** The admitted bytes replayed **`6,445/6,445` live blocks in `97s`** with an exact `state_root` and tip match.
- **`validator-0` → `validator-5`:** Started `17:48:09Z`, reached final convergence `17:56:14Z` and completed the fleet read-back `17:56:18Z` (**`8m09s`** including verification). All six agreed after every move, at heights `6,449` through `6,454` respectively.
- **Preserved** `topology.json` byte-for-byte, `--max-view-timeout-ms 300000` and the v2 session and signer-deadline drop-ins. Both read replicas upgraded cleanly.

### D. Solana Bridge (`solana-mainnet-usdc-v1`) — Warm L40S Prover, Epoch `1114` Capture & `r11` Fix

- **Warm prover:** Put the idle `48 GiB` L40S on the Solana observer/prover host to work for **`$0/hr` extra infrastructure cost**. Deployed `host-live-cuda`, the exact Testnet-1 Option D ELFs (`DEPOSIT_VKEY` `0x0008c4d8abed7c608aec72b44bd29c6aceac9ea850619af9c68b55e3e21aef27`), SP1 `v6.1.0` Groth16 circuits, CUDA runtime and `sp1-gpu-server 6.10.0`.
- **End-to-end proof:** A real `18.7 MiB` Solana Mainnet block produced a `356`-byte Groth16 proof in `~268s` warm (`proof_verified: true`, `public_values_match: true`). The relay went from `503` to **`HTTP 200 HEALTHY`**.
- **Finalized epoch `1114`:** Captured and cross-verified the following anchor against the certified bank.

| Epoch `1114` field | Verified value |
|---|---|
| Certified bank slot / `anchor_slot` | `481512323` / `481248000` |
| Ranked validators / `total_stake` | `642` / `414180490568244030` |
| `validator_set_hash` | `ff75af7c215357d59d5ec3123b3330215eab1233b800e12f8ca36d227a5950ac` |
| `known_key_table_hash` | `36927772c22861c543caa8f94ef0ae88648cf2b4b8370a643c2dc584389cb09e` |

- **Live governance rejection at block `6,506`:** `GOV_NONCE=8` was consumed. Solana's Vote program checks the proof of possession (PoP) at registration. `VoteStateV4` stores the compressed `48`-byte BLS public key and omits the `96`-byte PoP that `r10` expected. Restored the relay to the last accepted epoch, **`1111`**.
- **`#750` (`f3a371243`, `21/21` green CI):** Added a Mainnet-only governed `ranked_keys_hex` witness in `crates/execution/src/solana_bridge.rs`. Governance authenticates registered keys and epoch stakes. Each `56`-byte row carries a subgroup-valid, non-identity `48`-byte G1 key + `8`-byte little-endian stake. The ranks must cover the full stake denominator and open both hashes above. Explicit PoPs remain mandatory off Mainnet and are always verified when supplied. The cumulative and rolling mint caps and block window still apply.
    - **Formal:** Added `registered_anchor_authenticated` in `BridgeFinality/GovernedIngress.lean`, matched `147` differential oracle transitions and checked `94/94` source pins.
    - **Operations:** Added `--finality-signer-socket` to `transport-peer-certified-batch-round`, tested `ops/sol-live/profile.py` against Rust and raised the `prove.py` socket timeout to `600s`.
- **`#751` (`13a1affac`, `18/18` green CI):** After the `v0.6.1-testnet1` guest identity check failed, two clean `pft-lane-export` SP1 builds (`49413998034` + `49420316130`) reproduced the same ELF (`895b4a6c9f…`) and vkey (`0x000c3c40…`). Refreshed `programs/pft-lane-export/program-info.json` (`verifier_pins=0`).
- **Cut protected tag `v0.6.2-testnet1`:** SLSA run `49434597530` was **IN PROGRESS**. The initial `6/8` green jobs grew to `7/8` by `01:15 UTC`, including all six candidate/rebuild jobs. **`r11` still awaits release verification and live replay.**

### E. SuperStructure UX, Multi-Model TIH Architecture & Full `27/27` Backfill

- **`superstructure-mvp` (`ee1ee39`, `28f21a4`, `fa2b460`):** Made `CODE` freshness depend on changes to the paths each check covers, captured the Dec 14 stand-up and refreshed the 9 affected `CODE` boxes.
- **Home → Full Map (`9bbbf6c`):** Removed the duplicate product accordions and Collapse/Expand buttons on Home. Clicking a product now opens Full Map with that product expanded. Clicking its `TIH` score opens the explanation drawer. `/api/tih-detail` reads `worst_thing`, `one_best_next_edit`, `best_thing` and per-run reasoning from durable `harness.sqlite3` archives. The new runner archives 3 runs per model.
- **One score everywhere (`544a7d8`):** Map cards, sidebar, bottom band, detail panel and background rescorer now use the same archive-first `_tih_resolve()`. It weights the two model means equally and invalidates cached results when SQLite's write-ahead log changes. **`280` pytest tests + `188` subtests + `170` unittest tests passed.** Live Chromium showed **`0/27` card-vs-panel mismatches**, even mid-backfill.
- **PostFiatL1v2 backfill:** **`27/27` complete** at `3 runs × 2 models` (Fable + Neon), **`0/27` RED** (`< 60`), **`0/27` mismatches**. The five lowest and highest archived means were:

| Lowest 5 | `TIH` | Highest 5 | `TIH` |
|---|---:|---|---:|
| `shielded-funding` | `71.0` | `dex` | `84.5` |
| `nft` | `73.7` | `pq-privacy` | `84.5` |
| `release-and-ops` | `75.3` | `identity` | `83.7` |
| `mempool-and-ordering` | `77.3` | `solana-bridge` | `83.0` |
| `wallet` | `77.5` | `message-protocol` | `82.8` |

### F. Dec 14 Stand-Up Alignment (Alexander Good + Domagoj Ravlić)

- **Run each feature before pricing it.** Measure latency, block growth and CPU under sustained load, then use those costs to size fees. Test Cobalt's behavior with faulty validators in isolation before moving to 25 validators.
- **Make governance decisions replayable.** Export the SuperStructure evidence behind each decision to Hive Task Node. Record the cost of reproducing the inference independently so the community can compare operator-funded runs, bring-your-own-compute replay and rewards for external verification.

---

## 3. Current System Snapshot (`2026-12-15 01:15 UTC` / `02:15 CET`)

| Surface | Current Ref / State | Status |
|---|---|---|
| **Live Testnet-1** | `pq-testnet-1-r10` · `9c0d54e30` · height `6,870` | **`6/6` validators + `2/2` replicas converged** in the `01:15 UTC` read-only probe. All eight reported the same state-root prefix. |
| **`public/main` / SLSA** | `13a1affac` · `v0.6.2-testnet1` · run `49434597530` | **IN PROGRESS** — `#750` + `#751` merged, `r11` pending deployment. |
| **Solana Bridge** | Warm L40S prover · relay `200 HEALTHY` · epoch `1111` | **`1114` pending** with `~8h` left in the epoch. Next council `GOV_NONCE=9`. |
| **SuperStructure** | `544a7d8` · **`0/108` RED** across `CODE`, `FORMAL`, `TIH` and `LIT` | `27/27` `CODE` GREEN · `27/27` multi-model `TIH` · `6/6` Lean packages `100.0 VERIFIED`. **`LIVE` presence only `5/27` — the main gap.** |

This is the `01:15 UTC` snapshot. See [Current State](../status/chain-state-current.md) and [Network Status](../status/network-status.md) for subsequent operating updates.

---

## 4. Overnight Execution Plan (`2026-12-15 01:15 UTC` → `06:30 UTC` / `07:30 AM CET` Cutoff)

### Hard Operating Rules

- **Astra 6.3** does `100%` of code, spec and Lean edits. **Neon** reviews, manages PRs, tags and rollouts, and verifies the live result.
- **ZERO hardcoding.** Derive scores, statuses and packet contents from the underlying evidence. Merge only on **`100%` green CI** (`0` failed, `0` pending).
- **No adversarial testing on live Testnet-1.** All fault and abuse cases stay in isolated local harnesses. Live measurements use ordinary feature flows.
- **OpenRouter reserve ≥ `$80`.** Check remaining credit before each scoring batch and defer any batch that would cross the floor.

### Phase 0 (`01:15 – 02:05 UTC` / `02:15 – 03:05 CET`) — Roll `r11` & Re-Anchor Solana Epoch `1114`

1. Wait for `49434597530` to finish green. Verify the Testnet-1 artifact, checksums and SLSA provenance against `v0.6.2-testnet1`. Stage those exact bytes and replay a fresh read-only snapshot through its tip. **Hold the roll on any tip or `state_root` mismatch.**
2. Roll `pq-testnet-1-r11` without downtime, one validator at a time. Preserve the `r10` topology, timeout and signer settings. Require **`6/6` on the same new block** after every move, then update both replicas and verify all eight on the new revision.
3. Recheck the epoch, council nonce and both commitments from Section 2D. Submit the epoch `1114` re-anchor with `route_epoch=3`, `GOV_NONCE=9`, `ranked_keys_hex` and governed mint limits of `500,000,000` cumulative atoms / `100,000,000` rolling atoms / `1,440` blocks.
4. Verify **`accepted=true`** on the explorer before switching the relay to `1114`. Read the route back, refresh the SuperStructure dashboard and require **`[PASS] solana-bridge`**. If rejected, keep the last accepted relay configuration and check the consumed nonce before any further decision.

### Track 1 (`02:05 – 04:30 UTC` / `03:05 – 05:30 CET`) — Priority #1: Live Feature Execution, Quantitative Soak & Fee Sizing on `r11`

- **Payments & exchange:** Run FastPay send/unwrap, FastSwap and wallet-proxy flows. Check the receipt and resulting balance from the wallet.
- **Assets & proofs:** Exercise NAVCoin mint/proof, Solana USDC bridge readiness and deposit verification, Orchard shielded note/swap and NFT mint. Record any missing activation, funding or prover dependency against the affected feature.
- **Governance:** Run the Cobalt amendment simulation and label it separately. Keep simulations, readiness probes and completed live transactions distinct in the results.
- **Fee table:** For each operation, record release, sample count, successes/failures, elapsed soak time, `p50/p95` confirmation latency, added block bytes and CPU time per operation. Compare the measured cost with the current fee and recommend a fee schedule with the assumptions visible.
- **SuperStructure target:** Move `LIVE` presence from **`5/27 → 15+/27`** with fresh evidence. Record sustained runs under `SOAK` separately. Leave blocked or unmeasured boxes visible.

### Track 2 (`02:05 – 04:30 UTC` / `03:05 – 05:30 CET`) — Parallel, Isolated Local Cobalt Bad-Actor Validator & DoS Review

- **Local harness only.** Review safety and progress under equivocation, view-timeout stalls and validator drop/rejoin churn. Cover resource limits for oversized JSON and proofs, non-atomic Orchard/PQ verification work and malformed governance or bridge traffic.
- Write up the observed finality, recovery time, CPU accounting and quota enforcement for each case. Separate confirmed failures from untested cases. Astra 6.3 owns corrective PRs and regression coverage for confirmed liveness, fee or quota gaps before the 25-validator rollout.

### Track 3 (`02:05 – 05:15 UTC` / `03:05 – 06:15 CET`) — Parallel Astra 6.3 Spec & Code Uplift

1. **`shielded-funding` (`71.0`):** Integrate late Approved-set witnesses into `F4–F6`, reconcile the `HIP-3` and `F8` destinations and specify the fallback for stuck funds.
2. **Next four `TIH` boxes:** Work from the archived critiques for `nft` (`73.7`), `release-and-ops` (`75.3`), `mempool-and-ordering` (`77.3`) and `wallet` (`77.5`). Check each proposed change against the implementation and its tests.
3. **Lowest `LIT` boxes:** Revisit the cited papers for `consensus` (`64`), `orchard` (`65`) and `fastswap` (`66`). Recheck the affected source and Lean references. Run the full **`3 runs × 2 models`** TIH gate on revised specs and report before/after scores against their actual revisions.

### Track 4 (`04:30 – 05:45 UTC` / `05:30 – 06:45 CET`) — SuperStructure → Hive Task Node Governance Evidence Packet

- Export one deterministic readiness snapshot as **JSON + Markdown**. Include the measured release, source revisions, observation times, `TIH`/`LIT`/`CODE`/`FORMAL`/`LIVE`/`SOAK`, open risks and missing or stale evidence for each component.
- Generate both views from the same records with zero hardcoding. Unit-test stable ordering, repeatable output on identical inputs, JSON↔Markdown agreement and honest handling of absent results.

### Phase 5 (`05:45 – 06:30 UTC` / `06:45 – 07:30 CET`) — Freeze & Morning Delta

- **`05:45 UTC` hard freeze:** Stop new feature merges. Record unfinished branches, pending checks, blockers and owners. Recheck the live fleet, bridge receipt, relay and dashboard.
- **By `06:30 UTC`:** Append Section 6 with exact shipped PRs and SHAs, live release and height, epoch and nonce outcome, updated `LIVE`/`SOAK` coverage and `TIH`/`LIT` scores, the fee-sizing table, isolated Cobalt findings and the Hive packet status. Leave a clean working tree and list the remaining decisions for Domagoj.

---

## 5. Handoff Notes & Morning Asks for Domagoj (`07:30 AM CET` Croatia Sync)

1. **Verify `r11` readiness.** Compare the admitted release, replay and multi-region convergence records. List what still has to pass before the 25-validator payment run.
2. **Review the fee numbers and Cobalt results together.** Flag Track 1 operations whose fees understate CPU or block growth. Decide which Track 2 findings block expansion and which need more measurement.
3. **Confirm the SuperStructure rollout to your machine.** Agree on the setup and the first browser flows inside Task Node. Start with a task reward and FastPay send/unwrap, then check Solana USDC, NAVCoin and NFT receipts against what the user sees.

---

## 6. 07:30 CET (06:30 UTC) Morning Delta (To be appended at cutoff)
