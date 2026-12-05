# Execution Ledger (Transparent Transfers and Rejected Fee Claims): Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of core
native PFT transparent transfer execution (`crates/execution/src/entrypoints.rs`,
`crates/execution/src/fees_offer_planning.rs`) and single-signer
rejected-transaction `tec_` fee claiming
(`crates/execution/src/rejected_fee_claim.rs`: `rejection_code_is_fee_claimable`,
`single_signer_fee_claim_debit`, `apply_fee_claim_debit`), with machine-checked
proofs about the model.

Run it with Lean 4.20.0:

```bash
cd formal/lean/execution-ledger
lake build --wfail
lake exe execution_ledger_check
```

Or run the repository checker from the repository root (with `LEAN4CHECKER` set
to the pinned `lean4checker v4.20.0` binary from `formal/lean/lean4checker.sha256`):

```bash
python3 scripts/check-lean-formal-proofs
```

`lean-check.toml` pins the SHA-256 fingerprint of every theorem statement and
every transitively referenced package-local definition for
`scripts/check-lean-formal-proofs`. Zero `sorry`, zero `admit`, zero
`native_decide`, zero custom axioms.

## Scope: what this does and does not show

**It is a model, not the code.** Every definition was written by hand from
`crates/execution/src/entrypoints.rs`, `crates/execution/src/fees_offer_planning.rs`,
and `crates/execution/src/rejected_fee_claim.rs` (at `superstructure/manifests`
`bf29d01d7`). Nothing links the Lean model mechanically to the Rust source: no
code extraction, no generated code, and no differential test. If Rust execution
code changes, this model does not automatically update.

**Model-only constructs and omissions:**

- **`Ledger.burnedFees` is a model-only counter** (not stored as a ledger field
  in Rust), and "supply" (`totalBalance + burnedFees`) sums **account balances
  only** — escrows, DEX offers, shielded pools, and bridge/FastPay lanes are
  outside this ledger model.
- **Unconstrained inputs in `FeeClaim.lean`:** `minimumFee` and the
  signature/domain/envelope validity boolean are unconstrained inputs to the
  fee-claim transition rather than computed from envelope parsing or ML-DSA-65
  verification.
- Envelope parsing, domain checks (`chain_id`, `genesis_hash`, `protocol_version`,
  `address_namespace`, `transaction_kind`), ML-DSA-65 signature verification,
  address derivation, and signing-byte weight calculation (`transfer_weight_bytes`).
- Destination memo enforcement (`require_destination_memo`), recipient-format
  compatibility checks, and two-signer atomic-swap fee claiming
  (`claim_rejected_atomic_swap_fee` in `rejected_fee_claim.rs`; `FeeClaim.lean`
  models the single-signer fee-claim path only).
- `requiredTransferFee` omits the `to != from` guard and `saturating_add` from
  `transfer_state_expansion_fee` (`fees_offer_planning.rs`); self-transfers on a
  missing sender are still rejected by sender lookup.
- Issued assets, trustlines, escrows, NFTs, DEX offers, atomic swaps, shielded
  pools, FastPay owned objects (modeled in `formal/lean/fastpay-v3`), NAVCoin
  vault execution (modeled in `formal/lean/navcoin-vault`), and bridge lanes
  (modeled in `formal/lean/bridge-finality`).
- Persistent disk storage (`crates/storage`) and state-root hashing.

## Main proved theorems

### `ExecutionLedger/Ledger.lean`
- `upsertAccount_lookup_self` / `upsertAccount_lookup_other`: exact read-after-write
  and isolation semantics for account updates.
- `upsertAccount_preserves_nodup`: account keys remain duplicate-free.
- `totalBalance_upsert_existing` / `totalBalance_upsert_new`: exact balance-sum
  accounting for existing-account and new-account writes.

### `ExecutionLedger/Transfer.lean`
- `transfer_conserves_supply`: every accepted transfer (existing recipient, new
  recipient, or self-transfer) preserves `totalBalance + burnedFees` (account
  balances plus model-only `burnedFees` counter; escrows, offers, shielded
  pools, and lanes are outside this model).
- `transfer_updates_sender` and `transfer_preserves_recipient_reserve`: every
  accepted transfer strictly advances the sender's sequence by 1, binds
  `tx.pubKey` (preserving any previously bound key), and keeps both sender and
  recipient at or above `requiredAccountReserve`.
- `transfer_rejects_replay`: re-executing an accepted transfer against the
  resulting ledger fails.
- `transfer_preserves_third_party` and `transfer_preserves_nodup`: accounts
  other than sender and recipient are untouched and keys remain duplicate-free.

### `ExecutionLedger/FeeClaim.lean`
- `fee_claim_conserves_supply`: single-signer rejected-tx fee claiming preserves
  `totalBalance + burnedFees` (account balances plus model-only `burnedFees`
  counter).
- `fee_claim_claimed_effects`: claimed rejections advance sequence by 1, burn the
  declared fee while preserving `requiredAccountReserve`, bind `pubKey`, and
  prefix the receipt code with `"tec_"`.
- `fee_claim_no_replay_with_original_code`: replaying a claimed rejected
  transaction cannot claim a second fee on the post-state.
- `fee_claim_preserves_other_accounts` and `fee_claim_preserves_nodup`.

## Guard checks

One-step unfoldings of transfer and fee-claim rejection guards:
- `ExecutionLedger/Transfer.lean`: `transfer_rejects_zero_amount`,
  `transfer_rejects_low_fee`, `transfer_rejects_bad_sequence`,
  `transfer_rejects_key_mismatch`, `transfer_rejects_insufficient_funds`.
- `ExecutionLedger/FeeClaim.lean`: `fee_claim_excluded_never_claimed`,
  `fee_claim_tec_never_double_claimed`, `fee_claim_inactive_never_claimed`,
  `fee_claim_accepted_never_claimed`.
