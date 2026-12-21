# Weekend r15 rollout, Solana USDC bridge, NAV coins, and overnight likely WIP

- **Operator:** Alex Good (`goodalexander`)
- **Date:** 2026-12-21 UTC

## BLUF

Over 18–21 December 2026, `postfiat-testnet-1` recovered from the FastPay rollback halt (`#824`), completed the interrupted 16 December re-bootstrap, rolled all six validators through `r14` (`#831`) and `r15` (`#835`), proved two-way Solana mainnet USDC bridging through Task Node production (`v943`), finalized initial B24 and BMNRC NAV readings, and published the rehearsed NAV coin launch guide (`#837`). This handoff is pushed **before** overnight agent execution starts so reviewers have a clean pre-WIP baseline of what is live, what remains unverified (notably privacy/private swaps and live NFT minting), and which overnight tracks (`A–I`) are queued as likely WIP.

## Current state

- **Last observed fleet state (2026-12-21 01:31 UTC):** `postfiat-testnet-1` moving at height `4,376`, `6/6` validators answering, `1` distinct state root.
- **Deployed binary & source lineage:**
  - Six validators on release **r15** (source lineage equivalent to `main` commit `d288ff67`; public `main` HEAD is `9636b309e` after `#837`).
  - Two read replicas are running local `activity-v7` builds at revision `9636b309` with the account history index enabled (carrying unmerged PR `#838`, ahead of validator release `r15`).
  - Task Node production: Fly release **v943** (`tasknode` `#571–#574`, `#576`).
- **Four core surfaces (epistemic status):**
  1. **Basic transactions — Working (observed):** height `4,376`, six validators, one state root.
  2. **FastPay — Working (observed):** two rewards paid via FastPay on 20 Dec and confirmed on validator state; reward-queue starvation fixed in `tasknode #574` (answer-to-reward improved from ~32 min to ~20s across two test tasks).
  3. **NAV coins — Finalized readings (mixed verification):** B24 finalized reading reported (block `3,995`; first reading blocks `2,505–2,506`, reserves `$423,583.91`); BMNRC service log at `01:25 UTC` reported `"already finalized for 2026-12-21"` (seen in service log, not yet verified directly from chain state). Launch guide merged in `docs/guides/launch-a-nav-coin.md` (`#837`).
  4. **Solana USDC bridge — Working both ways (observed):** founder's live round trip through Task Node (`1.30 USDC` deposit, `1.10 USDC` withdrawal settled at block `4,069`) verified on Solana mainnet. Payout recovery after a post-send nullable-marker read error was hardened and tested.
- **Unverified / known blockers (do not assume green):**
  - **Privacy and private swaps:** Not exercised this weekend. The 19 Dec bootstrap restored gates, assets, FastSwap, and the Solana route, but whether Orchard pools, private swap circuits, and shielded funding were re-established after the 16 Dec block-0 restart is **unknown / unverified**.
  - **NFT finality (`#831` / `tasknode #568`):** Never exercised on the live chain. The 20 Dec code review (`73e34bebb`) flagged two P1 issues: **Finding 01** (submitting a second NFT mint from a sender with a queued mint returns a generic failure indistinguishable from "wait") and **Finding 02** (handler can report failure after a succeeded state change if report-file writing fails). Do **not** enable Task Node NFT minting (`tasknode #568`) until both are fixed.
  - **Solana bridge operational constraints:** Withdrawal proofs currently take `6–10 min` on a single shared GPU (checkpoints every 45 blocks). The Solana route requires epoch renewal (~26h); the first unattended automatic renewal is scheduled for **~16:44 UTC on 21 Dec**.
  - **Payment speed work:** Untouched since 17 Dec (`3.7s` normal / `1.76s` FastPay measured remotely on `r14`; `0.40s` FastPay near validators on 17 Dec). Session-transport send half remains disabled by default; receipt fix remains unmerged.
  - **Open PRs of note:** `postfiatl1v2` `#838` (settled Solana credits in recipient history), `#836` (wallet proxy withdrawal route), `#832/#833/#834` (NAV ops, Solana deposits, BMNRC weekday job), `#827` (superseded by `#832`), `#840` (payment memo sensitive scan), plus ~28 older open PRs; `tasknode` `#568` (blocked on Finding 01), `#567`, `#577`; private `superstructure-mvp #3`.
  - **20 Dec code review scope gap:** Review ran at `73e34bebb` (before `#835` Solana exit added 19 files); also flagged SuperStructure scoring/drift bugs (Findings 03–04, 13/27 stale component reviews), formal theorem count drift (`756` listed vs `780` checked, Findings 05–06), and `140` `include!()` Rust files missed by workspace `rustfmt` (Finding 12).

## Likely WIP (Queued Overnight Tracks — Not Yet Started)

The following tracks (`A–I`) are queued for overnight execution ahead of the morning review. All workers follow strict guardrails: Codex workers with cross-family Gemini reviewers, zero validator rolls or production deploys by workers, zero touches to old vaults/Ethereum/user funds, and every code track produces **unmerged PRs with green CI** for manager review.

