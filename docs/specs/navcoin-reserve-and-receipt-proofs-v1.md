# NAVCoin Reserve Overlay and Receipt Proof Specification v1

**Status:** Implemented in code. This spec describes the code as it is. It closes open item G2 of `docs/specs/navcoin-vault-v1.md`.
**Live status:** not read for this spec. No network was queried.
**Version scope:** Rust at `postfiatl1v2` commit `ad33891d7`. `crates/nav_reserve_protocol` was last changed at `af9ae4e67`, `crates/pftl_uniswap_proofs` at `4bf9caa75`, `crates/pfusdc_proofs/src/lib.rs` at `0bbd1d07f`, `crates/ordering_fast/src/lib.rs` at `7095b3938`, `crates/ordering_fast/src/consensus_v2.rs` at `d9027a8cf`.
**Component:** `navcoin` (`superstructure/navcoin/component.toml`)
**Code:** `crates/nav_reserve_protocol/src/lib.rs` (153 lines), `crates/pftl_uniswap_proofs/src/lib.rs` (524 lines) and `src/tests.rs` (75 lines). Rules R8 to R11 are enforced by code these crates call: `verify_pftl_finality_segment_v1` in `crates/pfusdc_proofs/src/lib.rs`, and `bft_quorum_threshold` and `verify_consensus_v2_qc` in `crates/ordering_fast`.
**Lean model:** `formal/lean/navcoin-reserve-proofs` (Lean 4.20.0; 39 theorems; 36 executable checks). It is a hand-written model of the arithmetic only. It is not a verification of the Rust.
**Related:** vault arithmetic and route state are in `docs/specs/navcoin-vault-v1.md`.

## 1. What these two crates do

**`nav_reserve_protocol`** has one public function, `nav_reserve_subscription_composite_source_root_v1`. A reserve proof shows the net assets held outside PFTL. Settlement assets paid in by subscribers sit on PFTL and are not in that proof. The function adds that amount, the *subscription overlay*, to the proved net assets, and derives one *composite source root* that commits to the proof, the overlay and the sum. Validators and packet builders call the same function, so both derive the same root.

**`pftl_uniswap_proofs`** has two public functions. Each takes a witness and returns the public values of a proof, or refuses.

- `verify_pftl_uniswap_receipt_witness_v1` states: a block was finalized by a committee, that block commits to a receipt root, the root contains one export-debit receipt, and that receipt matches one mint packet for Ethereum exactly.
- `verify_pftl_uniswap_checkpoint_witness_v1` states only the first part: a block was finalized by a committee and descends from a prior checkpoint.

The SP1 guest `programs/pftl-uniswap-receipt/src/main.rs` runs one of the two functions and commits the ABI encoding of the result. The node command `pftl-uniswap-receipt-witness` and the prover `tools/pftl-uniswap-prover` run the same functions natively first.

### 1.1 Limits of what is guaranteed, stated first

1. **The statement does not say which committee signed.** Both functions take the committee from the witness. With an empty ancestry, the committee of the target block is whatever the prover supplies. With a non-empty ancestry, the committee of the first step is whatever the prover supplies. The code checks that later committees follow from the first one (R11). It does not check the first one against the chain's genesis or against any pinned value. So a proof of this statement shows that a quorum of *some* set of 1 to 64 ML-DSA-65 keys signed. It shows that the PFTL validators signed only if the verifier of the proof pins the committee.
   - The receipt public values export `committee_root_commitment`, so a verifier can pin it. `PFTLReceiptFinalityVerifierV1.sol` checks only that it is not zero.
   - The checkpoint public values export no committee value at all. A verifier cannot pin the committee of a checkpoint proof.
   - `PFTLReceiptFinalityVerifierV2.sol` records this as defect P0-01 and expects five more receipt fields and four more checkpoint fields, among them `provenCommitteeRootCommitment`. No Rust in this repository at this commit produces those fields. This is open item H1.
