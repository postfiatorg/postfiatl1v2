# pfUSDC on Arc — from deposit to claim or refund

## 1. What a deposit proves

**Source rules for Arc Testnet (chain 5,042,002).** A successful deposit locks tokens in an Arc vault. To credit the holder on Post Fiat, someone must prove the event, get the proof admitted, finalize the record and claim it. Each step can succeed while the next one fails.

| What you have | What it establishes | What to check next |
| --- | --- | --- |
| Arc receipt | A candidate deposit log | Prove the block, receipt and successor validator set (§2). |
| Verified proof | A particular vault emitted that log in a block signed by a particular set | Check that Post Fiat trusts that set for this block and accepts this route (§3). |
| Pending or finalized record | Post Fiat admitted the deposit | Check expiry, supply capacity and whether a claim already consumed it (§4). |
| Cancelled record | The claim path is closed | Prove the rejection back to Arc before expecting a refund (§5). |

A **route** binds a source chain, vault and token to a governed policy. Its **pin** is Post Fiat's stored Arc block height, hash and validator-set commitment for the next block. A commitment is a 32-byte digest of the ordered validator list. The **guest** is the program whose execution the SP1 proof certifies.

Trust begins with the governance-approved route, initial pin and verification keys. It also requires sound proof verification, honest Arc quorum behavior, correct vault and token behavior, and Post Fiat finality. A prover can construct a consistent list of its own keys. Only a match to independently trusted state gives those keys authority. The guest authenticates the registry code and the log emitter's address. It does not re-prove vault and token code at every deposit.

This is a source reference. It makes no **LIVE** claim about deployment, mainnet compatibility, available provers, cost or completion time. New direct-ingress vaults support a timed refund for deposits that never reach admission. Expiry alone cannot unlock the vault. Post Fiat must permanently exclude the deposit first (§5). Existing deployments retain their original rules.

## 2. Build the Arc proof

Two roots in the same signed header answer different questions. The receipts root authenticates the deposit. The state root authenticates who may sign next.

### R1. Bound the witness and identify the block

Require schema `postfiat.pfusdc.arc_ingress_witness.v2`, chain 5,042,002, nonzero route ID and positive amount in token base units (atoms). Apply these inclusive limits before checking the proof.

| Input | Allowed size |
| --- | --- |
| Current validators, next validators, active registry entries and signatures | 1–256 each. Each signature is 64 bytes. |
| Encoded header and receipt | 1–65,536 bytes and 1–1,048,576 bytes respectively |
| Each receipt, account or storage trie proof | 1–64 nodes of 1–16,384 bytes each |
| Registry storage proofs | 1–1,282. All registry account and storage nodes together may occupy at most 16,777,216 bytes. |

Decode exactly one RLP header. Reject trailing bytes, a different computed block hash or a different height. RLP is the byte encoding used here for the header and trie keys.

### R2. Authenticate the signing power

Use Keccak-256 throughout this section. BE and LE denote unsigned big- and little-endian integers with widths in bits. Concatenate raw bytes in the indicated order. ASCII literals omit quotes and terminators.

1. Derive each address from the **first** 20 bytes of the hash of the 32-byte Ed25519 public key. Require unique addresses and positive voting power. Sort by descending power, then ascending address. Reject a witness supplied out of order.
2. Hash ASCII `PFTL-ARC-VALIDATOR-SET-V1`, BE64(chain), BE32(count), then each address, key and BE64(power). Require equality to the input commitment.
3. Reject unknown or duplicate signers. Strictly verify each Ed25519 signature over the following 75 bytes. The chain ID enters the set commitment separately.

| Byte offsets, inclusive | Contents |
| --- | --- |
| 0–16 | Byte 1, LE64(height), LE32(37), LE32(42) |
| 17–36 | Signer's 20-byte address |
| 37–41 | Byte 1, LE32(round) |
| 42–74 | Byte 1, block hash |

