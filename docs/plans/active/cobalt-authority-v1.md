# Cobalt authority v1

For postfiat-testnet-1 a reviewed release will pin the full genesis digest and
first block H. Every draft leaves H unset. Preserve all earlier block bytes,
execution and replay. Consensus v2 still orders and finalizes blocks.

- [x] **1. Bind the decision.** Add the release selector and a canonical batch
  witness in the node using profile types. Bind the exact parent, slot, nonce,
  committee, action and signer. Derive approval from distinct effective voters.
  Remove duplicate quorum arithmetic by using the block threshold.
- [x] **2. Enforce policy.** Use one authorization decision in
  `consensus_artifacts.rs`, execution and archive verification. Remove council
  approval from the new path. Require at least floor(2n/3)+1 validator
  signatures even while waiting for handover. Preserve higher thresholds,
  owner approvals, account consent and resource limits.
- [x] **3. Transfer trust.** Verify handover and paired Cobalt decisions in
  `cobalt_handoff.rs`. Reuse proof checks in `validator_profile/changes.rs`.
  Remove standalone membership writes and a second registry application from
  the new path. Record one atomic change effective next block. Use the same
  epoch for block voting, FastPay and signer selection. Keep the exit freeze.
- [x] **4. Rehearse offline.** Replace disposable manual checks with repeatable
  keyed-ledger tests for mixed versions, threshold boundaries, rotation,
  removal, admission, failed decisions, restart, catch-up and replay.
  Delete temporary fixture overrides and retain only test-scoped release pins.

Before changing membership, close burns, reconcile all shared custody, settle
redemptions and claims, expire or supersede ingress, and finalize unanimous
retirement of the registered Solana exit. Require archive agreement and a
separate release decision before setting H.
