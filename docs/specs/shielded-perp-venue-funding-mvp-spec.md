# Shielded perpetual-venue funding with pfETH

## 1. Scope, guarantees and trust boundaries

**A successful private exit leaves public pfETH on Post Fiat.** The user still needs a burn, a proven WETH release and a venue credit before counting any margin. This specification follows one user, one whole note and one destination account at source revision `384b0bf2c`.

| Status | What a successful step establishes | What remains outside that step |
| --- | --- | --- |
| CODE · Ethereum vault | Exact scaled token deltas and a record of each obligation or payout | Correct token behavior, verifier configuration, owner availability to unpause and finality |
| CODE · Asset-Orchard | A spend authorized against a retained root moves value from the pool to a public account without publishing the note opening | Source anonymity, accuracy of the approval list, protection of wallet metadata and external delivery |
| CODE · delegated account | A signed, ordered batch completed its low-level calls | Economic success, safe calldata, independent relays and margin availability |
| SPEC ONLY · combined route | The wallet rules below define when to advance, hold or reconcile | No LIVE deployment, venue terms, end-to-end privacy measurement or guaranteed refund is asserted |

Assume honest ledger finality, sound proofs, pinned contract code and a wallet that protects keys, witnesses and the source-to-exit map. A watcher can match public amounts, timing, gas funding and return flows. A sponsor can retain requests. A venue sees its customer account. Treat an operator with the map as able to link both ends.

**Evidence boundary.** No test cited here runs this entire path. The WETH tests substitute fixed finality. The verifier tests exercise another asset. The Orchard tests exercise issued assets independently of the WETH contracts. The combined route below is a wallet acceptance specification.

## 2. Follow one principal

Use this route only when the chance to obscure which exit belongs to a public deposit warrants the extra waiting, proof costs and bridge exposure. Direct funding avoids those steps. An unusual amount can remove the entire privacy benefit.

```text
WETH locked → deposit finalized → spendable pfETH → shielded note
    → public pfETH at exit account → queued redemption → released WETH
    → venue deposit in transit → matched credit
```

Every arrow requires independent confirmation. A missing transition leaves the operation at its last confirmed state.

**F1 — Authorize the route (wallet policy).** Before sending, freeze the chain and genesis, route epoch, vault, token and code hashes, asset ID, pool, principal, recipient on each chain, venue account, collateral, margin mode, quote expiry, minimum credit, maximum spend, fee budgets and recovery account. Reject incomplete or changed terms. Keep the signed bytes and identifiers encrypted locally before broadcast.

Use the [configurable denomination amendment](shielded-funding-configurable-denomination-20260905.md). Parse a positive decimal ETH string with at most nine fractional digits into integer pfETH atoms `D`. Reject floats, missing amounts, excess digits and values above `2^64 − 1`. There is no default size. One pfETH atom represents 1,000,000,000 WETH wei. Reserve gas, proof costs and PFT separately.

**F2 — Lock WETH (CODE).** In `WETHBridgeVaultL1.depositV2`, let `O` be total obligations in atoms. Require an unpaused vault, `1 ≤ D ≤ 2^64 − 1 − O`, 1–256 recipient bytes and a nonzero 32-byte route binding. The vault checks length. The wallet must validate the actual destination. With `K = keccak256`, compute the 32-byte ID using standard Solidity ABI encoding.

```text
id = K(abi.encode("postfiat.erc20_bridge.deposit.v2", block.chainid,
       address(this), address(token), msg.sender, D,
       K(bytes(pftlRecipient)), nonce, routeBinding))
```

Reject a seen ID. Require successful transfer and an exact vault increase of `D × 10^9` wei. Mark the ID, add D to O and store the depositor, amount, recipient hash, route binding and nonce. Slot 0 holds O. Slot 1 is the record mapping. The event reveals the recipient text. Direct transfers create no deposit record.

**F3 — Mint and shield (CODE with stricter wallet acceptance).** The Post Fiat ledger calls each source-backed accounting partition a bucket. A trust line records an account's balance in an issued asset.

