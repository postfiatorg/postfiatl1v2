# NAVCoin MetaMask round trip — Ethereum export

Active, 5 December 2026. The guest authenticates exports and checkpoint segments. The EVM entry points consume a proved export in the same transaction as its mint or expired-packet cancellation.

## Committee and checkpoint rules

1. Start at an independently authenticated, non-governance anchor with a known height, committee epoch and root, and no pending validator update. The contract stores the authority as Keccak-256 of the eight-byte big-endian epoch followed by Keccak-256 of the 48-byte committee root.
2. Verify finality, parent links and consecutive heights. Open each signed precommit payload hash with the chain ID, genesis, protocol version, batch kind, batch ID and exact archived payload text. The V2 witness supplies the terminal text in `target_payload_json` and interior text in each step's `governance_payload_json`.
3. End both receipt and checkpoint proofs on a non-governance block. A governance block containing a registry update must be interior. The old committee finalizes that block at height H and authorizes the update. The chain signs those two with different committee numbers, and the guest requires that difference:
   - The consensus-v2 domain of the block at height H carries one more than the registry updates activated below H (`crates/node/src/block_replay_wallet.rs`, block certificate replay).
   - A Foundation authorization for an update proposed in that block carries the count of registry updates activated below H, without the leading one (`crates/node/src/governance.rs`, `sign_validator_registry_update_authorization`). The chain's own check requires the same (`crates/node/src/consensus_artifacts.rs`, `verify_signed_governance_batch`).

   The guest also checks both registry roots, the old quorum's authorizations, the epoch increment and activation at H, and that the block holds no other governance action. It verifies the next block under the new committee. A delayed update stops the segment even when the prover omits transition metadata.
4. A new result must extend the current tip at a strictly greater height. Match the starting authority to the exact prior checkpoint. Store the resulting height and authority together. Relayers can retry a child submitted before its parent after the parent is accepted.
5. Multiple distinct receipts may use an already-recorded result at the same recorded height and authority. Each segment must still move forward from its own prior. Mint and cancellation share a checkpoint-independent receipt ID and the proof nullifier. A failed controller call rolls back consumption and checkpoint changes.

The shared finality verifier has two rules for the authorization number. `verify_pftl_finality_segment_v1` and every entry point built on it keep their rule, which expects the block's own number. The V2 export guest passes `RegistryAuthorizationEpoch::ActivatedBelowProposal` on both of its paths.

Guest `crates/pftl_uniswap_proofs/src/v2.rs` · verifier `crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol` · primary controller `crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol` · shared verifier `crates/pfusdc_proofs/src/lib.rs`

## How the rotation fixtures are made

The rotation fixtures are recordings of the chain's own code. The network test in `crates/node/src/main_parts/tests/pftl_uniswap_export_rotation_tests.rs` runs six validators on the real transport. It rotates keys through the node's governance commands (`create_validator_registry_update`, `sign_validator_registry_update_authorization`, `assemble_signed_validator_registry_update`) and exports checkpoints with `pftl_uniswap_checkpoint_proof_input_v2`. It reads both committee numbers back from what the chain signed, checks that every block replays, and checks that the guest accepts. It fails if the chain changes either number or the guest changes its rule.

| Input | Made by | State |
| --- | --- | --- |
| `rotation.json`, `rotation-child.json`, `delayed-update.json`, `delayed-update-after.json`, and the two Foundry rotation outputs | Chain run, exported by the node | Converted in this round |
| Swapped or relabelled interior block, relabelled amendment block, governance endpoint, invalid votes, delayed update applied early or skipped | Changes to the chain recordings that need no signature | Converted in this round |
| Wrong authorization number, another action beside the update, damaged authorization signature | Hand-signed witness in the shared verifier's tests, because the chain will not sign any of them | Flagged. Negative cases only, and each is tied to the chain's rule by the recordings |
| `export.json`, `later-block.json`, `gap-block.json`, and the Foundry export output | Hand-built. One validator, a synthetic chain ID, no export on a certified chain | Flagged. The node now packs receipts, and `pftl_uniswap_export_receipt_tests.rs` runs exports on a certified chain, but these files are still the hand-built ones. See the exporter gate below |
| Hand-built helpers in the shared verifier's other tests, and the fixtures of the other guests built on it | Hand-built with the first guests' number | Flagged. Left as they are with the V1 rule. This round did not audit the other guests' fixtures |