2. **Neither public function of `pftl_uniswap_proofs` is called by a test in its own crate.** The crate has three tests: two check the ABI layout and one checks the nullifier hash. The finality rules (R8, R10, R11) are tested through the pfUSDC witness functions, which share `verify_pftl_finality_segment_v1`. Those tests assert that a call fails, not which error it returns. The receipt rules R12 to R16 and the bounds R6 and R7 have no Rust test. This is open item H2.
3. **Three assumptions sit under every rule.** SHA3-384 and Keccak-256 are collision resistant. An ML-DSA-65 signature cannot be forged. The SP1 proof system and its Groth16 wrapper are sound. None of the three is proved or modelled here.
4. **The overlay amount is an input.** This spec covers how the overlay is added and committed. It does not cover how validators compute the amount from the ledger (`nav_subscription_reserve_overlay` in `crates/execution`), and the function does not open the overlay root: it checks only that the root is 48 bytes of lowercase hex.
5. **The Lean package covers arithmetic only**: the overlay sum, the quorum count, the size bounds and the spread guardrail. Section 6 lists what it leaves out.

### Out of scope

- The SP1 reserve proof program and the contents of `NavReservePublicValuesV1` beyond the fields this function reads.
- The NAV floor, mint capacity and route accounting (`docs/specs/navcoin-vault-v1.md`).
- The Solidity verifiers and the Ethereum mint. They are cited only to say what they check of these public values.
- Consensus safety and liveness. `formal/lean/consensus-v2` models the consensus protocol.

## 2. Rules

Symbols: `N` = `verified_net_assets` of the reserve proof. `V` = the overlay value. Both are `u64`. `n` = number of committee members. `q(n)` = quorum threshold. `f(n)` = fault tolerance. Division is integer division.

### 2.1 Reserve overlay (`nav_reserve_protocol`)

The function returns `Result<(String, u64), String>`. A refusal is an `Err` with the message shown.

| # | Rule |
| --- | --- |
| R1 | **The inputs are well formed.** The public values pass `NavReservePublicValuesV1::validate`, which requires among other things `verified_net_assets = gross_assets − total_liabilities` and `cryptographically_verified_value + attested_value + controlled_value = verified_net_assets`. The overlay root is exactly 96 lowercase hex characters, or the call is refused with `subscription_overlay_source_root must be exactly 48 bytes of lowercase hex`. |
| R2 | **A zero overlay is refused**: `subscription overlay value must be nonzero`. Only an absent overlay skips this function. The builder can emit a present overlay whose total is zero (H7). |
| R3 | **The total is the exact sum.** `total = N + V`, computed with `checked_add`. A sum above `2^64 − 1` is refused: `subscription overlay value overflows verified net assets`. |
| R4 | **The composite root commits to nine fields.** `public_values_hash = SHA3-384("postfiat.nav_reserve_public_values_hash.v1" ‖ 0x00 ‖ encode(values))`, where `encode` is the 584-byte fixed encoding. The root is `SHA3-384("postfiat.nav_reserve_subscription_composite_source_root.v1" ‖ 0x00 ‖ preimage)`, where `preimage` is nine `name=value\n` lines in this order: `asset_id`, `profile_id`, `source_manifest_hash`, `proof_source_observation_root`, `public_values_hash`, `proof_verified_net_assets`, `subscription_overlay_source_root`, `subscription_overlay_value`, `total_verified_net_assets`. Numbers are written in decimal. The function returns `(root, total)`. |
| R5 | **A validator accepts a reserve packet with an overlay only if the packet agrees with the function.** For the `sp1-nav-reserve-v1` verifier, with `P` the packet's `verified_net_assets`: (a) `P − V` must not underflow, or the packet is refused with `nav_subscription_overlay_exceeds_assets`; (b) the proof must show `N = P − V`, or `sp1_public_values_mismatch`; (c) the packet's `source_root` must equal the composite root of R4, or `nav_reserve_source_root_mismatch`. A refusal under R1 to R3 reaches the submitter as `sp1_public_values_decode_failed`. A present zero-valued overlay therefore prevents submission for as long as that state persists (H7). With no overlay, `source_root` must equal the proof's `source_observation_root`. |

Consequence of R5(a) and R5(b): on the validator path `total = (P − V) + V = P`, so the overflow refusal of R3 cannot fire there. It can fire in a packet builder, which calls the function with a free `V`.

### 2.2 Receipt and checkpoint proofs (`pftl_uniswap_proofs`)

Both functions return `Result<…PublicValuesV1, String>`. Rules R6 to R11 apply to both. Rules R12 to R16 apply to the receipt proof only.