1. **Prove the deposit.** For the Ethereum WETH profile match `VaultBridgeDepositPropose` evidence to the F2 event and permanent record. The Ethereum ingress check compares `PfEthEthereumIngressPublicValuesV1` with the selected source route, policy, manifest, depositor, recipient and hash, amount, nonce, binding, deposit ID and evidence root. Substituting an arbitrary token fails with `ethereum_ingress_source_route_unsupported`. Require the ledger's finalized deposit state before claiming.
2. **Claim.** Submit `VaultBridgeDepositClaim` for D under the recorded policy. The claim checks finalization, expiry and amount. Where source series are active, match the route epoch and derived series. Require the original authorized recipient even where delegation is allowed. Reconcile the receipt, bucket and exact trust-line credit. An asset gate can route value to a hold. A hold is insufficient to shield. Never claim a second time to clear it.
3. **Shield.** Submit a validated `AssetOrchardIngressV2ActionPayload` with a signed transparent burn, matching asset, D, encrypted output and fresh commitment. The node checks pool identity, commitment uniqueness and entry permission. It executes the burn with the supplied delivery on a copy, adds the commitment and encrypted record, credits D to the pool and appends a new root. Both states commit after validation. On `duplicate_output_commitment` or `asset_orchard_ingress_burn_rejected`, no new note is created. Recover the opening locally and verify its value and commitment before counting it.

The ingress burn moves value into the pool. It creates no Ethereum withdrawal. Keep the source-to-note map off the relay.

## 3. Spend the note and release WETH

**F4 — Bind one exit (CODE).** Use pool `asset-orchard-v1`. The builder checks the note domain, asset ID and tag. Require `amount = note.value > 0` and `fee = 0`. No change output exists. The action schema stays `postfiat-asset-orchard-private-egress-action-v1` across verifier changes. Select `asset_orchard.private_egress.v3` when the sound-circuits gate is active and v2 before it. Archive replay exceptions grant no authority to submit an old proof after cutover.

| Action data | Decoded dimensions or binding |
| --- | --- |
| Pool domain, anchor, nullifier, randomized verification key | 32 bytes each. The anchor identifies a tree root and the nullifier marks a spent note. |
| Asset tag, amount, fee | Two 128-bit tag limbs and two unsigned 64-bit quantities |
| Exit binding | Two 32-byte Poseidon field encodings. Bind proof system, circuit, schema, pool, note version, chain, 32-byte genesis field, protocol version, pool domain, public recipient, asset, amount, fee, policy and disclosure hash. |
| Proof and spend authorization | Proof byte cap 1,048,576. Signature 64 bytes. Verify both against the selected action and domain. |

Recompute the binding from the supplied exit fields. Changing only the recipient can produce `asset_orchard_private_egress_exit_binding_mismatch` inside the verifier. The node maps ordinary verifier errors to `asset_orchard_private_egress_bad_payload`. A policy string commits to text. It cannot attest origin.

**F5 — Apply once (CODE).** Require the matching pool, a retained anchor and an unused nullifier. On trial state, credit the recipient through issued-asset policy, validate asset and NAV state, debit D from the pool, insert the nullifier and validate shielded state. Commit both copies together. The public balance increases by D, pool inventory falls by D and global issued supply stays constant. An `unretained_orchard_anchor`, `duplicate_nullifier` or failed credit leaves those effects unapplied.

**F6 — Burn and release (wallet policy and CODE).** The exit account signs `VaultBridgeBurnToRedeem` over its owner, issuer, asset, bucket, D, epoch, reserve packet hash and destination reference. Match that reference to the intended Ethereum account. Require the correct source series, adequate trust-line balance and outstanding bucket supply. Reject a duplicate redemption. Execution subtracts D from the owner and outstanding supply, adds D to the redemption queue with checked arithmetic and records the redemption. For example, outstanding 12 million and queued 2 million become 7 million and 7 million. A second debit of 8 million would exceed the bucket even if the account held enough elsewhere.