A hand-built recording can agree with a guest and still differ from the chain. That is how the first rotation fixture carried the wrong authorization number. Only a run of the chain's own code rules it out.

## For the consensus owner

Four questions on the bridged chain's validator-rotation policy. They need written answers before deployment.

1. Are delayed-activation updates, with activation at A greater than the proposal height H, prohibited on the bridged chain? If they are allowed, the guest and the checkpoint state must be extended to carry pending updates across H to A before deployment.
2. Does the bridged chain stay in Foundation governance, with `signed_authorizations`, or can it activate Cobalt governance authority? A registry update under Cobalt governance carries a `cobalt_decision_certificate` instead, and this guest does not read one.
3. Are single-action governance batches guaranteed for registry updates? This guest stops at a registry update that shares its block with another governance action.
4. Is the full archived `payload_json` retained, and can every segment reach a non-governance block within the 64-interior-block and 1 MiB per-step bounds?

This guest admits immediate rotations in Foundation governance only. Confirm the intended chain's activation policy, archive availability, and that a non-governance endpoint is reachable within the 64-interior-block witness limit before wiring a route. If delayed activation is required, the proof statement and checkpoint state need an authenticated pending-update rule. On a local network the old committee certified the activation block and the new committee certified the next one, and the node's exporter refused to carry that change.

## Gates

The list below is the second independent review's list of what must be true before anything is deployed or unpaused, unchanged in substance.

**Before this pull request merges**

- [x] Fix OPEN-1. The guest now checks the governance authorization's committee epoch against the chain's rule, one below the committing block's consensus-v2 domain epoch, without changing the rule of the shared verifier's other callers. The six-validator rotation fixture is regenerated by the chain's own code, with the rotation block at domain epoch 7 and its authorizations at 6. The guest is rebuilt reproducibly, and `program-info.json`, the Solidity key and the Foundry outputs are updated.
- [x] Fix OPEN-2. A Rust test swaps the text and relabels the batch kind of an interior block that has no transition, and it fails when the payload check is removed.
- [ ] Pass an independent re-check of the rebuilt ELF, the re-pinned key and both fixes.

**Before the verifier is deployed or any controller is wired**

- [ ] Obtain written confirmation from the consensus owner on the four questions above: whether delayed-activation updates are prohibited (if allowed, extend the guest and checkpoint state to carry pending updates across H to A); whether the chain stays in Foundation governance or may activate Cobalt governance authority (which this guest does not read); whether single-action governance batches are guaranteed for registry updates (a mixed batch stops this guest); and whether full archived `payload_json` is retained and every segment can reach a non-governance block within the 64-interior-block and 1 MiB per-step bounds.
- [ ] Confirm that the fix in the shared verifier is the intended one for the chain, and which guests besides this one are built on `postfiat-pfusdc-proofs`. Its other entry points keep the rule that expects the block's own number.
- [ ] Real Groth16 proof gate. Generate real 356-byte SP1 v6.3.1 Groth16 proofs for the final key, on the exact reproducibly built ELF that matches `program-info.json` and the Solidity `programVKey`, covering three inputs: a finalized `Receipt` export with 1,312 public bytes, a finalized `Checkpoint` with 384 public bytes, and a chain-format multi-validator rotation `Checkpoint` with its post-rotation child. Verify all of them on an Ethereum fork through the exact target: an immutable, ownerless, concrete SP1 v6.3.1 `SP1VerifierGroth16`, pinned by `sp1VerifierRuntimeCodeHash` and `bytes4(VERIFIER_HASH()) == sp1ProofSelector`, with proxies and `SP1VerifierGateway` excluded. Call `verifyAndMint`, `verifyAndCancelExpired` and `advanceCheckpoint`. Pass all four negative controls against that verifier: a proof with one byte corrupted, one byte of altered public values with an otherwise valid proof, a valid proof for a different `programVKey`, and a valid proof with an altered four-byte selector. Each must revert. Archive the verifier address, `sp1VerifierRuntimeCodeHash`, `sp1ProofSelector`, `proof-report.json` and the passing fork transcript before ticking the Groth16 box below.
- [ ] L1 V2 witness exporter and constructor pin audit. Build and verify the L1 V2 witness exporter, which fills `target_payload_json` and every interior step's archived `governance_payload_json`. Both halves are built and run on a local network (`pftl-uniswap-export-proof-input`); no deployed chain has run them, and the guests do not yet accept a chain with a validator profile. For L1 route registration and every epoch advance, derive `route_config_digest = export_route_config_digest(base, issue_bps, redeem_bps)` and pin `keccak256(base)`. Independently verify every constructor parameter: the concrete `sp1Verifier`, `sp1VerifierRuntimeCodeHash` and `sp1ProofSelector`; a non-governance `ancestryAnchorCommitment` and `ancestryAnchorHeight` with no pending registry update; `initialAuthority`; `baseRouteConfigCommitment`; the chain, route and asset commitments; `controller`; `wrappedToken`; and `wrappedTokenRuntimeCodeHash`.
- [ ] Non-A666 launch cap reconciliation. Before deploying for any token other than A666, such as wBMNRC or B23, reconcile the A666 launch parameters that the primary market contract fixes: the 2,000,000e6 supply cap, the 250,000e6 packet cap and six decimals.