| # | Rule |
| --- | --- |
| R6 | **Witness bounds.** The schema string must be `postfiat-pftl-uniswap-receipt-proof-witness-v1` or `postfiat-pftl-uniswap-checkpoint-proof-witness-v1`. `chain_id`, `genesis_hash` and `prior_checkpoint_block_id` are not empty. `protocol_version ≠ 0`. `committee_epoch ≠ 0`. `1 ≤ committee.len() ≤ MAX_COMMITTEE_MEMBERS = 64`. `finality_ancestry.len() ≤ MAX_FINALITY_ANCESTRY_STEPS = 64`. Refusals: `wrong PFTL-Uniswap receipt witness schema`, `PFTL-Uniswap receipt witness bounds are invalid`, and the same two with `checkpoint`. The checkpoint function also requires `genesis_hash` and `prior_checkpoint_block_id` to decode to exactly 48 bytes after the schema check and before its remaining bounds checks. Both hex cases are accepted. The receipt function decodes them only when it builds the public values, after every other check. |
| R7 | **Ancestry step bounds.** For every step: `committee_epoch ≠ 0`; `1 ≤ committee.len() ≤ 64`; `next_committee.len() ≤ 64`; `governance_payload_json` is at most 1,048,576 bytes; `next_committee` is empty exactly when `next_committee_epoch = 0`; a step with a `next_committee` has a non-empty payload. Refusal: `PFTL-Uniswap finality ancestry bounds are invalid`. |
| R8 | **Quorum.** A committee is a list of registry entries that are all active, all `ML-DSA-65`, with distinct node ids and at least one member. Its threshold is `q(n) = 2n/3 + 1`. A quorum certificate is accepted only if it names this committee and this threshold, carries at least `q(n)` votes, the votes are in strictly increasing validator order (so no validator votes twice), every vote is for the certificate's round, phase and block, and every vote carries a valid signature by a committee member. Fewer than `q(n)` votes are refused with `consensus v2 QC committee mismatch`. |
| R9 | **Two quorums overlap in more than `f(n)` members**, where `f(n) = (n − 1)/3`. This is a consequence of R8, not a separate check: `2·q(n) > n + f(n)` for every `n ≥ 1`. With at most `f(n)` faulty members, any two quorums of one committee share a member that is not faulty. |
| R10 | **The finality segment is contiguous.** Let the cursor start at `prior_checkpoint_block_id`. Each ancestry block must carry a precommit quorum certificate of its step's committee that binds the header's height, view, parent hash, state root, bridge exit root, receipt root and block hash; its parent must be the cursor; the cursor moves to its block id. The target block must carry a full consensus-v2 commit (proposal, prepare certificate, precommit certificate) of the target committee binding the same header fields, and its parent must be the cursor. Refusals: `finality ancestry is not contiguous`, `finality segment does not start at the prior checkpoint`, `ancestry precommit QC does not exactly bind block header`, `consensus-v2 commit does not exactly bind block header`. One proof covers at most 65 blocks: 64 ancestry blocks and the target. |
| R11 | **A committee changes only by a proved rotation.** The first committee seen is taken from the witness (limit 1). After that, each step and the target must use the expected epoch and a committee with the expected committee root, or the proof is refused with `finality ancestry changes committee without proof` or `target block committee does not follow proved ancestry`. The expected committee changes only at a step that has a `next_committee`. That step's block must be a `governance` block; `next_committee_epoch = committee_epoch + 1`; its payload must hold exactly one validator registry update and nothing else; the payload hash must equal the one in the block's precommit certificate; the update's old and new registry roots must match the two committees; the update's quorum must be at least the old committee's `q(n)`; and it must carry at least `q(n)` authorizations, in strictly increasing validator order, each an accepting vote signed with ML-DSA-65 by a member of the old committee. |
| R12 | **The receipt is in the finalized block.** The target header has a `pftl_uniswap_receipt_root` (`finalized block has no PFTL-Uniswap receipt root`), and the committed block reference carries the same root (`finality does not bind the PFTL-Uniswap receipt root`). The receipt passes `validate()`. Its `receipt_hash` equals the hash recomputed from its fields (`receipt hash does not match its canonical fields`). The Merkle proof from that hash to the root verifies; the proof must have at most 131,072 leaves and exactly `ceil(log2(leaf_count))` steps. |
| R13 | **The receipt is the export debit of this packet.** `transition = "export_debit"`, `block_height ≤` the target height, `packet_hash` equals the mint packet's `source_packet_hash`, `amount_atoms` equals the packet's `mint_amount_atoms`. Refusal: `receipt is not the exact finalized export debit`. |
| R14 | **The route state is the one the receipt commits to, and it has the required trust classes.** The route state passes `validate()`. `receipt.route_id` equals the route's id and `receipt.state_after_hash` equals the hash of the supplied route state (`export receipt does not bind the supplied route state`). A missing v2 record yields `export route is not schema v2`. A wrong version yields `route does not satisfy v2 trust policy`. Its `outbound_verification_class` is `TRUSTLESS_FINALITY` and its `return_verification_class` is `BFT_CHECKPOINT` (`route does not satisfy v2 trust policy`). |
| R15 | **Spread guardrail.** `10000 ≤ issue_multiplier_bps ≤ 10500` and `9500 ≤ redeem_multiplier_bps ≤ 10000`. Refusal: `route primary-market spread is outside the protocol guardrail`. The proof does not pin one fee. The fee is bound through `policy_hash` (R16). |
| R16 | **The mint packet matches the route's export record field for field.** The route state holds an export packet under the mint packet's `source_packet_hash` (`route state does not contain the export packet`). 24 comparisons must all hold, or the proof is refused with `mint packet does not exactly match the finalized route export`. They are listed in Section 4.3. |