Wait for the accepted finalized burn. Track withdrawal and burn commitments independently. The vault calls its configured `verifyAndConsume`. When using `PFTLFinalityVerifierV1`, check bounded canonical public values, accepted receipt, program and route bindings, committee progression, known prior checkpoint, fresh proof and withdrawal identifiers and SP1 verification. Its field named `arbitrumChainId` must equal the configured ID **and** `block.chainid`. Verify the actual configuration before assuming Ethereum compatibility.

The unpaused vault requires a nonzero recipient, `1 ≤ D ≤ O` within uint64 and unused withdrawal **and** burn commitments. Subtract D, consume both and transfer exactly `D × 10^9` wei. Check both the vault debit and recipient credit. A revert rolls back this transaction, including nested verifier writes. It cannot undo the earlier burn. With honest WETH and no external drains, `balanceWei ≥ O × 10^9` is preserved because each successful deposit or payout changes both sides equally.

## 4. Deliver and reconcile (SPEC ONLY except F7)

**F7 — Authorize sponsored calls (CODE).** An externally owned account (EOA) on the selected execution chain may delegate to `ExitExecutorV1`. Verify the delegation separately. For `execute`, sign the EIP-712 batch in call order. Domain name `PostFiatExitExecutor`, version `1`, current chain ID, verifying account = EOA, salt = implementation address left-padded to 32 bytes. Each call binds target, uint256 value and the Keccak hash of calldata. The batch binds the hash of concatenated call hashes, uint256 nonce and uint256 deadline.

Require `block.timestamp ≤ deadline`, exact executor nonce and a 65-byte low-s signature recovering the account. The nonce increments before calls. A reverting call raises `CallFailed` and rolls back batch effects including the increment. A token returning `false` without reverting can still pass the low-level call. Inspect balances and receipts. A failed batch can leave delegation in place. Check the transaction nonce and executor nonce separately. The self-funded `executeSelf` path requires the account itself as caller.

**F8 — Require actual credit.** For Hyperliquid, F7 applies **only on Arbitrum**, after direct Ethereum delivery. For the Lighter example it applies on Ethereum. A shared sponsor funds the public Post Fiat exit account with a common PFT allowance for reserve and burn fees. A separate common ETH allowance covers the two direct Ethereum transactions for Hyperliquid. Never fund either from the source or reimburse through a user-specific address. Common funding still reveals service membership. Include sponsor records in the operator view.

Reserve capacity before entry. For the direct transactions, require the sum of each gas limit times its maximum fee per gas to fit the allowance. For example, 200,000 gas in total at a cap of 20 gwei requires 0.004 ETH **in addition** to 0.005 ETH principal. This illustrative upper bound alone is 80% of principal. Reject if it exceeds the approved subsidy. Reserve relay fees, proof charges and venue fees separately. No upper bound on finality or credit delay is assumed.

Apply the [route hardening rules](shielded-perp-venue-funding-privacy-hardening-20260905.md) with F1's selected denomination.

| Destination | Required before recognizing funds | Stop condition |
| --- | --- | --- |
| Hyperliquid core | From an undelegated, empty-code Ethereum EOA, unwrap and call the pinned Inbox directly. Follow the exact message to the same ordinary account on Arbitrum. There, authorize a bounded exact-output swap and native USDC deposit to the verified Bridge2 route. Match the venue credit to that account. | Aliased recipient, stale bound, wrong token, partial credit or unverified venue minimum. Retain any unspent ETH. |
| Lighter | Verify current asset, deposit tick, minimum, capacity and withdrawal support. For an ETH route, match the sponsored unwrap and deposit to the intended account and venue ledger entry. | Wrong asset, unrepresentable amount or missing account credit. A mock deposit proves no venue support. |
| Builder-deployed market | Excluded from the core quote. Separate admission must bind deployer, market, oracle, collateral, leverage, isolation and settlement rules. | Reject a halt or mismatched margin mode. No compensation from slashing is assumed. |

Public conversion exposes order size and execution risk. Never widen slippage automatically. Per asset, reconcile opening holdings plus confirmed inflows minus outflows and fees to closing holdings, including separately identified funds in transit. Record both legs of a conversion. On return, include realized profit or loss, withdrawals and dust. Keep residual funds under user control.

