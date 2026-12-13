# pfUSDC on Arc — proof verification and recovery

**Source scope at `db159c4e1`.** The ingress guest accepts
`ARC_TESTNET_CHAIN_ID = 5_042_002`. This is an implementation description
for Arc Testnet. No deployment, production key identity, mainnet support,
proof cost or maximum completion time follows from the source.

A depositor needs three things to obtain spendable pfUSDC. A finalized Arc
receipt must be proved, the destination route must admit that proof, and
the deposit must progress through finalization and claim. A valid receipt
is insufficient if the destination has no usable anchor or capacity.

## What the guest authenticates

All functions in this table are in `programs/pfusdc-arc-ingress/src/lib.rs`.

| Step | Statement and refusal condition |
| --- | --- |
| Bound the input | `verify_arc_ingress_witness_v2` checks `ArcIngressWitnessV2`, schema, chain and `validate_bounds`. `MAX_VALIDATORS` is 256. `verified_header` binds RLP, height and block hash. |
| Authenticate the signer set | `verify_validator_quorum` recomputes the chain-specific set commitment, checks canonical power and address order, address derivation, distinct validators and positive power. Unknown or repeated signers fail. |
| Authenticate the block | Verify each Ed25519 signature strictly over `commit_preimage(height, round, hash, address)`. Count signed and total power with checked arithmetic. Require `3 × signed > 2 × total`. With total power 9, six fails and seven passes. Chain selection and set commitment are separate from the signature preimage. |
| Prove the event | `verify_receipt_and_deposit` checks receipt inclusion against that header's receipts root and decodes the deposit. A storage proof cannot by itself establish this log. |
| Authenticate the successor | `verify_validator_set_transition` requires registry evidence even for an unchanged set. `verify_arc_validator_transition_v1` checks the registry account, pinned code, storage layout and next set under the same header's state root. That set signs at the next height. |

The resulting `ArcIngressPublicValuesV1` is a statement about a specific header
and route. A prover cannot choose an authoritative input set by supplying a
self-consistent witness. The ledger needs an independently provisioned initial
commitment, correct guest verification key and authenticated route. A faulty
bootstrap, changed registry implementation or incompatible consensus encoding
requires review before accepting further proofs.

## Destination admission and replay

`crates/execution/src/nav_vault_asset_execution.rs` separates
`apply_vault_bridge_deposit_propose_with_genesis` from
`ensure_pfusdc_arc_ingress_public_values_match`. The latter compares source
chain, vault, token, route, deposit ID, amount, recipient hash, nonce and block
hash. Recheck route-wide use of the deposit ID across assets. A distinct
asset identifier cannot make a second backing deposit. Renewal of an expired,
unclaimed record uses `ensure_vault_bridge_deposit_renewable`. It is separate
from an initial proposal.

`crates/types/src/pfusdc_tier4_types.rs` defines
`PfUsdcArcFinalityStateV1::verify_deposit_proof`. Before
`vault_bridge_deposit_liveness_v1`, `verify_and_advance` requires a strictly
newer block signed by the pinned set. With the gate, `verify_and_admit` uses
the following cases.

| Proven block | Evidence required | Pin effect |
| --- | --- | --- |
| Newer | Input set equals pinned set | Advance height and hash, record input, install output |
| Same height | Same hash and exact recorded input and output, with pinned input fallback | None |
| Earlier recorded rotation | Same height, hash and both commitments as the retained tuple | None |
| Other earlier height | Pinned signer set and no set change | None |

`verify_previously_admitted` compares route binding for an already matched
record. Using it for a first admission would discard the height and set checks.
`MAX_PFUSDC_ARC_AUTHENTICATED_ROTATIONS` limits the cache to 64. Delayed
proofs needing an evicted historical set may become unusable. The cache cannot
establish wall-clock freshness or prevent compromise of a trusted old set.

## Recovery is conditional

**A missing deposit need not block a rotation.** After the recovery activation,
`apply_arc_header_sync` verifies a separate `arc-header-sync-v1` proof
from `verify_arc_header_sync_v1`. `sync_header` requires a higher height,
matching chain and pinned input. Unchanged-set sync also needs the liveness
gate. Sync cannot manufacture a missing receipt or validator registry witness.

**An admitted, unused deposit can sometimes be cancelled.**
`apply_arc_deposit_cancel` (execution lines 1505–1549) requires active Arc
recovery, an active bridge exit root and a refund-enabled route. The record
must be pending or finalized and unconsumed. Duplicate admission, allocation
or previously counted backing precludes cancellation. The recipient can
request cancellation. A different submitter needs the specified supply-cap
or overflow refusal. Success writes `VAULT_BRIDGE_DEPOSIT_STATUS_CANCELLED`.

`crates/pfusdc_proofs/src/lib.rs` · `verify_arc_refund_v1` checks the finalized
rejection witness. `crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol` ·
`refundRejectedDeposit` requires a recorded refundable deposit, matching route
and an unused refund. It repays the recorded depositor. Elapsed time, an RPC
failure or a stalled prover supplies no rejection proof. A deposit never
admitted on Post Fiat has no record for this cancellation path.

## Operational evidence

Retain the receipt trie inputs, header, signed commit, validator preimages,
registry account and storage proofs, route epoch, guest identity and destination
record together. Reconcile deposit ID and amount before retry. On a conflicting
header or unsupported upgrade, suspend intake and preserve both observations.
Rebuilding an old receipt may require many block receipts. Registry proofs
also depend on historical state availability. Measure witness retrieval, proving,
transaction inclusion, verification cost and backlog separately for deposits,
sync and refunds. A throughput or fee commitment needs measurements for all
three and an independent recovery prover.

| Regression boundary | Tests |
| --- | --- |
| Signature bytes and threshold | `crates/arc-conformance/src/lib.rs` · `every_preimage_byte_is_authenticated`, `binding_and_quorum_fail_closed` |
| Registry and deposit-free sync | Guest `lib.rs` · `authenticated_registry_transition_and_mutations`, `deposit_free_header_rotates_then_new_set_signs_a_provable_deposit` |
| Proof and claim exclusivity | `crates/execution/src/market_nav_execution_tests.rs` · `arc_ingress_real_groth16_fixture_verifies_and_rejects_mutations`, `arc_deposit_is_single_use_across_assets_sharing_the_arc_route`, `pfusdc_arc_cap_rejection_permanently_excludes_claim_and_renewal` |
| Settlement | `crates/pfusdc_proofs/src/tests.rs` · `arc_refund_binds_rejection_and_withdrawal_to_one_finalized_mixed_root` |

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