### Wave 1 (Queued first — truth, P1 unblocker & bridge durability)
- **Track A — Privacy & private swaps (read-only first, then local testnet):** Read-only RPC + release metadata inventory of live `testnet-1` privacy state (Orchard pools, shielded supply, swap/private-egress circuits, activation heights); run local 6-validator private swap & shielded funding tests on `main`; re-check July historical bugs (asset-inflation selector regression test in CI, synthetic deposit source-finality P0, private-swap value conservation) with Gemini crypto review. Output: feature truth table + bootstrap proposal only (no live chain writes).
- **Track B — NFT finality P1 fixes (`postfiatl1v2` PR, Findings 01 & 02):** Return typed pending status with tx id for queued same-sender mints, decouple receipt from artifact write failure, and add tests for predecessor, unrelated sender, rejection, duplicate replay, and injected failing writer. Unblocks `tasknode #568`.
- **Track C — Merge hygiene & open PR triage (read-only report):** Verify `#831/#835/#837` and `tasknode #571–#576` against reviewed diffs; list every running local patch (`activity-v7` replicas, wallet proxy, governance scripts, bridge services) vs `main`; give a 1-line `merge / close / needs work` call on all open `postfiatl1v2` PRs (including `#840`).
- **Track H — Bridge durability (host operations, ahead of `16:44 UTC` epoch renewal):** Remove residual temporary-directory dependencies, make rental shutdown timers persistent across reboots, add a read-only readiness canary + daily scripted minimal round trip, write a failed-epoch-renewal runbook, and estimate second-GPU proof-time impact.

### Wave 2 (Queued second — truthfulness, formal, bloat, docs & formatting)
- **Track E — SuperStructure truthfulness (Findings 03, 04, 07, 09 + 13 stale reviews):** Require passing comparison for full score; separate byte drift, review age, and missing CI evidence; map new NFT finality and Solana exit RPCs to components; refresh the 13 stale implementation reviews.
- **Track F — Lean & formal inventory (Findings 05 & 06):** Generate theorem count directly from manifests (eliminating `756` vs `780` drift); trigger CI proof checks when pinned fee inputs change; confirm all seven suites pass kernel replay on current `main` (`9636b309e`).
- **Track D — Code bloat audit (read-only + optional mechanical Finding 13 PR):** Measure Dec 1+ LOC growth in `crates/node` and `crates/execution`, identify oversized files and devnet-2 dead code; open Finding 13 consolidation PR only if strictly mechanical with zero test edits.
- **Track G — Docs reconciliation (`postfiatl1v2` PR):** Update stale docs contradicted by the 16 Dec restart, `r15`, Solana withdrawals, epoch renewals, and replica account-history indexing.
- **Track I — Formatting (Finding 12, sequenced last):** Extend workspace check to cover `include!()` files and open one purely mechanical formatting PR.

## Next decision or action

Decisions held for founder/Domagoj (explicitly out of bounds for overnight agents):
1. **Bridge compute & Tuesday shutdown:** Confirm whether to top up rented prover/observer credits or pull Tuesday's shutdown earlier, and whether to continue daily bridge operating spend after Tuesday.
2. **NAV coin price window:** Decide whether to keep `MAX_PRICE_USE_WINDOW = 100` blocks (~100 min/day usable window on daily B24 readings) or schedule a consensus parameter change.
3. **Old network vaults (`459.05 USDC` total across Solana/Ethereum):** Decide between direct repayment vs. reviving the old network.
4. **Ethereum `pfUSDC` on `testnet-1`:** Prioritize or defer.
5. **Unpayable Task Node queue (~190 tasks / 6 stuck orders):** Decide user notification process for recipients who have not yet opened new-chain wallets.
6. **Private operational details** (host paths, rental IDs, Solana program/fee-signer addresses, and live incident pointers) are recorded in private `postfiatorg/superstructure-mvp` at `docs/handoffs/2026-12-21-weekend-ops-handoff.md`.

## References

- [Current State](../status/chain-state-current.md)
- [Network Status](../status/network-status.md)
- [NAV Coin Launch Guide](../guides/launch-a-nav-coin.md) (`#837`)
- [Previous Handoff (2026-12-18, Domagoj)](2026-12-18___dravlic__cause_test_on_25_machines_fastpay_step_repairs_and_fastpay_on_25.md)
- [Previous Handoff (2026-12-18, Payment Performance Step 1)](2026-12-18___goodalexander__payment_performance_step_1_state_and_pick_up_points.md)
- Key weekend PRs: `#824` (FastPay rollback fix), `#831` (NFT finality submit), `#835` (testnet Solana USDC exit), `#837` (NAV coin launch guide); open: `#832`, `#833`, `#834`, `#836`, `#838`, `#840`; `tasknode`: `#571–#574`, `#576`, open `#567`, `#568`, `#577`.
