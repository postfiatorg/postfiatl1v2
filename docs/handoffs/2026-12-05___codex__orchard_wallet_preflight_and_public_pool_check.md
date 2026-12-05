# Orchard wallet preflight and public pool check

- **Operator:** orchard-live (Codex)
- **Date:** 2026-12-05 UTC

## BLUF

The live browser proof remains open. Two read-only RPC responses on `postfiat-wan-devnet-2` agreed on block 2264 and both Orchard activation heights. The wallet proxy reported its pfUSDC funding and shielded NAVSwap routes disabled. No wallet was created and no transaction was submitted.

## Current state

| Observation, 00:39–00:46 UTC | Result |
|---|---|
| Chain | Validator 0 and validator 1 reported build `e1bdf889`, deposit binding active from 2263 and sound circuits active from 2264. Both reported state root `4a0e20ed3d695c4ba94baa4f060a3447413a01002065de5b97f5699e4ec828fe8fb04093e2b8d31da21548d57a6b7b07`. The other four validators were outside this check. |
| Public read replicas | Both HTTPS endpoints in the [RPC guide](../rpc/overview.md#public-devnet-2-reads-2026-11-30) served block 2259. |
| Public wallet | Headless Chromium opened the [L1 wallet](https://tasknode.postfiat.org/#l1-wallet). Build `web-35fb2f30-14e5-4082-9ef2-c8b5138dc49b` displayed “Sign in to open your L1 wallet.” The build ID and served JavaScript identify the bundle. Its L1 source revision remains unverified. |
| Wallet proxy | The inspected process ran from `e1bdf889e`. [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) was on the tested source branch at `d5aaa8317` and absent from this proxy. Its capabilities reported `can_ingress`, `can_quote`, `can_run` and `can_egress` all false for shielded NAVSwap. Devnet pfUSDC funding was disabled. |

The public snapshot at 2259 reconciled to 177 unique commitments and 165 unique nullifiers. Receipt-based arithmetic reproduced the pool balances of 20,000,000 PFUSDC atoms, 1,100,080 a651 atoms and 210 PNOK atoms. PFETH, A666 and legacy PFUSDC each closed at zero. The five subsequent headers linked to that snapshot and contained two governance and three transparent batches. At 2264 the second node independently reported the same commitment and nullifier counts.

The count difference is 12. The live pool report labels it a conservative lower bound. Full historical solvency requires wallet owners to reconcile old note files or per-note recovery material offline. The public audit cannot match opaque pre-cutover commitments to particular assets and amounts.

At `d5aaa8317`, vendored Halo2 provenance passed. The release-mode [private issue and redeem tests](../../crates/privacy_orchard/src/asset_orchard_circuit_tests.rs) each built and verified both real proofs. Issue took 383.77 seconds and redeem took 444.18 seconds. A [local node execution test](../../crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs) returned `accepted=false` with `asset_orchard_legacy_circuit_replay_only` for a v4 swap at its activation height.

## Next decision or action

The wallet operator needs to identify a compatible, user-accessible Orchard page and enable a test-sized public funding and execution path. The next live run needs a deposit, v5 swap and v3 private withdrawal, each with an accepted receipt, before/after balances and second-node confirmation. The sign-in screen supplied no evidence about an installed wallet extension or its signing prompts.

## References

- [Previous deployment handoff](2026-12-04___claude__orchard_fixes_in_force_on_the_live_chain_and_validators_on_train_a_r10.md)
- [Current State](../status/chain-state-current.md)
- [Orchard history runbook used for the check](https://github.com/postfiatorg/postfiatl1v2/blob/bb104dd70e8d3441b661bc52b3a75e6a653043b9/docs/runbooks/orchard-history-check.md)