4. Use checked unsigned 128-bit arithmetic. Require `3 × signed power > 2 × total power`. For powers 4, 3 and 2, signatures from 4 and 2 give 18 = 18 and fail with `SubQuorum`. Signatures from 4 and 3 give 21 > 18. Repeating the 4-power signature fails with `DuplicateSigner`.

### R3. Prove one log

Verify inclusion of the exact receipt bytes at the nibbles of RLP(transaction index) under the receipts root. Index zero uses byte `80` in hex. Decode the entire EIP-2718 receipt, require success, then select the log by its index **inside that receipt**. Require the vault as emitter and validate the `ERC20BridgeDepositedV2` event.

Compare the event's vault, token, chain, amount, route binding, nonce, recipient hash and deposit ID to the witness. Chain and amount must fit unsigned 64-bit integers. Hash the recipient string bytes and compare with the recipient hash. Recompute the ID using Solidity ABI parameter encoding with a dynamic string, two uint256 values, three addresses and three bytes32 values in this order.

```text
keccak256(abi.encode(
    "postfiat.erc20_bridge.deposit.v2", chainId, vault, token, depositor,
    amount, recipientHash, nonce, routeBinding
))
```

A valid log at another contract fails even with matching data. A storage proof for the vault cannot replace receipt inclusion.

### R4. Prove the next set even when it stays the same

Require a registry proof under this header's state root. Missing evidence returns `RotationProofUnavailable`. Verify the registry at `0x3600000000000000000000000000000000000002` and the implementation named by its ERC-1967 slot. Require the slot's first 12 bytes to be zero. Check both account code hashes against the guest constants at `programs/pfusdc-arc-ingress/src/lib.rs:27–35`.

Use the hash of each address for account paths and the hash of each 32-byte slot key for storage paths. Prove an RLP value for nonzero storage and absence for zero. Require the exact expected slots with no duplicates. For N active entries, two slots hold the implementation and count. Each entry contributes its registration ID, status 2, key-length word 65, public key and power. IDs must be unique and nonzero.

Check every derived address for agreement and uniqueness. Remove zero-power entries, sort as in R2 and require exact equality with the nonempty next list. Recompute its output commitment. A prover cannot suppress a rotation by copying the input digest.

## 3. Decide whether Post Fiat can admit the proof

### R5. Bind the proof to the proposal

Check the registered asset, its source policy, the recomputed evidence root and an expiry strictly above the current Post Fiat height. Require the dedicated Arc proof kind. At proposal, recompute the proof and public-value hashes and verify the bounded SP1 Groth16 proof with the profile's verifier. Decode exactly **314 bytes** of public output, distinct from the private witness.

| Offsets, inclusive | Fields in byte order |
| --- | --- |
| 0–25 | ASCII `PFTL-PFUSDC-ARC-INGRESS-V1` |
| 26–105 | Route ID (32), chain (8), vault (20), token (20) |
| 106–209 | Deposit ID (32), amount (8), recipient hash (32), nonce (32) |
| 210–313 | Block hash (32), height (8), input commitment (32), output commitment (32) |

All three integers are positive BE64. Match the first nine fields after the prefix through block hash to the proposal evidence. A difference gives `pfusdc_arc_ingress_public_values_mismatch`. Use height and both commitments in R6. Require a governance pin for the policy and match chain, vault, token and route to it.

### R6. Decide by Arc height

Before `vault_bridge_deposit_liveness_v1`, require a strictly higher block signed by the pinned set. Historical liveness routes without `validator_era_floor` retain exact rotation checks and require the current set on both sides of any other lower block.

For a new route, set `validator_era_floor` to the bootstrap height in the signed v2 amendment. Liveness must be active. The floor is exclusive and committed as tag 20. Together with the ordered rotation ends it encodes a bounded interval table. Each closed era runs from the previous end plus one (initially floor plus one) through its rotation block. Its signing set is the rotation input. The next interval uses the rotation output. Require strictly increasing ends no higher than the pin, linked commitments and agreement with the pinned transition. Reject heights at or below the floor before lookup.

