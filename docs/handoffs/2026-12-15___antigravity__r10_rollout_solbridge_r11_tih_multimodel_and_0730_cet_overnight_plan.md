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

## 6. 07:30 CET (06:30 UTC) Morning Delta

**Freeze — `2026-12-15 05:45 UTC` / `06:45 CET`.** **`r11` is live.** Both Solana re-anchors landed. The relay matches finalized epoch **`1115`**. SuperStructure went from **`5/27 → 12/27` `LIVE`**, short of the `15+/27` target. The two council receipts confirm the route updates. We did not run a live USDC deposit or withdrawal.

### A. What Merged on `public/main`

**HEAD `95e4ca6066e778f879a30d51b3b551742c8d67de`.** All eight PRs went in on **`100%` green CI**. Counts exclude skipped jobs. We deployed the signed Testnet-1 build of **`#754`**. The four later merges are outside that build.

| PR | Merge | Green CI | What shipped |
|---|---|---:|---|
| `#750` | `f3a371243` | `21/21` | Mainnet-only governed `ranked_keys_hex` witness, Lean `registered_anchor_authenticated` and `--finality-signer-socket` for `transport-peer-certified-batch-round`. |
| `#751` | `13a1affac` | `18/18` | Refreshed the `pft-lane-export` SP1 guest identity after two independent runs reproduced the same ELF and vkey. |
| `#752` | `63184dc80` | `18/18` | Added this Dec 15 handoff and its `docs/handoffs/index.md` entry. |
| **`#754`** | **`4a05d74e6`** | `21/21` | Restored the exact block `6,506` rejection text for replay — `missing governed Solana limits and BLS proofs of possession`. |
| `#753` · Track 2 | `ca6173ae4` | `18/18` | [Cobalt BFT & admission quotas](../status/cobalt-bft-fault-tolerance-20261215.md) in `crates/node/src/tests/cobalt_fault_tolerance.rs` + companion suites (`199` distinct tests passed). Added the builder-only Orchard fee preflight in `crates/node/src/shielded_batch_actions.rs`. |
| `#755` · Track 3 | `6548f9bbe` | `21/21` | Reconciled the five specs in Section 6C + [release qualification](../release-qualification.md). Preserved all `22` original academic appendix URLs and `94/94` Lean pins. Added `scripts/check-wallet-spec-symbols` to CI. |
| `#756` · Track 1B | `23b8e39a4` | `18/18` | Added `benchmarks/fee-sizing/run`, `benchmarks/fee-sizing/baseline-20261215.jsonl` and the [release-build measurements](../status/empirical-fee-sizing-and-soak-20261215.md) across `14` transaction families. |
| `#758` | `95e4ca606` | `21/21` | Proved three new Solana safety-gate theorems in `formal/lean/bridge-finality` and two height-dependent timeout-QC theorems in `formal/lean/consensus-v2`. **`0` `sorry`, `0` custom axioms.** |

### B. Live Testnet-1 — `pq-testnet-1-r11` & Two Solana Mainnet Re-Anchors

- **Why we moved past `v0.6.2-testnet1`.** Replay reached the same rejection at `6,506` but changed the message in the persisted receipt. We held the roll until `#754` reproduced the original receipt.
- **Signed `v0.6.3-testnet1`** (`4a05d74e6`, SLSA `release-build` run `49451131558`, `14/14` green). The admitted `postfiat-node-testnet1-linux-x86_64` SHA-256 was `fc1225a317f2dd68be68d05ce4f900ec427fa3c755a7645abf6dba5d7796cefc`. Pre-roll `verify-blocks` replayed **`7,007/7,007` live blocks**, including `6,506`, with an exact `tip_hash` and `state_root` match.
- **Zero downtime, `validator-0` → `validator-5`.** Started `03:42:11Z`, converged `03:52:35Z` and confirmed all six at height `7,015` by `03:52:38Z` (**`10m27s`**). Both local read replicas followed. The `05:42:59Z` live probe found **`6/6` validators at `7,119` with `0` blocks of skew** and **`2/2` replicas** (`:39700`, `:39701`) at `0` blocks of lag. All eight agreed on the state root. See [Current State](../status/chain-state-current.md) for subsequent operating updates.

Both council batches supplied **`642` keys** in `ranked_keys_hex` and kept the same mint limits — `500,000,000` cumulative atoms / `100,000,000` rolling atoms / `1,440` blocks. The explorer returned the following receipts.