**Before any wrapped token is unpaused**

- [ ] Close all three economic release gates: coverage of the four unreported Schwab liability categories, the withdrawal-authority restriction, and redemption beyond the posted reserve.
- [ ] Rehearse three flows with real proofs in isolation, without touching the paused production controllers: a real-proof mint; an expired cancellation bridged end to end through an actual Ethereum receipt MPT proof and a BFT `EthereumFinalizedCheckpointV1` into L1 `verify_source_refund`; and the Ethereum `burnForPftlReturn` bridged into the L1 return import.

## Qualification

- [x] Verify a signed export with 10020/9980 multipliers, reject fee mismatches, and preserve its ID at a later signed checkpoint. The export fixture is hand-built. Rust tests: `crates/pftl_uniswap_proofs/src/tests.rs`
- [x] Rotate keys on a six-validator network through the node's governance commands. Read both committee numbers from what the chain signed, and check that the guest accepts the crossing, its child, seven rotations in one segment, the first block after a delayed activation, and an interior governance block that carries only an amendment. Network test: `crates/node/src/main_parts/tests/pftl_uniswap_export_rotation_tests.rs`
- [x] Refuse a governance endpoint, a swapped or relabelled interior block, invalid votes, a delayed update applied early or skipped, a wrong authorization number, another action beside the update, and a damaged authorization signature. Fixtures: `programs/pftl-uniswap-receipt-v2/fixtures`. Shared verifier tests: `crates/pfusdc_proofs/src/tests.rs`
- [x] Reproduce the ELF in two independent build directories. Derive its verification key from the ELF and match the Solidity constant. Execute the export, the rotation and the child on the SP1 CPU backend and compare each output byte with its Foundry fixture. Program identity: `programs/pftl-uniswap-receipt-v2/program-info.json`
- [x] Read both token/controller bindings and both mint pause flags on the Ethereum fork. Open the Python report in NAV Markets and compare the displayed rows with the JSON. [Fork report](../../assets/navcoin-export-fork.json) · [Interface](../../assets/navcoin-export-fork.png)
- [ ] Verify final-key receipt, checkpoint and rotation Groth16 proofs on the concrete EVM verifier with corrupted-proof, changed-output, wrong-key and wrong-selector controls.
- [ ] Rehearse mint, expired cancellation through the source refund, and burn through the return import with real proofs in isolation.
- [ ] Close coverage of the four unreported Schwab liability categories, withdrawal-authority restriction, and redemption beyond the posted reserve.

The Foundry suite in `crates/ethereum-contracts/test/PFTLReceiptFinalityVerifierV2.t.sol` uses a proof double. It exercises constructor pins, checkpoint call order, mint and cancellation replay, the refund event, rollback, and a controller that stays paused past the deadline. Final-key Groth16 proof count is zero. [Reproduction commands](../../navcoins/pftl-tools.md#local-ethereum-export-checks)
