# NAVCoin MetaMask round trip — Ethereum export

Active, 5 December 2026. The guest authenticates exports and checkpoint segments. The EVM entry points consume a proved export in the same transaction as its mint or expired-packet cancellation.

## Committee and checkpoint rules

1. Start at an independently authenticated, non-governance anchor with a known height, committee epoch and root, and no pending validator update. The contract stores the authority as Keccak-256 of the eight-byte big-endian epoch followed by Keccak-256 of the 48-byte committee root.
2. Verify finality, parent links and consecutive heights. Open each signed precommit payload hash with the chain ID, genesis, protocol version, batch kind, batch ID and exact archived payload text. The V2 witness supplies the terminal text in `target_payload_json` and interior text in each step's `governance_payload_json`.
3. End both receipt and checkpoint proofs on a non-governance block. A governance block containing a registry update must be interior. The old committee finalizes that block at height H and authorizes the update. The guest checks both registry roots, the old quorum's authorizations, the epoch increment and activation at H. It verifies the next block under the new committee. A delayed update stops the segment even when the prover omits transition metadata.
4. A new result must extend the current tip at a strictly greater height. Match the starting authority to the exact prior checkpoint. Store the resulting height and authority together. Relayers can retry a child submitted before its parent after the parent is accepted.
5. Multiple distinct receipts may use an already-recorded result at the same recorded height and authority. Each segment must still move forward from its own prior. Mint and cancellation share a checkpoint-independent receipt ID and the proof nullifier. A failed controller call rolls back consumption and checkpoint changes.

[Guest](../../../crates/pftl_uniswap_proofs/src/v2.rs) · [Verifier](../../../crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol) · [Primary controller](../../../crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol)

## For the consensus owner

May the bridged chain include a registry update at H with activation at A > H? If so, does the old committee certify A and the new one first certify A+1, and which authenticated state commits to the pending update at intermediate checkpoints? The node applies due updates during commit and describes the signing boundary at A+1. The shared finality verifier requires activation at the governance block itself. See `crates/node/src/block_replay_wallet.rs:1775`, `crates/node/src/mempool_proposals.rs:4389` and `crates/pfusdc_proofs/src/lib.rs:529`.

This guest admits immediate rotations only. Confirm the intended chain's activation policy, archive availability, and that a non-governance endpoint is reachable within the 64-interior-block witness limit before wiring a route. If delayed activation is required, the proof statement and checkpoint state need an authenticated pending-update rule.

## Qualification

- [x] Verify a signed export with 10020/9980 multipliers, reject fee mismatches, and preserve its ID at a later signed checkpoint. [Rust tests](../../../crates/pftl_uniswap_proofs/src/tests.rs)
- [x] Verify five-vote finality certificates from six-member committees across an epoch 7 → 8 rotation and its child. Reject a governance endpoint, a relabeled header, invalid governance authorization, insufficient, duplicate, unsorted or unknown votes, a delayed update and a signed height gap. [Fixtures](../../../programs/pftl-uniswap-receipt-v2/fixtures)
- [x] Reproduce the ELF in independent build directories. Derive its verification key from the ELF and match the Solidity constant. Execute the receipt, rotation and child on the SP1 CPU backend and compare each output byte with its Foundry fixture. [Program identity](../../../programs/pftl-uniswap-receipt-v2/program-info.json)
- [x] Read both token/controller bindings and both mint pause flags on the Ethereum fork. Open the Python report in NAV Markets and compare the displayed rows with the JSON. [Fork report](../../assets/navcoin-export-fork.json) · [Interface](../../assets/navcoin-export-fork.png)
- [ ] Verify final-key receipt, checkpoint and rotation Groth16 proofs on the concrete EVM verifier with corrupted-proof, changed-output, wrong-key and wrong-selector controls.
- [ ] Rehearse mint, expired cancellation through the source refund, and burn through the return import with real proofs in isolation.
- [ ] Close coverage of the four unreported Schwab liability categories, withdrawal-authority restriction, and redemption beyond the posted reserve.

The [Foundry suite](../../../crates/ethereum-contracts/test/PFTLReceiptFinalityVerifierV2.t.sol) uses a proof double. It exercises constructor pins, checkpoint call order, mint and cancellation replay, the refund event, rollback, and a controller that stays paused past the deadline. Final-key Groth16 proof count is zero. [Reproduction commands](../../navcoins/pftl-tools.md#local-ethereum-export-checks)