### 2.3 Trust classes

| Class | Constant | Where the receipt proof requires it | Meaning in the statement |
| --- | --- | --- | --- |
| `TRUSTLESS_FINALITY` | `PFTL_UNISWAP_TRUST_CLASS_TRUSTLESS_FINALITY` | the route's outbound direction (R14). Its Keccak-256 hash is written to the public value `route_trust_class`. | PFTL to Ethereum is accepted on a proof of consensus finality (R8 to R11), not on a signature by an operator. Limit 1 applies. |
| `BFT_CHECKPOINT` | `PFTL_UNISWAP_TRUST_CLASS_BFT_CHECKPOINT` | the route's return direction (R14). | Ethereum to PFTL is accepted by the validator quorum. The statement only requires the label. It does not check a return. |

No other class is accepted. The receipt proof writes the outbound class as a constant, so every receipt proof carries `keccak256("TRUSTLESS_FINALITY")`.

## 3. Rule-to-evidence table

| Rule | Rust function | Rust test | Lean theorem |
| --- | --- | --- | --- |
| R1 | `nav_reserve_subscription_composite_source_root_v1`, `validate_fixed_lower_hex`, `NavReservePublicValuesV1::validate` | `subscription_composite_root_has_stable_vector_and_bounds` (a 2-character overlay root is refused) | none; not modelled |
| R2 | same | same test (overlay 0 is refused) | `overlayTotal_zero_refused` |
| R3 | same | same test (`1,000,000 + 75 = 1,000,075`; `u64::MAX + 1` is refused) | `overlayTotal_eq_some_iff`, `overlayTotal_overflow_refused`, `overlayTotal_bounds` |
| R4 | same, `hash_hex_domain` | same test (one fixed root vector) | none; hashing is not modelled |
| R5 | `validate_nav_reserve_public_values_context` (`crates/execution/src/nav_sp1_verifier.rs`); the `checked_sub` in `crates/execution/src/nft_escrow_asset_execution.rs` | `ar07_wrong_overlay_fails_closed` asserts `nav_subscription_overlay_exceeds_assets`; `ar07_wrong_packet_fails_closed` covers the absent-overlay root check only; `packet_builder_constructs_and_checks_subscription_overlay` (reserve-proof CLI) | `packetProofNetAssets_refuses_excess`, `overlay_roundtrip_from_packet`, `packet_roundtrip_from_overlay` |
| R6 | `validate_witness_bounds`, `validate_checkpoint_witness_bounds` | none (H2) | `witnessBoundsOk_bounds`, `witnessBoundsOk_refuses_long_ancestry`, `witnessBoundsOk_refuses_large_committee`, `witnessBoundsOk_refuses_empty_committee`, `witnessBoundsOk_blocks_le` |
| R7 | `validate_finality_ancestry_bounds` | none (H2) | `stepBoundsOk_iff`, `stepBoundsOk_rotation_needs_payload`, `witnessBoundsOk_committee_entries_le` |
| R8 | `consensus_committee`, `bft_quorum_threshold`, `ConsensusV2ValidatorSet::try_new`, `verify_consensus_v2_qc` | `computes_supermajority_quorum_thresholds` (sizes 1 to 64); through the pfUSDC witness: `exact_finalized_egress_witness_accepts_and_binds_every_boundary` (one vote removed, duplicate committee member), `checkpoint_only_proof_advances_without_a_withdrawal` (one vote removed), `bounded_finality_ancestry_advances_over_unrelated_blocks` (ancestry vote removed, ancestry vote duplicated) | count only: `qcVoteCountAccepted_iff`, `qcVoteCountAccepted_below_quorum_refused`, `quorumThresholdNat_le_size`, `quorumThresholdNat_gt_two_thirds`, `quorumThresholdNat_minimal`, `accepted_committee_quorum_range`. Signatures and ordering are not modelled |
| R9 | `bft_fault_tolerance`, `model_consensus_v2_quorum_intersection` | `computes_supermajority_quorum_thresholds` asserts `2·q > n + f` for 1 to 64 | `two_quorums_exceed_size_plus_faults`, `two_quorums_overlap_exceeds_faults`, `two_quorums_share_a_non_faulty_member`. `formal/lean/consensus-v2` proves the same fact over validator lists (`quorum_intersection_honest`) |
| R10 | `verify_pftl_finality_segment_v1`, `verify_finalized_ancestry_block`, `verify_finalized_block` | through the pfUSDC witness: `bounded_finality_ancestry_advances_over_unrelated_blocks` (altered signed parent fails header/QC binding before ancestry contiguity is checked; target with only a prepare certificate; target with only a proposal), `checkpoint_only_proof_advances_without_a_withdrawal` (wrong parent) | the 65-block bound only: `witnessBoundsOk_blocks_le` |
| R11 | `verify_pftl_finality_segment_v1`, `verify_committee_transition`, `verify_registry_update_authorizations` | through the pfUSDC witness: `finalized_governance_block_proves_committee_rotation` (accepts a rotation; refuses a payload changed by one byte). Cross-step continuity without rotation has no direct refusal test. The duplicate member in `bounded_finality_ancestry_advances_over_unrelated_blocks` exercises R8 | none |
| R12 | `verify_pftl_uniswap_receipt_witness_v1`, `pftl_uniswap_consensus_receipt_computed_hash`, `verify_pftl_uniswap_consensus_receipt_merkle_proof` | none for the witness function (H2) | none |
| R13 | `verify_pftl_uniswap_receipt_witness_v1` | none (H2) | none |
| R14 | same; `PftlUniswapConsensusRouteState::validate` | none (H2) | none |
| R15 | same | none for the witness function (H2). The same bounds in `PftlUniswapPrimaryMarketPolicyV2::validate` are tested by `primary_policy_still_accepts_the_a666_fee` and `primary_policy_rejects_an_extortionate_spread` | `spreadOk_iff`, `spreadOk_redeem_le_issue` |
| R16 | same; `PftlUniswapMintPacketV2::evm_digest` | none (H2) | none |
| Public values | `PftlUniswapReceiptPublicValuesV1::abi_encode`, `PftlUniswapCheckpointPublicValuesV1::abi_encode`, `keccak_domain` | `receipt_public_values_use_exact_static_solidity_abi_layout`, `checkpoint_public_values_use_exact_static_solidity_abi_layout`, `domain_nullifier_changes_with_any_finality_binding` | none |