| `solana-mainnet-usdc-v1` | Epoch `1114` | Epoch `1115` |
|---|---|---|
| Testnet-1 block / votes | `7,020` · `6/6` | `7,072` · `6/6` |
| `route_epoch` / `GOV_NONCE` | `3` / `9` | `4` / `10` |
| `anchor_slot` / `certified_bank_slot` | `481248000` / `481512323` | `481680000` / `481680785` |
| `validator_set_hash` | `ff75af7c215357d59d5ec3123b3330215eab1233b800e12f8ca36d227a5950ac` | `f750238f3d692cdabdba3d2e11db179b49ae39192e0ec8dbfc6732af6e662bd3` |
| `known_key_table_hash` | `36927772c22861c543caa8f94ef0ae88648cf2b4b8370a643c2dc584389cb09e` | `a9503ff451c959b238744cc4b6c798128e2f5793460370d0cb4db6ea074bc64f` |
| `profile_hash` | `a86a36315b6e510be1d5b780846997901e10370b76016da813a2246c76b24667a34472bf4e6e437c87f82e69cd162f36` | `0ecf61c4a777d1bfeef026557c9312c985fb0e32bea1537f9868a811f3d2958e242df5b388793ea3740f22a104732a3a` |
| On-chain result | **`accepted=True`** | **`accepted=True`** |

Solana rolled to `1115` at `04:47 UTC`. The new certified bank was from `04:50 UTC`. The first explorer check failed, but the certified round and the subsequent block `7,072` read-back both show acceptance. Updated `pft-sol-testnet-1-relay.service` and verified **`[PASS] solana-bridge`** against finalized epoch `1115`. That leaves `~48h` to the next rollover. **Next council `GOV_NONCE=11`.**

### C. SuperStructure → Hive Governance Evidence Packet

- **`superstructure-mvp` HEAD `ed941c9`.** Track 4 (`a587fb1`) exports JSON + Markdown from the same records at `/api/governance-packet` with zero hardcoded scores. Track 1A (`003427e`) expanded the live probes. `df5088c` added companion-spec `CODE` checks and a bounded retry on explorer `404`. `ed941c9` refreshed the last five manifests against `95e4ca606`.
- **Founder packet** at the full `public/main` HEAD in Section 6A, `generated_at=2026-12-15T05:43:05.016769Z`. Recomputed `content_sha256=cc3cde658eac3f149d149767733bb794b9fb7304f19d8deb958850c910f03e2f`. The export is ready for Hive. We have no Hive import receipt.

**`0/108` RED** across `CODE`, `FORMAL`, `TIH` and `LIT`. Of the `27` boxes, `8` have a `FORMAL` score. The other `19` are unscored there.

| Surface | Founder packet at freeze |
|---|---|
| **`CODE`** | **`27/27` GREEN** · `0` amber · `0` red · `0` open code P0s. |
| **`FORMAL`** | **`8/8` boxes · `6/6` Lean 4 packages GREEN** · `100.0 VERIFIED · ORACLE` · `verified_at_head=True`. The `main` `lean-models` run `49471438695` passed `4/4`, including `PFSH02` Gate 9. |
| **`TIH`** | **`27/27` current** · `19` green · `8` amber · `0` red · `0` stale. Fable + Neon, `3` runs per model on `25` specs (`6` total per spec). `fastpay` and `fastswap` each show `12` runs across the two models. Map green starts at `80`. The spec lock gate remains `86`. |
| **`LIT`** | **`27/27` current** · `27` amber · `0` red · `0` critical breaches. Refreshed `18/18` papers across the five specs below + `solana-bridge`. The lowest three remain `consensus` (`64`), `orchard` (`65`) and `fastswap` (`66`). |
| **`LIVE`** | **`12/27` PASS** — `consensus`, `validator-service`, `networking`, `ledger-state`, `execution-and-state`, `mempool-and-ordering`, `signatures`, `navcoin`, `bridge-core`, `wallet-proxy`, `fastpay` and `solana-bridge`. The separate `orchard` integration check passed for `orchard_delivery` wiring. It stays `REPO ONLY`. |
| **`SOAK`** | **`4` recorded** — `consensus`, `validator-service`, `networking` and `ledger-state` share the Dec 10 `120`-block observation. No fresh `r11` soak in the packet. |

**Bottom five — archived multi-model means.** The earlier `62.0` for `shielded-funding` was a single Fable run. The comparable baseline is Section 2E.

| Spec | `TIH` at `01:15 UTC` | `TIH` at freeze | `LIT` at freeze |
|---|---:|---:|---:|
| `shielded-funding` | `71.0` | **`79.8`** | `67` |
| `nft` | `73.7` | **`79.2`** | `70` |
| `release-and-ops` | `75.3` | **`79.2`** | `76` |
| `mempool-and-ordering` | `77.3` | **`82.0`** | `68` |
| `wallet` | `77.5` | **`80.2`** | `76` |

**OpenRouter fell below the `$80` reserve.** The `05:46 UTC` account read-back showed **`$67.36` remaining** (`$44,964.64` used / `$45,032.00` total). Hold further scoring until the reserve is restored.

### D. Empirical Fee Sizing & Isolated Cobalt Results