| Proven height relative to pin | Required evidence | Change on admission |
| --- | --- | --- |
| Higher | Input equals pinned set | Install height, hash, input and output. Close an era only when sets differ. |
| Equal | Same hash, recorded input and pinned output | None |
| Lower, at a retained rotation end | Exact saved hash, input and output within the lookback | None |
| Other lower height | Exact ordinary header recorded during forward progress, with both sets equal to that era’s signing set | None |

**Expiry.** Require `pin − height ≤ 256` for every historical proof, including a rotation end. Commit the ordered ordinary header pins with tags 21 and 22. Advance only from the pinned output. Never fill a skipped height retrospectively. Evict expired hashes and anything at or below the exclusive floor. Closing a 65th era moves the floor to the end of the oldest retained era. Reuse of a validator key cannot reopen a discarded interval. R10 uses the same checks.

**Example.** Bootstrap at 90 with A. Observe 99 under A, rotate A → B at 100 and B → C at 110. Only the observed hash at 99 and the recorded transition at 100 qualify. An unseen 101 fails even with B signatures. At 356 the transition at 100 still qualifies. At 357 it expires.

The EVM consumer [PfUsdcArcIngressVerifier](../../crates/ethereum-contracts/src/PfUsdcArcIngressVerifier.sol) pins the SP1 verifier runtime, program key, route and bootstrap. It verifies the same 314-byte ingress journal, advances from the current set and retains transition hashes keyed by height modulo 257. Historical admission checks the exact hash, age and rotation distance. A deposit ID can succeed only once. This consumer is separate from the source vault's custody and refund methods.

## 4. Follow one deposit on Post Fiat

**R7. Keep the deposit single-use.** Reject a repeated ID for the same asset except for R9. With liveness active, also reject another asset using that ID when policy hash, route binding **or** source domain matches. A cancelled route-binding/ID pair is permanently excluded. A different transaction hash cannot create new backing.

**R8. Separate admission, finalization and credit.**

| Step | Conditions and effect |
| --- | --- |
| Propose | On successful checks write a pending record keyed by asset and evidence root. Commit any pin advance with it. No holder credit yet. |
| Finalize | Require pending status and the pinned policy. Check the stored proof kind and commitments. The Arc path relies on verification at proposal and skips the observer challenge delay. Write finalized status and height. |
| Claim | Require finalized status, matching policy, the exact recipient and full amount. Require a holder distinct from the issuer. Check supply, recipient eligibility and applicable holds. Success counts backing and creates a claim allocation. Use that allocation to detect consumption even if the record still says finalized. |

For source-series claims the route epoch must be positive and reproduce the binding. It selects the asset series credited. Before activation require epoch zero. A credit subject to a hold may remain unavailable to spend.

**R9. Check expiry at both finalization and claim.** Reject heights above expiry or, for a positive snapshot age, above submission height plus that age. Reject addition overflow. With liveness active, a stale, unclaimed pending or finalized record can be replaced in place. Require the same evidence and root, no claim allocation and a fresh expiry. The age-based renewal test requires the same policy and a representable deadline.

Reverify the submitted proof. If policy, proof kind and public-values hash match the admitted record, check the route without repeating R6 or moving the pin. Otherwise apply R6. This exception cannot admit a first deposit.

**Worked claim.** The repository fixture `docs/evidence/arc-mvp-20260828/arc-ingress-execute/public-values.bin` decodes to Arc height 59,335,780, amount 1,000,000 and equal input and output sets. Appending one zero byte fails R5. For an illustrative Post Fiat submission at 500, expiry 530 and maximum age 20, finalization at 501 and a full claim at 520 pass the time checks. A claim for 999,999 fails the amount check. If still unused at 521, the record needs renewal despite the 530 expiry.

## 5. Recover without double payment