Where the tests are: `subscription_composite_root_has_stable_vector_and_bounds` is in `crates/nav_reserve_protocol/src/lib.rs`. The two `ar07_` tests are in `crates/execution/src/market_nav_execution_tests.rs`. `packet_builder_constructs_and_checks_subscription_overlay` is in `tools/nav-reserve-proof/crates/reserve-proof-cli/src/main.rs`. `computes_supermajority_quorum_thresholds` is in `crates/ordering_fast/src/lib.rs`. The four pfUSDC witness tests are in `crates/pfusdc_proofs/src/tests.rs`. The two policy tests are in `crates/types/src/tests.rs`. The three public-value tests are in `crates/pftl_uniswap_proofs/src/tests.rs`.

## 4. Details and worked examples

### 4.1 Overlay

The Rust test vector: `N = 1,000,000`, `V = 75`, asset id `02` repeated 48 times, overlay root `0b` repeated 48 times. The function returns `total = 1,000,075` and the root `de231528d015f5f4b7290b59837e343d13fc4b392dcd0beab8d87ba2959470c2173a413ae94b2c53dc2a16af21063ab4`.

| Input | Result |
| --- | --- |
| `N = 1,000,000`, `V = 75` | `total = 1,000,075` |
| `N = 1,000,000`, `V = 0` | refused (R2) |
| overlay root `0b` (2 characters) | refused (R1) |
| `N = 2^64 − 1`, `V = 1` | refused (R3) |
| `N = 2^64 − 2`, `V = 1` | `total = 2^64 − 1`, the largest accepted total |

