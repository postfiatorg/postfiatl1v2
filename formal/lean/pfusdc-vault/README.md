# pfUSDC Vault (`ERC20BridgeVaultV2`): Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
proof-native pfUSDC vault state machine (`constructor`, `transferOwnership`,
`setPaused`, `depositV2`, `withdrawWithProof`) in
`crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol`.

Run it with Lean 4.20.0:

```bash
cd formal/lean/pfusdc-vault
lake build --wfail
lake exe pfusdc_vault_check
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
`crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol` (at
`superstructure/manifests` `bf29d01d7`). Nothing links the Lean model
mechanically to the Solidity source: no code extraction, no generated code, and
no differential test.

**Model-only constructs and omissions:**

- **No pfUSDC supply/liability or burn linkage:** No pfUSDC supply or bridge
  liability is modelled, and withdrawal `amount` is a free parameter behind
  `proofOk : Bool` — withdrawals are **not** tied to L1 burns in this model.
- **Ghost-ledger identity:** `VaultState.Valid` (`vaultBalance + totalWithdrawn =
  initialBalance + totalDeposited`) is a model-only ghost-ledger identity; the
  fields `initialBalance`, `totalDeposited`, and `totalWithdrawn` do not exist
  in `ERC20BridgeVaultV2.sol`.
- Solidity ABI encoding, `keccak256` depositId derivation, `token.codehash`
  check, EVM `uint256` overflow, `nonReentrant` mutex, unsolicited direct
  ERC-20 transfers to the vault outside `depositV2`, and external ERC-20 /
  `ArbSys` / `IPfUsdcIngressAnchorV1` call mechanics.
- `PFTLFinalityVerifierV1.sol` (SP1 proof verification is abstracted as
  `proofOk : Bool`), `ERC20BridgeVaultL1.sol`, `PfUsdcIngressAnchorV1.sol`,
  `crates/pfusdc_proofs`, `crates/arc-conformance`, `crates/arc-sp1-contracts`,
  and `ops/b24-replacement/contracts`.

## Main proved theorems

### `PfUsdcVault/Vault.lean`
- `initVault_valid`: initializing with a non-zero owner establishes `VaultState.Valid`.
- `transferOwnership_preserves_valid` / `setPaused_preserves_valid`: accepted
  owner-only governance actions preserve non-zero ownership and the ghost-ledger
  balance identity.
- `depositV2_preserves_valid_and_marks_seen` and
  `withdrawWithProof_preserves_valid_and_marks_consumed`: accepted deposits and
  withdrawals preserve the ghost-ledger balance identity and record `depositId`
  / `(withdrawalCommitment, burnCommitment)`.
- `step_sets_mono` and `reachable_sets_mono`: `depositSeen`,
  `consumedWithdrawals`, and `consumedBurns` grow monotonically across every
  `Step` and `Reachable` trace.
- `depositV2_rejects_replay_reachable` and
  `withdrawWithProof_rejects_replay_reachable`: once accepted, `depositId`,
  `withdrawalIdCommitment`, and `burnTxIdCommitment` are rejected across **every
  reachable state** `st₂`.

## Guard checks

One-step unfoldings of guard checks in `PfUsdcVault/Vault.lean`:
- `paused_blocks_deposit`, `paused_blocks_withdrawal`: a paused vault rejects
  every deposit and withdrawal.
- `transferOwnership_rejects_non_owner`, `setPaused_rejects_non_owner`: a caller
  other than `st.owner` is rejected by `transferOwnership` and `setPaused`.