**R10. Advance a missing rotation without a deposit.** Once `pfusdc_arc_recovery_v1` activates, use the separate `arc-header-sync-v1` verifier. The guest checks the header, quorum and registry. Its output is ASCII `PFTL-PFUSDC-ARC-HEADER-SYNC-V1` followed by 112 bytes for BE64(chain), BE64(height), hash, input and output. Require the route epoch's chain, higher height and pinned input. Unchanged-set sync requires liveness too. Sync mints nothing. A deposit proof cannot stand in for a sync proof.

**R11. Close the claim path.** For an admitted, unused deposit, omit `unadmitted` from `arc_deposit_cancel_v1`. Require active recovery, an active positive bridge exit root activation height and a refund-enabled route. Require pending or finalized Arc evidence. Reject another admission of the same route and ID, a claim allocation or backing already counted. The recorded recipient may abandon the claim. Any other submitter needs `issued_supply_cap_exceeded` or `issued_supply_overflow` from the claim supply calculation. For instance, adding 1,000,000 to 9,000,000 fits a 10,000,000 cap. A relayer cannot cancel on that basis. Lower the cap to 9,999,999 and the same addition exceeds it. Cancellation writes `cancelled` and the cancellation height, blocking both claim and renewal.

For **non-admission**, enable both the era floor and `deposit_refunds_enabled` on a route bound to the new vault runtime. The same recovery and exit-root gates apply. Anyone can submit `arc_deposit_cancel_v1` with `unadmitted` set to the deposit evidence and its matching `evidence_root`. Use a fresh unpredictable nonce when depositing. The first transaction checks the route and R3 preimage and records `arc_exclusion_requested`. This notice proves no receipt, creates no backing and requires no historical trie. A full admission can replace it, even with a different transaction locator.

At or after the notice height plus **100,800 Post Fiat blocks**, resubmit the notice. If any asset already admitted the route and ID, or the deposit was counted or claimed, exclusion fails. Otherwise write terminal `arc_excluded`, blocking all future admission and renewal. Execution order resolves a race with admission. Only the terminal record enters the voted exit root, at its finalization height.

**R12. Repay the original Arc depositor.** A direct deposit stores `depositExpiresAt[id] = block.timestamp + 7 days`. Starting at zero, the vault emits each new accumulator value `keccak256(abi.encode("PFTL-ARC-DEPOSITS-V1", previous, id, expiresAt))`. This ordered hash supports auditing. R3 still needs receipt inclusion.

Anyone can relay a finalized Post Fiat rejection proof. The existing 130-byte leaf keeps the profile hash and deposit ID. For admitted cancellations, `refundRejectedDeposit` requires the original route binding. For exclusions, `refundExpiredDeposit` requires `keccak256("PFTL-ARC-TIMEOUT-V1" || 0x00 || routeBinding)` in that field and a vault timestamp at or after expiry. The independent clocks cannot substitute for each other. Both calls share the refund flag, pay only the stored depositor and revert on inexact balance changes. Neither needs owner action or an unpaused vault.

Retain the deposit preimage and notice for recovery. Claiming still depends on historical header, registry and receipt evidence. Refunding depends on Post Fiat progress, a finalized rejection witness, the refund prover and a transferable token.

## 6. Rule → code → test

G is `programs/pfusdc-arc-ingress/src/lib.rs`. E is `crates/execution/src/nav_vault_asset_execution.rs`. Its cited tests are in `crates/execution/src/market_nav_execution_tests.rs`. T is `crates/types/src/pfusdc_tier4_types.rs` with tests in `crates/types/src/pfusdc_arc_type_tests.rs`.