On the validator path (R5), a packet that claims `P = 1,000,075` with a ledger overlay of 75 needs a proof of exactly `1,000,000`. A packet that claims `P = 74` with the same overlay is refused with `nav_subscription_overlay_exceeds_assets`.

The order of checks in the function is: validate the public values, check the overlay root's shape, refuse zero, add, encode, hash. The overlay root is checked before the zero test, so a call with both faults reports the root.

### 4.2 Quorum

`q(n) = 2n/3 + 1` is the smallest count strictly above two thirds of `n`. `f(n) = (n − 1)/3`.

| `n` | `q(n)` | `f(n)` | least overlap of two quorums, `2q − n` |
| --- | --- | --- | --- |
| 1 | 1 | 0 | 1 |
| 3 | 3 | 0 | 3 |
| 4 | 3 | 1 | 2 |
| 6 | 5 | 1 | 4 |
| 7 | 5 | 2 | 3 |
| 64 | 43 | 21 | 22 |

With `n = 6`, four votes are refused and five are accepted. With `n = 4`, the quorums `{0,1,2}` and `{1,2,3}` share seats 1 and 2; if seat 1 is faulty, seat 2 still signed both.

The largest committee a witness may carry has 64 members, so `2n ≤ 128` and the `checked_mul` in `bft_quorum_threshold` cannot overflow.

### 4.3 The 24 comparisons of R16

`export` is the route's export record under the packet's `source_packet_hash`. `v2` is the route's v2 state and `policy` its primary market policy.

| Group | Comparisons |
| --- | --- |
| Export record status (5) | `export.status = "source_debited"`; `export.ethereum_packet_schema_version = 2`; `export.route_epoch = v2.route_epoch`; `export.policy_hash = policy.policy_hash`; `export.ethereum_packet_digest =` the packet's recomputed `evm_digest()` |
| Export record against the packet (6) | `reservation_id`; `nonce`; `ethereum_recipient`; `amount_atoms = mint_amount_atoms`; `settlement_value_atoms`; `destination_deadline_seconds = deadline_seconds` |
| Export record against the receipt (1) | `export.source_height = receipt.block_height` |
| Packet against the route (10) | `route_config_digest`; `settlement_asset_id`; `native_nav_asset_id`; `pricing_reserve_packet_hash = policy.pricing_reserve_packet_hash`; `policy_hash_commitment = keccak256(policy.policy_hash)`; `route_epoch = v2.route_epoch`; `pricing_nav_epoch = policy.pricing_nav_epoch`; `destination_chain_id = route.ethereum_chain_id`; `destination_controller = route.handoff_controller`; `wrapped_token = route.wrapped_navcoin_token` |
| Packet against the receipt (2) | `source_receipt_hash = receipt.receipt_hash`; `source_receipt_root =` the header's receipt root |

One failure message covers all 24. The message does not say which comparison failed.

### 4.4 Spread guardrail examples

| `issue_multiplier_bps` | `redeem_multiplier_bps` | Result |
| --- | --- | --- |
| 10050 | 10000 | accepted |
| 10020 | 9980 | accepted |
| 10500 | 9500 | accepted, at the limit |
| 10501 | 10000 | refused |
| 10000 | 9499 | refused |
| 9999 | 10000 | refused: issue below NAV |

### 4.5 Public values

The receipt proof returns 35 values, ABI-encoded as 35 words of 32 bytes (1120 bytes). The checkpoint proof returns 8 values (256 bytes). 48-byte PFTL identifiers are committed as their Keccak-256 hash. Strings (`chain_id`, `route_id`, the source wallet) are committed as the Keccak-256 hash of their bytes.

