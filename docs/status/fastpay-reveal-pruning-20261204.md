# FastPay recovery reveal retention — issue 376

- [x] Reproduce stale reveal capacity and retention on base `719b949adf682bc5675045b649af1031f095ab7f`.
- [x] Add an independent, opt-in governance activation height and ordered cleanup.
- [x] Prove pruning eligibility, pre-activation identity, rollback on refusal, and capacity recovery with synthetic execution tests.
- [x] Review the existing state-commitment boundary and record focused test results.
- [ ] Maintainer review and any future chain activation. This change activates no network.

Credit [goodalexander's issue 376 report](https://github.com/postfiatorg/postfiatl1v2/issues/376) and [recovery-v2 PR 366](https://github.com/postfiatorg/postfiatl1v2/pull/366). The defect and proposed rule came from that review. Implementation and tests used Codex assistance.

## Rule and activation

`fastpay_reveal_pruning_v1_activation_height` is a separate governance-only, earliest-positive-height gate. It defaults to unset; there is no new genesis field. Node scheduling rejects a height at or before the amendment block. Cobalt validates the new kind, and both node compatibility builders and governance current-value/replay tables include it. The CLI exposes `ratify-fastpay-reveal-pruning-v1-activation-height` using the existing ratification flow; that command was not executed against a chain.

At or after activation, `fastlane_primary.rs` prunes the prospective ledger before an ordered reveal or decision, and after a successful decision writes its final fence. `prune_fastpay_recovery_reveals_v1` in `owned_transfer_recovery.rs` removes a reveal exactly when a fence has the same lock ID or covers any exact `(id, version)` certificate input. Surviving rows retain their order. Temporary indices are sized by the capped reveal table and its certificate inputs, rather than by the larger fence table.

A rejected operation commits no cleanup. Unfenced, undecided reveals remain even after their time windows expire: they can still protect a payment or permit confirmation. An old-version fence does not remove a reveal for a later version. Historical fences are cleaned lazily at the next successful ordered recovery operation; new ordered decisions clean up in the same transaction. Speculative RPC fence installation is untouched because it can roll back. There is no background per-block sweep.

## State compatibility review

`crates/node/src/state_commitment.rs::append_ledger_state` already commits sorted reveal bytes through `state_commitment_bytes_for_version`; this patch does not change that encoder, its schema, public values, or any proof guest. Before activation, neither cleanup call runs. The execution regression compares complete serialized ledgers and receipts with an unset, zero, and future pruning height in both recovery-v1 and recovery-v2 modes. At the activation boundary the only state difference is removal of the eligible reveal rows; accounts, objects, and final fences are equal, and decision replay is idempotent. This is synthetic execution evidence plus source review, not an archived-chain or full node commitment replay.

The proof public-input inventory re-pins only `execution_actions.rs` for the new gate plumbing. Existing proof qualification limitations remain unchanged.

## Recorded validation (2026-12-04, macOS, Rust 1.95.0)

| Command / check | Result |
| --- | --- |
| Base plus `baseline-tests.rs`: `cargo test -p postfiat-execution --lib reveal_retention -- --nocapture` | 2 passed, 3 failed, exit 101: stale retention, full stale capacity, final confirm cleanup |
| `cargo test -p postfiat-execution --lib owned_transfer_recovery_tests -- --nocapture` | 34 passed, including all 9 new retention tests and 3 existing certificate-bound tests |
| `cargo test -p postfiat-execution --lib fastlane_primary::tests -- --nocapture` | 6 passed |
| `cargo test -p postfiat-consensus-cobalt --lib ratifies_recipient_fee_and_memo_activation_heights -- --nocapture` | 1 passed, including new gate acceptance and zero-height refusal |
| `python3 scripts/test-proof-public-input-inventory` | Pass; pre-existing pfETH source/build qualification warning retained |
| `git diff --check` | Pass |
| Node `train_a_activation_kinds_ratify_certify_apply_and_switch_at_the_height` | Did not execute: compilation fails with 13 errors (missing `socket2`, macOS `libc::prctl`/`PR_SET_DUMPABLE`, and two type-inference errors) |

All node error locations and the node dependency manifest are byte-identical to the base. A baseline node compile was not run; no node integration pass is claimed. Updated node governance replay/BFT tests, full workspace tests, archived-chain replay, and live activation were not run.

The full-capacity fixture repeats a validated historical row 4096 times; it is a cap-boundary fixture, not 4096 independently signed attacks. Cross-lock overlap uses synthetic conflicting validator certificates. All keys and balances are test fixtures. An initial baseline run had a nonchronological fixture; its raw log is retained separately, and the corrected baseline orders the new reveal after the old fence. A mistakenly named certificate-bound filter selected zero tests; those three tests did run in the 34-test recovery suite. The public evidence packet retains these attempts without claiming them as extra passing tests.

## Limits

The 4096 usable-reveal cap and 65536 fence cap stay unchanged. This prunes terminal history; it does not prevent flooding with still-undecided reveals, add fees/bonds/per-block caps, solve all recovery-v2 caveats, or authorize deployment. Merge and maintainer approval are not prerequisites of the accepted contribution contract; actual review status is reported separately.
