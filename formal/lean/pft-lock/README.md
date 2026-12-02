# PFT ERC-20 Base Lock (`PFTLockV1`): Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of
`crates/pft-token-contracts/src/PFTLockV1.sol` (Base ERC-20 PFT lock and
dormant Phase 3 proof-verified release).

Run it with Lean 4.20.0:

```bash
cd formal/lean/pft-lock
lake build --wfail
lake exe pft_lock_check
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
`crates/pft-token-contracts/src/PFTLockV1.sol` (at `superstructure/manifests`
`bf29d01d7`). Nothing links the Lean model mechanically to the Solidity source:
no code extraction, no generated code, and no differential test.

**Assumptions and omissions:**

- **Well-behaved-token assumption (Contract Invariant 3, `PFTLockV1.sol:85`):**
  This model assumes no function or external mechanism lowers the contract's
  token balance except `release` (i.e., a standard, non-rebasing ERC-20 token
  without admin clawback or balance shrinkage outside `release`).
- Fixed-supply invariant (`PFTLockV1.sol:86-88`, bounding `totalLocked - totalReleased`
  by the token's fixed supply) and constructor `ZeroAddress`/`NoCode` checks
  (`PFTLockV1.sol:158-161`).
- Solidity ABI/event encoding, `keccak256(pftlRecipient)`, `token.codehash`
  check, EIP-2612 permit fallback (`lockWithPermit`), `ReentrancyGuard`, and
  `uint64`/`uint256` overflow.
- `PFTToken.sol`, `crates/pft_lane_proofs`, SP1 finality verifier internals
  (`proofOk : Bool`), and `lane-mainnet/` deployment artifacts.

## Main proved theorems

### `PftLock/Lock.lean`
- `initLock_valid`: valid constructor bounds (`minLock ≥ 10`, `minLock ≤ maxLock`)
  establish `LockState.Valid`.
- `plainTransferIn_preserves_valid`: unsolicited ERC-20 transfers directly to
  the contract preserve `tokenBalance ≥ totalLocked - totalReleased` without
  expanding releasable obligations.
- `lockTokens_preserves_valid`: every accepted lock assigns sequential unique
  `nonce = nextNonce`, increments `totalLocked` and `tokenBalance` by `amount`,
  and preserves all invariants.
- `releaseTokens_preserves_valid_and_marks_consumed`: every accepted release
  preserves `totalReleased ≤ totalLocked` and `tokenBalance ≥ totalLocked - totalReleased`,
  recording both `withdrawalIdCommitment` and `burnTxIdCommitment`.
- `step_consumed_mono` and `reachable_consumed_mono`: `consumedWithdrawals` and
  `consumedBurns` grow monotonically across every `Step` and `Reachable` trace.
- `releaseTokens_rejects_replay_reachable`: once accepted, either
  `withdrawalIdCommitment` or `burnTxIdCommitment` is rejected across **every
  reachable state** `st₂`.

## Guard checks

- None (all public theorems are invariant preservation, monotonicity, or
  trace-level replay rejection theorems).