| Value | Receipt | Checkpoint |
| --- | --- | --- |
| `proof_program_version` (always 1), chain id hash, genesis commitment, protocol version | yes | yes |
| `prior_checkpoint_commitment`, `resulting_checkpoint_commitment`, `finalized_height` | yes | yes |
| `proof_nullifier` | `keccak256("postfiat.pftl_uniswap.receipt_proof_nullifier.v1" ‖ 0x00 ‖ receipt hash ‖ target block id ‖ packet digest)` | `keccak256("postfiat.pftl_uniswap.checkpoint_proof_nullifier.v1" ‖ 0x00 ‖ prior commitment ‖ resulting commitment ‖ height as 8 big-endian bytes)` |
| `committee_root_commitment`, `committee_transition_commitment` | yes | **no** (limit 1) |
| finalized block and state root commitments | yes | no |
| route epoch, policy hash, route id, trust class, route config digest, both asset ids, pricing NAV epoch, pricing reserve packet hash | yes | no |
| source wallet, receipt root, receipt hash, `accepted_receipt_code = keccak256("export_debit")` | yes | no |
| packet digest, destination chain id, controller, wrapped token, recipient, mint amount, settlement value, packet nonce, deadline, source height | yes | no |

`committee_transition_commitment` is the Keccak-256 hash of the root of the committee in force before the first rotation in the ancestry. With no rotation it is the hash of the empty string.

The receipt nullifier includes the target block id. The same receipt proved against a later block has a different nullifier. A verifier that must accept a receipt once has to key on the receipt, not on the nullifier. `PFTLReceiptFinalityVerifierV1.sol` does so with a separate receipt commitment.

## 5. Things the statement does not check

These are properties of the code at this commit, each read from the source.

- **The first committee** (limit 1, open item H1).
- **Heights along the ancestry.** `verify_pftl_finality_segment_v1` checks parent links. It does not compare the height of a block with the height of its parent. Each certificate binds its own block's height to its header.
- **Which block the receipt came from.** R13 requires `receipt.block_height ≤` the target height. A receipt from an earlier block can be proved against a later root that still contains it.
- **The deadline.** The statement copies `destination_deadline_seconds` into the public values. It does not compare it with any clock.
- **That the route is live.** The statement reads the route state after the export. It does not read `paused` or `live_value_enabled`. Those are enforced when the export debit executes (`docs/specs/navcoin-vault-v1.md`, R11).
- **The overlay amount and what the overlay root contains** (limit 4).

## 6. What the Lean package establishes

`formal/lean/navcoin-reserve-proofs` models four things as functions on natural numbers and lists of booleans, and proves 39 theorems about them. It has no `sorry`, no `admit`, no `native_decide` and no added axiom. `NavcoinReserveProofs/Verify.lean` prints the axioms of all 39: none uses anything beyond `propext`, `Classical.choice` and `Quot.sound`. The repository checker pins a SHA-256 fingerprint of all 39 statements and of the 43 definitions they refer to.

| Module | Models | Main results |
| --- | --- | --- |
| `Overlay.lean` | R2, R3 and the subtraction of R5(a) | The sum succeeds exactly when `V ≠ 0` and `N + V ≤ 2^64 − 1` (`overlayTotal_eq_some_iff`). On the validator path the total is the packet's figure (`overlay_roundtrip_from_packet`). |
| `Quorum.lean` | the thresholds of R8 and the claim of R9 | For every `n ≥ 1`: `q(n) ≤ n`, `3·q(n) > 2n`, and `q(n)` is the least such count. Fewer than `q(n)` votes are refused. Two signer sets over the same `n` seats, each of at least `q(n)`, share more than `f(n)` seats, and at least one seat outside any `f(n)` faulty seats (`two_quorums_share_a_non_faulty_member`). |
| `Bounds.lean` | R6, R7, R15 | An accepted witness has 1 to 64 committee members and at most 64 steps (`witnessBoundsOk_bounds`), so at most 65 blocks and at most `64 + 128·64 = 8256` committee entries. The spread guardrail in closed form (`spreadOk_iff`). |

The quorum rule was read from `bft_quorum_threshold`, not assumed. The intersection theorem holds for that formula for every committee size, not only up to 64.

### 6.1 Limits of the model

