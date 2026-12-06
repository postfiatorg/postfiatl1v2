# WETH Bridge Vault (`WETHBridgeVaultL1`): Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of
`crates/ethereum-contracts/src/WETHBridgeVaultL1.sol` (`constructor`,
`setPaused`, `depositV2`, `withdrawWithProof`, plus unsolicited direct WETH
transfers `plainTransferIn`), the nine-decimal pfETH WETH vault used by the
shielded perp-venue funding pipeline
(`docs/specs/shielded-perp-venue-funding-mvp-spec.md`).

Run it with Lean 4.20.0:

```bash
cd formal/lean/weth-vault
lake build --wfail
lake exe weth_vault_check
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
`crates/ethereum-contracts/src/WETHBridgeVaultL1.sol` (at
`superstructure/manifests` `bf29d01d7`). Nothing links the Lean model
mechanically to the Solidity source: no code extraction, no generated code, and
no differential test.

**What this model omits:**

- `transferOwnership` and constructor zero-address checks on
  `token_`/`finalityVerifier_`.
- Solidity storage slot packing (`DepositRecord`), `keccak256` depositId
  derivation, `token.codehash` check, `nonReentrant` mutex, and external
  ERC-20/verifier call mechanics.
- `ExitExecutorV1.sol` (EIP-7702 unwrap and Lighter/Arbitrum/Hyperliquid
  deposit execution), `PFTLFinalityVerifierV1.sol` (`proofOk : Bool`), SP1
  guests, and Asset-Orchard shielding circuits.

## Main proved theorems

### `WethVault/Vault.lean`
- `initWethVault_valid`: initializing with a non-zero owner establishes
  `WethVaultState.Valid`.
- `setPaused_preserves_valid`: owner-gated pause toggles preserve
  `WethVaultState.Valid`.
- `plainTransferIn_preserves_valid`: unsolicited direct WETH transfers to the
  vault preserve `wethBalance ≥ totalObligations * 1e9` without expanding
  obligations.
- `depositAtoms_preserves_valid_and_marks_seen` and
  `withdrawAtoms_preserves_valid_and_marks_consumed`: accepted deposits and
  withdrawals preserve `totalObligations ≤ u64::MAX` and exact `10^9`
  wei-per-atom backing (`wethBalance ≥ totalObligations * 1e9`), recording
  `depositId` / `(withdrawalIdCommitment, burnTxIdCommitment)`.
- `step_sets_mono` and `reachable_sets_mono`: `depositSeen`,
  `consumedWithdrawals`, and `consumedBurns` grow monotonically across every
  `Step` and `Reachable` trace.
- `depositAtoms_rejects_replay_reachable` and
  `withdrawAtoms_rejects_replay_reachable`: once accepted, `depositId`,
  `withdrawalIdCommitment`, and `burnTxIdCommitment` are rejected across **every
  reachable state** `st₂`.

## Guard checks

One-step unfoldings of guard checks in `WethVault/Vault.lean`:
- `paused_blocks_weth_deposit`, `paused_blocks_weth_withdrawal`: a paused vault
  rejects every deposit and withdrawal.
- `setPaused_rejects_non_owner`: a caller other than `st.owner` is rejected by
  `setPaused`.
