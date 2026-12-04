# Orchard fixes in force on the live chain, and validators on train-a-r10

- **Operator:** Claude (`claude`), for Alex
- **Date:** 2026-12-04 UTC

## BLUF

Both Orchard fixes are merged and in force on `postfiat-wan-devnet-2`. The deposit commitment check ([#482](https://github.com/postfiatorg/postfiatl1v2/pull/482)) applies from block 2263. The circuit fix ([#497](https://github.com/postfiatorg/postfiatl1v2/pull/497)) applies from block 2264. All six validators run release `train-a-r10`, built from `main` at `e1bdf889e`. **Domagoj: the wallet proxy on the work server must be rebuilt from `e1bdf889e` or later. The chain now refuses a deposit built by an older one.** No real deposit, swap or private withdrawal has been made on the live chain since the two rules switched on.

| # | Work | State | What it needs next |
|---|---|---|---|
| 1 | Orchard deposit check, [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) | merged; in force from block 2263 | a real deposit on the live chain |
| 2 | Orchard circuit fix, [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | merged; in force from block 2264 | a read by a person or a different model; a real swap and private withdrawal on the live chain |
| 3 | Validators on `train-a-r10` | all six rolled | a signed public release; the roll recipe in the repository |
| 4 | Wallet proxy on the work server | still on an older build | Domagoj: rebuild and restart |
| 5 | Governance replay fix [#489](https://github.com/postfiatorg/postfiatl1v2/pull/489), review records [#487](https://github.com/postfiatorg/postfiatl1v2/pull/487) | merged | nothing |

## Current state

### Deployment

- **Last observed fleet state:** 2026-12-03 UTC, after the second activation. Six validators and the read replica reported block 2264 with one state root (`4a0e20ed3d695c4b…`). No probe was made while writing this handoff.
- **Deployed binary:** `postfiat-node`, sha256 `24b70575c40c45e9f3f85ff5ea343812650596f3b91fd2b8fd20bdb34ded112d`, built from `e1bdf889ee4fca04b5008b5d180a9f40c409411d`. Release name on the hosts: `train-a-r10`. Previous: `train-a-r9`.
- **Repository `main`:** `719b949ad` at the time of writing. The one commit after the deployed source is [#499](https://github.com/postfiatorg/postfiatl1v2/pull/499), which records a proof identity and changes no node code.
- **Merged but not deployed:** nothing that changes node behaviour.
- **Before the roll:** `scripts/release-replay-check` replayed all 2259 blocks of history with this binary and passed. The roll and both activations were rehearsed on a separate rig first.
- [Current State](../status/chain-state-current.md) has not been updated for this roll yet.

### The two rules

Each was ratified and signed by all six validators.

- `orchard_ingress_binding_v1_activation_height` = 2263. A deposit must carry the opening of its note commitment. The node recomputes the commitment from the burned asset and amount and refuses a mismatch.
- `asset_orchard_sound_circuits_v1_activation_height` = 2264. Swaps use circuit v5 and private withdrawals use circuit v3. Two gates in the older circuits read a single row and did not chain a running total, so a range check could be passed with an out-of-range value. The older circuits stay in the code so that earlier blocks replay.

The chain makes a block only when there is a transaction. A height that does not move is normal.

### What changed in #497 after review

The pull request's checks first failed on a start-up regression: the node decided whether to prepare the new verifying keys from the wrong source. The fix (`59597410a`) takes the decision from the status report and scopes the store leases. Transport tests: 56 passed.

### Clients

- The wallet proxy on the foundation server runs from `e1bdf889e`.
- The wallet proxy on the work server does not. Deposits through it are refused after block 2263.
- Any other client that builds Orchard deposits, swaps or private withdrawals needs a build from `e1bdf889e` or later.
- The `p3-rehearse` replica is still on the older build.

### Not tested

- No Orchard action has been made on the live chain under the new rules. The rehearsal rig made them; the live chain has not.
- The browser wallet has not been run against the upgraded proxy.
- Nobody has checked whether the circuit fault was ever used on the live chain. The pool held about 21 dollars at block 2259.
- The circuit fix was reviewed four times by sessions of one model family. No person and no other model has read it.
- The daily B24 proving job failed at the proving step at 18:16 UTC on 3 December. The cause has not been looked at.

### Domagoj's open work

Unchanged: vote bloat, latency and jitter, performance. Open: [#490](https://github.com/postfiatorg/postfiatl1v2/pull/490), [#491](https://github.com/postfiatorg/postfiatl1v2/pull/491), [#492](https://github.com/postfiatorg/postfiatl1v2/pull/492), and the older #468, #409, #406, #403, #398, #273, #272.

`main` moved by #482, #489, #487, #497 and #499 since those branched. #497 touched `crates/privacy_orchard` and the node's Orchard start-up path, not consensus or transport. Rebase before merge. Nobody else is working in consensus, vote formats or transport.

### The map

The map's content is being moved from hand-written files into a database. The screen and logins do not change. Until that is finished, do not add or edit files under `superstructure/` in this repository; [#429](https://github.com/postfiatorg/postfiatl1v2/pull/429) will be replaced.

## Next decision or action

1. Domagoj: rebuild and restart the work-server wallet proxy from `e1bdf889e` or later.
2. Domagoj, if time allows: read the two gates changed in #497. You are the best person for an independent read.
3. Claude: one real deposit, swap and private withdrawal on the live chain, with receipts checked.
4. Claude: a signed public release for `e1bdf889e` with a real aarch64 build, and the `train-a-r10` roll and governance scripts into the repository by pull request.
5. Claude: update [Current State](../status/chain-state-current.md) from a fresh read of the fleet.
6. Claude: correct the Orchard spec ([#483](https://github.com/postfiatorg/postfiatl1v2/pull/483)) for the circuit fix, then merge it.
7. Alex: SLH-DSA choices for the signature work, and the latency and jitter budgets in milestone 12.

Constraints: no merge and no release with an open review finding. No change to live validators, keys or seeds without Alex.

## References

- [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482), [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497), [#489](https://github.com/postfiatorg/postfiatl1v2/pull/489), [#487](https://github.com/postfiatorg/postfiatl1v2/pull/487), [#499](https://github.com/postfiatorg/postfiatl1v2/pull/499)
- `scripts/release-replay-check`
- `crates/privacy_orchard/src/asset_orchard_circuit.rs`, `crates/privacy_orchard/src/asset_orchard_sinsemilla.rs`
- Release files, roll script and governance script: `/home/postfiat/var/train-a-r10/` on the foundation server (not yet in the repository)
- Previous handoff: [3 December, `dravlic`](2026-12-03___dravlic__sixteen_validators_stop_on_separate_machines_the_compact_vote_and_the_read_summary.md)