| # | Difference | Consequence |
| --- | --- | --- |
| M1 | Nothing ties the model to the Rust mechanically: no extraction, no differential test. | A Rust change does not change the model. Re-read the model when either crate, `bft_quorum_threshold` or `verify_consensus_v2_qc` changes. |
| M2 | No hash is modelled. | R4, R10, R12 and every "binds" claim rest on collision resistance and on reading the code. No theorem covers them. |
| M3 | No signature is modelled. A signer set is a list of booleans. | The quorum theorems count seats. That each counted vote is validly signed by a distinct member is enforced by the Rust and assumed by the model. |
| M4 | The SP1 guest, the proof system and the Solidity verifiers are not modelled. | No theorem says that a proof accepted on Ethereum came from these functions. |
| M5 | The committee is given. | No theorem is about which committee signed (limit 1). |
| M6 | The field equalities of R12 to R14 and R16 are not modelled. | They are covered by this spec and by review only. |
| M7 | The witness model has the receipt form of R6. The checkpoint function's extra 48-byte checks are not modelled. | No theorem covers them. |
| M8 | The quorum functions use unbounded naturals. | The `usize` overflow refusal in `bft_quorum_threshold` is not modelled. It cannot occur for `n ≤ 64`. |
| M9 | `NavReservePublicValuesV1::validate` and the hex check of R1 are not modelled. | The overlay theorems start after those checks. |

## 7. Open items

| # | Item | Severity |
| --- | --- | --- |
| H1 | The statement does not anchor the first committee (limit 1). The checkpoint public values carry no committee commitment. `PFTLReceiptFinalityVerifierV2.sol` expects ancestry and proven-committee fields that no Rust in this repository produces at this commit. Until a statement function produces them, the guarantee depends on what the deployed verifier pins. | high |
| H2 | Missing Rust tests: no test calls `verify_pftl_uniswap_receipt_witness_v1` or `verify_pftl_uniswap_checkpoint_witness_v1`. R6, R7 and R12 to R16 have no test. Direct refusal tests for contiguous ancestry with valid header binding (R10) and unauthorized cross-step committee changes (R11) are also missing. The finality tests that exist assert `is_err()` and not the error. | high |
| H3 | No differential test runs the Lean executable and the Rust on the same inputs (closes M1). | medium |
| H4 | R16 reports one message for 24 comparisons. An operator cannot tell from the error which field differs. | low |
| H5 | The receipt function decodes `genesis_hash` and `prior_checkpoint_block_id` last; the checkpoint function decodes them immediately after checking the schema (R6). The result is the same refusal, later. | low |
| H6 | Live status was not read. Which program verifying key and which verifier contract are deployed for each route is not recorded here. | medium |
| H7 | A route contribution can have zero eligible value, including after integer conversion. The overlay builder can still return a present zero total, which R2 refuses during R5 validation. Represent zero aggregate value as an absent overlay in both builder and validator under the appropriate compatibility rule. The known-defect test `zero_value_overlay_should_be_absent` records the intended result. | high (reserve-update liveness) |

## 8. How to check this spec

```bash
# Lean: build, list axioms, run the executable checks
cd formal/lean/navcoin-reserve-proofs
lake build --wfail
lake env lean NavcoinReserveProofs/Verify.lean
lake exe navcoin_reserve_proofs_check

# The repository gate (pinned statements, pinned kernel checker)
scripts/check-lean-formal-proofs

# Rust
cargo test -p postfiat-nav-reserve-protocol                    # R1 to R4
cargo test -p postfiat-pftl-uniswap-proofs                     # public value layout, nullifier
cargo test -p postfiat-pfusdc-proofs                           # R8, R10, R11 through the pfUSDC witness
cargo test -p postfiat-ordering-fast computes_supermajority    # R8, R9
cargo test -p postfiat-execution --lib ar07_wrong              # R5

# Limit 1: the V2 verifier's extra fields have no Rust producer
grep -rn "provenCommitteeRoot\|proven_committee_root" --include=*.rs crates programs tools   # no output
```

## 9. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-08-02 | The overlay construction is moved out of the types crate into `crates/nav_reserve_protocol`, so the SP1 guest does not change when a packet helper changes. | `af9ae4e67` |
| 2026-11-11 | The receipt proof stops pinning one route's fee and keeps the 500 basis point guardrail (R15). | `5c74be411` |
| 2026-12-02 | `docs/specs/navcoin-vault-v1.md` lists both crates as open item G2: no spec, no Lean model. | navcoin-vault-v1, G2 |
| 2026-12-02 | This spec is written and the Lean package `formal/lean/navcoin-reserve-proofs` is added. G2 is closed. Open items H1 to H6 are recorded. | this document, v1 |
