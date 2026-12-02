# pfUSDC Vault (`ERC20BridgeVaultV2`): Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
proof-native pfUSDC vault state machine in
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

**What this model omits:**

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
- `paused_blocks_deposit` / `paused_blocks_withdrawal`: a paused vault rejects
  every deposit and withdrawal.
- `transferOwnership_preserves_valid` / `setPaused_preserves_valid`: owner-only
  governance actions preserve non-zero ownership and balance conservation.
- `depositV2_preserves_valid_and_marks_seen` and `depositV2_rejects_replay`:
  accepted deposits preserve `vaultBalance + totalWithdrawn = initialBalance + totalDeposited`,
  record `depositId`, and immediately reject a single-step replay on the post-state.
- `withdrawWithProof_preserves_valid_and_marks_consumed` and
  `withdrawWithProof_rejects_withdrawal_or_burn_replay`: accepted withdrawals
  preserve balance conservation, record both `withdrawalIdCommitment` and
  `burnTxIdCommitment`, and immediately reject a single-step replay of either
  commitment on the post-state.