**F9 — Recover by evidence.** After a timeout, reload the operation and check the original deposit ID, note nullifier, burn and withdrawal commitments, final receipts, delegation, nonces and venue ledger. Resume at the first unconfirmed boundary only after reconciling earlier effects. Rebroadcast identical bytes only while valid and unconsumed. Freeze ambiguous or conflicting results. A missing venue credit after release requires a venue inquiry, never another burn.

## 5. Worked decisions

- **End to end, illustrative.** For 0.005 ETH, D = 5,000,000 and the vault receives 5,000,000,000,000,000 wei. Starting at 12,000,000 atoms owed, O rises to 17,000,000. After mint and shielding, F5 moves 5,000,000 atoms back to a public account. Only the later proven release restores O to 12,000,000. If a bounded conversion spends 0.0048 ETH for exactly 12 USDC, 0.0002 ETH remains before separate costs. With six decimals, a receipt for 11,999,999 atoms misses a 12,000,000-atom minimum by one. Only a matching credit clears the hold.
- **Rejected spends.** Requesting 3,500,000 atoms from that note returns `asset_orchard_private_egress_amount_mismatch`. Requesting all 5,000,000 with fee 1 returns `unsupported_asset_orchard_private_egress_fee`. Reusing a consumed burn with a different withdrawal ID still fails the vault's burn check if it reaches that check. Replaying a successful executor batch at nonce 7 when the stored nonce is 8 yields `BadNonce`.

### Privacy decision before exporting an exit (SPEC ONLY)

Use the selected denomination and venue under `funding-destination-denomination-v3`. Wait at least six hours after finalized shielding, then consider common hourly windows. Choose among eligible windows locally at random. After 48 hours prompt for continued waiting or explicit recovery. Waiting never waives the gate.

For each observer, construct the complete feasible histories. A history assigns eligible notes to observed spends without reuse, respecting creation time, retained anchor, asset, exact amount, venue, known ownership and spent status. Keep other denominations as constraints. Group destinations under common control. Condition on the target source making a completed funding exit. Public observations include gas and timing. The operator view additionally fixes known cover assignments and any shared relay records.

For weights w on histories h, the probability for cluster E is the sum of w(h) over histories assigning the target to E divided by total weight. Reject an empty set. For a reproducible sensitivity check, compare three cases.

- Give each feasible history weight 1. Eight destinations with one history each give a maximum of 1/8.
- Give the history consistent with a distinctive sponsor timestamp weight 2, the other seven weight 1. The maximum rises to 2/9. Fail even though the address count is unchanged.
- If seven are known cover exits, or seven use a different amount, the remaining destination has probability 1. A unique 0.005 ETH exit gains no protection from a hundred 1 ETH exits.

These are diagnostic models only. For authorization require a precommitted, validated set of timing, volume, ownership and cover likelihoods for the selected view. With no such calibration, return **inconclusive**. Require at least eight plausible clusters, no deterministic link and a maximum ≤ 1/8 under every selected model. Missing history, an unbounded approximation or data older than one hour blocks automatic submission. Show both views. Recheck at entry and before exporting any proof or retry, binding the decision to the payload, anchor, nullifier, destination, denomination, view, window and model versions. Never downgrade silently.

### Approved-set witnesses and trading status

**Activation.** `Genesis::for_new_chain` requires funding checks for pfETH from block 1. Omitting `shielded_funding` leaves that route closed. A configured policy, the ID `shielded-funding.v1` or any `association` on a private exit always requires the matching configured asset and both proofs. An explicit `venue` always requires a matching signed admission.

Only the deployed `postfiat-wan-devnet-2` genesis hash pinned in `crates/execution/src/shielded_funding.rs` retains the earlier pfETH rules for blocks 1–2,259. Its genesis omits `shielded_funding`. The archive contains legacy exits without associations at 959, 987 and 988 and burns without venue admissions at 972, 989 and 990. Their original Orchard and redemption checks still apply. From block 2,260 the unconfigured pfETH route is closed there too. The chain name and Orchard circuit schedule alone never select these rules.