| Rule | Implementation | Regression case |
| --- | --- | --- |
| R1–R2 | G `validate_bounds`, `verified_header`, `verify_validator_quorum` | G `live_golden_quorum_and_mutations`, `crates/arc-conformance/src/lib.rs` · `every_preimage_byte_is_authenticated` |
| R3–R4 | G `verify_receipt_and_deposit`, `verify_arc_validator_transition_v1` | G `deposit_id_matches_solidity_vector`, `authenticated_registry_transition_and_mutations` |
| R5 | E `ensure_vault_bridge_deposit_source_proof` | E `arc_ingress_real_groth16_fixture_verifies_and_rejects_mutations` |
| R6 | T `PfUsdcArcFinalityStateV1::verify_deposit_proof`, `advance_header` | T `arc_validator_eras_reject_wrong_ranges_and_disconnected_history`, `arc_era_eviction_discards_the_whole_interval_even_if_the_set_returns` |
| R7–R9 | E `apply_vault_bridge_deposit_propose_with_genesis`, `apply_vault_bridge_deposit_finalize_with_compatibility`, `apply_vault_bridge_deposit_claim_with_orchard_and_holds`, `ensure_vault_bridge_deposit_renewable` | E `arc_deposit_is_single_use_across_assets_sharing_the_arc_route`, `arc_expired_deposit_is_renewed_after_a_later_validator_set_rotation` |
| R10 | G `verify_arc_header_sync_v1`, E `apply_arc_header_sync` | G `deposit_free_header_rotates_then_new_set_signs_a_provable_deposit`, E `pfusdc_arc_header_sync_activation_and_proof_domain_fail_closed` |
| R11 | E `apply_arc_deposit_cancel`, `apply_arc_exclusion` | E `arc_non_admission_and_claim_are_mutually_exclusive_after_multiple_rotations` |
| R12 | `crates/pfusdc_proofs/src/lib.rs` · `verify_arc_refund_v1`, `crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol` · `refundRejectedDeposit`, `refundExpiredDeposit` | `crates/pfusdc_proofs/src/tests.rs` · `arc_refund_binds_rejection_and_withdrawal_to_one_finalized_mixed_root`, `crates/ethereum-contracts/test/PFUSDCTier4.t.sol` · `testExpiredNonAdmissionRequiresFinalExclusionAndPaysOnce` (mock proof verifier) |

Run the guest fixtures with `cargo test --locked --manifest-path programs/pfusdc-arc-ingress/Cargo.toml --lib`. The comparisons below explain why registry storage proofs [1], optimistic settlement [2] and committee succession [3] answer different questions.

## Appendix: Academic Literature & Standards

The catalog attribution for entry 2 differs from the linked Nitro whitepaper. Its title page credits Lee Bousfield, Rachel Bousfield, Chris Buckland, Ben Burgess, Joshua Colvin, Edward W. Felten, Steven Goldfeder, Daniel Goldman, Braden Huddleston, Harry Kalodner, Frederico Arnaud Lacs, Harry Ng, Aman Sanghi, Tristan Wilson, Valeria Yermakova and Tsahi Zidenberg.

1. [EIP-1186: RPC-Method to Get Merkle Proofs (eth_getProof)](https://eips.ethereum.org/EIPS/eip-1186) — Christoph Jentzsch, Simon Jentzsch (2018).
2. [Arbitrum Nitro: A Second-Generation Optimistic Rollup Whitepaper](https://github.com/OffchainLabs/nitro/blob/master/docs/Nitro-whitepaper.pdf) — Harry Kalodner, Steven Goldfeder, Xiaoqi Chen, S. Matthew Weinberg, Edward W. Felten et al. (2022).
3. [Ethereum Consensus Specifications: Altair Light Client Sync Protocol](https://github.com/ethereum/consensus-specs/blob/master/specs/altair/light-client/sync-protocol.md) — Ethereum Foundation Consensus Specs (2024).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Verify account and storage paths against a trusted state root | Registry slots authenticate the next Arc validator set | `verify_account_proof`, `verify_storage_proof` in the ingress guest | Deposits require receipt proofs and separate header authentication |
| [2] Rollup settlement depends on the L1 assertion and dispute rules | Arc uses signed commits and a proven registry transition | `verify_validator_quorum` and `verified_header` | No Nitro assertion or fraud-proof verification on this route |
| [3] Advance from trusted state using authenticated updates and signer succession | Pin the input set and authenticate output, with separate header sync | `PfUsdcArcFinalityStateV1::sync_header` | No Altair sync committee, Casper finality or automatic bootstrap recovery |