**Track 1B — [local release build](../status/empirical-fee-sizing-and-soak-20261215.md).** Each of `14` families ran `3` warm-ups + `40` timed successes (**`560` observations**). Times cover verification + application on one machine. Payload excludes the block envelope. State Δ measures serialized growth. WAN confirmation latency, CPU time and on-disk growth remain unmeasured here.

| Family | Payload (B) | State Δ (B) | `p50` / `p95` (ms) | Floor (atoms) | Work vs. ML-DSA-65 |
|---|---:|---:|---:|---:|---:|
| Transparent · ML-DSA-65 | `11,022` | `-1` | `0.217` / `0.240` | `22` | `1.00×` |
| Transparent · everyday ML-DSA-87 | `14,986` | `+48` | `0.294` / `0.324` | `30` | `1.35×` |
| Transparent · root payment | `69,684` | `+17` | `1.734` / `1.771` | `266` | `7.99×` |
| FastPay v3 · certificate | `48,577` | `+49,436` | `1.486` / `1.578` | `35` | `6.85×` |
| FastPay v3 · unwrap | `44,696` | `+41,600` | `1.333` / `1.358` | `28` | `6.14×` |
| FastSwap · certified settlement | `183,049` | `+9,405` | `19.541` / `23.173` | `2` | `90.04×` |
| NAVCoin · reserve submission | `14,801` | `+4,965` | `325.363` / `328.150` | `37` | `1,499.19×` |
| NAVCoin · mint at NAV | `11,465` | `+3,901` | `0.654` / `0.710` | `23` | `3.01×` |
| Orchard · native action | `18,929` | `+4,010` | `19.866` / `33.455` | `0` | `91.54×` |
| AssetOrchard · swap v5 | `20,999` | `+4,063` | `77.690` / `95.089` | `0` | `357.97×` |
| AssetOrchard · private egress v3 | `16,488` | `+67` | `77.478` / `82.943` | `0` | `357.00×` |
| NFT · mint | `11,264` | `+892` | `0.243` / `0.287` | `32` | `1.12×` |
| NFT · atomic `nft_offer` acceptance | `11,205` | `-207` | `0.264` / `0.421` | `22` | `1.22×` |
| Governance · signed amendment batch | `22,538` | `+23,160` | `1.478` / `3.118` | `0` | `6.81×` |

**Price NAVCoin reserve verification separately from minting.** The reserve took `1,499.19×` the baseline work at a `37`-atom floor. The mint took `3.01×` at `23` atoms. FastSwap carried the largest payload at a `2`-atom floor. The FastPay certificate added the most state. All three measured Orchard paths accepted zero fees. Native Orchard used a zero-balance bundle. Deposits and positive exits still use the resource schedule.

**Track 2 — [all six local Cobalt scenarios passed](../status/cobalt-bft-fault-tolerance-20261215.md).** Temporary stores and in-memory requests only. No fault injection on live Testnet-1.

- **Safety & recovery.** Two `5/6` quorums overlap by at least `4` validators and two `17/25` quorums by at least `9`, above fault budgets of `1` and `8`. Five validators certified the original batch after equivocation. With a silent leader, `3/4` formed a timeout certificate in view `0` and precommitted in view `1`. A rejoining validator matched height, tip and state root through three blocks and signed at height `4`.
- **Admission.** JSON overflow consumed at most `2` extra bytes. The Orchard meter admitted `128` units and rejected the extra bundle before decoding. Native and atomic builders now check the fee before Halo2 verification. Execution retains its balance and state-dependent fee checks. PQ rejected a fifth proof and a fee one unit below the floor. Invalid governance and bridge requests left the affected state unchanged.

### E. Still Open for Alex & Domagoj at `07:30 CET`

1. **Run the user flows inside Task Node.** The wallet app returned `404` on this host. `wallet-proxy` passed. Serve the app on Domagoj's machine and follow a task reward through FastPay send/unwrap. Compare balances and receipts, then check NAVCoin and NFT. Wallet UX, FastSwap settlement and the Orchard transfer still need live evidence. Keep the remaining `REPO ONLY` and `SPEC ONLY` boxes out of the live count.
2. **Close the USDC round trip.** The `pfusdc-bridge` withdrawal service wasn't deployed on this host. Its endpoint gave no response. Decide where to run it and verify the active route. Check a live Solana USDC deposit and withdrawal against both chains. Neither leg ran overnight. Assign the next epoch watch and recheck the council nonce before signing.
3. **Decide what gates the 25-validator payment run.** We stayed at six. Review multi-region recovery and agree on the live load, confirmation latency and block-growth measurements needed before expansion. The local harness measured neither WAN recovery time nor a live roster change.
4. **Review fees in Hive.** Import the packet and check its digest. Use the median ratios as starting weights, `p95` for block budgets and separate rates for payload bytes and positive retained state. Agree on deterministic fee inputs and an activation height before proposing a schedule. **No consensus fee amendment was submitted.**