**Before F5.** Pin the exact asset ID, DEX and market and two distinct Ed25519 keys in `Genesis.shielded_funding`. A pfETH exit without the matching configuration fails closed. Require policy `shielded-funding.v1` and the existing governed policy checks. Appendix [3], [Withdraw, stateRoot and ASPRoot constraints](https://github.com/0xbow-io/privacy-pools-core/blob/main/packages/circuits/circuits/withdraw.circom#L51-L73), uses two inclusion checks. Here the association tree contains approved note commitments. Its publisher signs the canonical JSON tuple of `postfiat.funding.association.v1`, genesis hash, execution height and root. A signature authenticates the set only.

Use `asset-orchard-private-egress-create --association-file approved.json` with the ordered `commitments`, target `height` and `root_signature` byte array. `crates/node/src/orchard_policy_actions.rs` · `create_asset_orchard_private_egress_with_association` generates two sound Asset Orchard egress proofs for the same note against the pool and approved tree. Put the second anchor, publisher signature, randomized verification key, proof and spend authorization in `association`. The verifier reuses the public nullifier and complete exit binding including asset, amount, destination, policy and disclosure. It substitutes only the second root and proof material. Both checks must succeed before credit or nullifier consumption. An excluded note cannot supply the second path. The public root, timing and exit value still affect privacy.

**Before F6.** Use `vault-bridge-burn-to-redeem-bundle --venue-file admission.json` with a signed `VenueAdmission` for the next height. `crates/node/src/vault_bridge_workflows.rs` checks the observation before emitting the bundle. Resolve the configured DEX index from `perpDexs` and market index from that DEX's current `meta.universe`. The venue observer must check availability and Appendix [2]'s [haltTrading control](https://hyperliquid.gitbook.io/hyperliquid-docs/hyperliquid-improvement-proposals-hips/hip-3-builder-deployed-perpetuals). Sign `postfiat.funding.venue.v1`, genesis hash, execution height and the complete redemption with its venue signature cleared. Reject stale or missing admission, wrong DEX or market, unavailable or halted trading, DEX zero, market index ≥ 10,000, overflow or a mismatch with the [HIP-3 asset ID formula](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/asset-ids) `100000 + 10000 × dex_index + market_index`. This occurs before the ledger burn. Validators consume signed evidence deterministically. The observer is responsible for its accuracy. A venue can still halt after signing.

`crates/execution/src/shielded_funding.rs` defines both signing messages. `crates/node/src/orchard_state_application.rs` · `apply_asset_orchard_private_egress_action_to_state` checks both proofs. `crates/execution/src/nav_vault_asset_execution.rs` · `apply_vault_bridge_burn_to_redeem` checks venue admission. Run `cargo test --release -p postfiat-privacy-orchard --lib shielded_funding` for the two-proof case. Additional regressions include `shielded_funding_authenticates_root_height_and_route` and `signed_live_market_required_before_burn`.

## 6. Rule → code → test

Paths start at `crates/`. Solidity files below are under `ethereum-contracts/`. These are component checks. F1 and F8–F9 are wallet requirements. For F3–F6 the following tests isolate individual transitions.

| Rule | Implementation | Focused test and limit |
| --- | --- | --- |
| F2 | `src/WETHBridgeVaultL1.sol` · `depositV2`, `_takeWeth` | `test/WETHBridgeVaultL1.t.sol` · `testOneEthDepositStoresOneBillionPfethAtoms`, `testDepositRejectsTotalPfethSupplyOverflow` |
| F3 · mint | `execution/src/nav_vault_asset_execution.rs` · `ensure_ethereum_ingress_public_values_match`, `apply_vault_bridge_deposit_claim_with_orchard_and_holds` | `execution/src/market_nav_execution_tests.rs` · `pfeth_ethereum_ingress_selects_only_the_weth_route`, `ethereum_backed_claim_grows_cap_and_converges_across_six_replicas` |
| F3 · shield | `node/src/orchard_state_application.rs` · `apply_asset_orchard_ingress_action_to_state` | `node/src/tests/asset_orchard_issued_tests.rs` · `asset_orchard_ingress_and_disclosed_egress_round_trip_issued_asset` |
| F4 | `privacy_orchard/src/asset_orchard_action_builders.rs` · `build_asset_orchard_private_egress_action_with_cutover` and `privacy_orchard/src/verify.rs` · `verify_serialized_asset_orchard_private_egress_action_for_execution` | `privacy_orchard/src/asset_orchard_circuit_tests.rs` · `private_egress_mock_prover_binds_note_to_public_exit_instance` and `verify.rs` · `legacy_vk_ids_are_archive_only_at_the_verifier_policy_boundary` |
| F4–F5 · proof schedule | `privacy_orchard/src/verify.rs` · `validate_asset_orchard_private_egress_vk_policy` | `node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs` · `builders_batch_wrappers_and_real_proof_differential_switch_at_cutover_height` uses real proofs |
| F5 | `node/src/orchard_state_application.rs` · `apply_asset_orchard_private_egress_action_to_state` | `node/src/tests/asset_orchard_issued_tests.rs` · `wan_devnet_invalid_asset_orchard_swap_proof_is_rejected_and_valid_swap_still_applies` lines 1436–1530 explicitly apply a private exit after the swap and assert spent status, exact credit and unchanged supply |
| F6 · queue | `execution/src/nav_vault_asset_execution.rs` · `apply_vault_bridge_burn_to_redeem` | `execution/src/core_asset_execution_tests.rs` · `vault_bridge_stage2_redeem_settle_requires_observed_withdrawal_execution` checks the later settlement boundary |
| F6 | `src/WETHBridgeVaultL1.sol` · `withdrawWithProof` and `src/PFTLFinalityVerifierV1.sol` · `_requireBindings` | `test/WETHBridgeVaultL1.t.sol` · `testDepositReplayAndWithdrawalReplayReject` uses fixed finality. `test/PFUSDCTier4.t.sol` · `testWrongVaultAndInvalidSP1ProofFailBeforeMutation` exercises the verifier on another route |
| F7 | `src/ExitExecutorV1.sol` · `execute`, `_digest`, `_run` | `test/ExitExecutorV1.t.sol` · `test_sponsored_unwrap_and_deposit_from_zero_gas_eoa`, `test_signature_bound_to_implementation`, `test_failed_call_reverts_whole_batch_with_reason` |

Reference [3] links to the 0xbow implementation. The named researchers describe the association-set idea separately from repository authorship.

## Appendix: Academic Literature & Standards

1. [Penumbra Protocol Specification: Shielded Pool & Batch Swaps](https://protocol.penumbra.zone/) — Penumbra Labs (2024).
2. [Hyperliquid HIP-3: Builder-Deployed Perpetuals](https://hyperliquid.gitbook.io/hyperliquid-docs/hyperliquid-improvement-proposals-hips/hip-3-builder-deployed-perpetuals) — Hyperliquid Labs (2025). See `haltTrading` and [Asset IDs, HIP-3](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/asset-ids).
3. [Privacy Pools Core Protocol (Association-Set ZK Compliance)](https://github.com/0xbow-io/privacy-pools-core) — Vitalik Buterin, Jacob Illum, Matthias Nadler, Fabian Schar, Ameen Soleimani / 0xbow (2024). See [Withdraw, lines 51–73](https://github.com/0xbow-io/privacy-pools-core/blob/main/packages/circuits/circuits/withdraw.circom#L51-L73).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] A shielded pool and batch swap protect different information | Bind a note to a specific exit and evaluate timing separately | `AssetOrchardPrivateEgressAction` and `private_egress_mock_prover_binds_note_to_public_exit_instance` | No venue batch clearing or private change output here |
| [2] Market controls and asset numbering | Signed height-specific venue admission before burn | `crates/execution/src/shielded_funding.rs` · `check_burn` | No margin or eventual credit guarantee |
| [3] Membership without revealing the deposit | Two proofs bound to the same nullifier and exit | `crates/node/src/orchard_state_application.rs` · `apply_asset_orchard_private_egress_action_to_state` | Approval policy and root availability depend on the publisher |
