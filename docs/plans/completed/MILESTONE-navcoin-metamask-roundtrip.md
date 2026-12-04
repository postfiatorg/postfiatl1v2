# NAVCoin MetaMask round trip — Ethereum half

Local and fork qualification, 4 December 2026. The signed export fixture uses a synthetic committee. The Foundry tests exercise the controller's mint body with authenticated guest output supplied by a test double at the SP1 call boundary.

## 1. Committee ancestry

- [x] Pin the guest key, initial checkpoint, height and starting committee authority in the [Ethereum verifier](../../../crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol). The authority commits to the committee epoch and root.
- [x] Verify the proof before decoding either public-values tuple. Check the SP1 runtime hash on each call.
- [x] Derive the signing committees from the [verified segment](../../../crates/pftl_uniswap_proofs/src/v2.rs). Verify block links and heights, finality signatures and any supported committee transitions.
- [x] Compare the proved starting authority with the authority registered for the exact prior checkpoint. Reject a different committee even when the claimed output is nonzero.
- [x] Require a segment commitment and nonzero authorities.
- [x] Keep the trust parameters free of owner setters.
- [x] Exercise a changed committee, unknown prior, absent segment and a genuine prior paired with an unproven result. See the [guest tests](../../../crates/pftl_uniswap_proofs/src/tests.rs) and [contract tests](../../../crates/ethereum-contracts/test/PFTLReceiptFinalityVerifierV2.t.sol).

## 2. Checkpoint ordering

- [x] Store the current tip and authenticated authority for each canonical checkpoint.
- [x] Require a new checkpoint to extend the current tip at a strictly greater height. Multiple distinct receipts may use an already-recorded result with the exact recorded height and authority.
- [x] Test forward progress, equal and below-tip rejection, unknown or invalid ancestry and preservation of the tip on failure in the contract tests.

## 3. Receipt replay and minting

- [x] Derive a checkpoint-independent identifier from the source packet in the guest.
- [x] Bind the source chain and genesis, route, destination chain, controller, token, recipient and amount.
- [x] Verify, consume and call the [primary controller](../../../crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol) in one transaction. Its acceptance query succeeds only during that packet's mint. A token revert rolls back controller and verifier writes.
- [x] Test immediate replay, a second signed checkpoint with the same source packet, destination and amount mutations, a planted record in a different verifier and retry after a failed mint.

## 4. Guest and route configuration

- [x] Hash the base configuration digest and both fee multipliers into the 48-byte route digest. Validate the finalized receipt, route state, policy and mint packet against that digest.
- [x] Rebuild the [SP1 guest](../../../programs/pftl-uniswap-receipt-v2/build.sh) in two independent build directories and record its [ELF digest and verification key](../../../programs/pftl-uniswap-receipt-v2/program-info.json).
- [x] Pin that key as a constant in the verifier.
- [x] Execute a signed 10020/9980 export. Reject a different base digest and a change to either multiplier. The Solidity integration test decodes the same public bytes and mints the committed amount in local EVM state.

## 5. CLI and interface

- [x] Run the [Python fork check](../../../scripts/navcoin-verify-export.py) from SP1 guest execution through the contract checks.
- [x] Open its JSON in the existing NAV Markets interface. See the [captured result](../../assets/navcoin-export-fork.png).
- [x] Read both token/controller bindings and both mint pauses at Ethereum fork block 26560130. Both mint pauses returned true. The [block hash and read results](../../assets/navcoin-export-fork.json) are recorded with the checks.

## 6. Close-out

- [x] Document the [build and run commands](../../navcoins/pftl-tools.md#local-ethereum-export-checks).
- [x] Retire this local milestone into completed plans.
- [x] Retain the signed fixture, focused regressions, pause results and interface evidence. A fresh Groth16 proof for this guest remains open.

## Anchor pinning

The 12 November journal ended with a staged batch for slot 15634944 and no inclusion receipt. Later main-branch fixtures record a different committee-bound anchor at slot 15641856 and an accepted epoch-11 activation at height 1256. The [governance batch](../../../programs/pfusdc-eth-mainnet-ingress/tests/fixtures/block-1256-governance.json) and [accepted receipt](../../../programs/pfusdc-eth-mainnet-ingress/tests/fixtures/block-1256-receipt.json) describe that historical activation. No anchor or governance action is part of the export check.

## Not claimed by this milestone

The three economic release gates remain open: coverage of the four unreported Schwab liability categories, withdrawal-authority restriction, and redemption beyond the posted reserve. No end-to-end mainnet withdrawal is claimed. The work supplies local qualification evidence for independent review.
