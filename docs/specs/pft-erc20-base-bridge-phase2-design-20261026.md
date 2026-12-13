# Phase 2 design — ERC-20 PFT on Base into native PFT at genesis

**Source review at `db159c4e1`.** The lock and release paths exist. A configured
committee attests the source checkpoint. A destination release draws on a
genesis reserve. This document establishes neither deployment nor independent
verification of Base finality. The October proposal remained below its
research lock threshold. This update records implementation behavior only.

## 1. What a holder receives

A holder locks Base tokens for a named Post Fiat recipient. A submitter supplies
a checkpoint certificate and receipt proof. Only an accepted, finalized Post
Fiat release changes the recipient's native balance. The Base transaction can
succeed while delivery remains pending indefinitely. There is no timeout
allowing the depositor to reclaim a lock unilaterally.

## 2. Units and accounting

`crates/pft-token-contracts/src/PFTToken.sol` mints the initial supply to a
nonzero treasury in its constructor. `decimals()` returns six. One atom is
one millionth of a PFT on this path. No floating-point conversion is needed.

Let `R` be the configured reserve, `L` cumulative native releases, `E` cumulative
exports back into the lane, `B` Base tokens locked and `P` Base payouts, all
in atoms. The two ledgers enforce different local bounds.

| Boundary | Invariant | Enforcement |
| --- | --- | --- |
| Post Fiat | `0 ≤ L − E ≤ R`, remainder `R − (L − E)` | `crates/types/src/external_lane_types.rs` · `ExternalLaneState::check_release_within`, `net_released_atoms`, and `crates/execution/src/external_lane_release.rs` · `apply_external_lane_export_with_caps` |
| Base | `P ≤ B`, contract balance covers `B − P` for the pinned token | `PFTLockV1.release`, `_pullAndRecord` and `test/PFTLockV1Invariant.t.sol` · `invariant_OutstandingIsBackedByBalance` under `crates/pft-token-contracts/` |
| Cross-chain | `L − E ≤ B − P` follows if every release consumes a genuine unique lock and every payout consumes a genuine unique export of equal value | Neither local inequality authenticates the other chain. Pending operations can leave a surplus. |

For example, with 1,000 reserved atoms, a lock of 100 and a release of 100
leave 900 available. Exporting 30 restores availability to 930. Until Base
pays those 30, its outstanding balance is 100 against 70 net released.
A fabricated 10-atom release after payout could satisfy the reserve check
while breaking backing.

## 3. The lock contract on Base

`crates/pft-token-contracts/src/PFTLockV1.sol` binds an immutable token,
runtime code hash, verifier and amount limits. The constructor requires code
at both addresses and a minimum of at least `PFTL_ACCOUNT_RESERVE` (10 atoms).
`_checkLock` checks amount, recipient length (1–256 bytes) and token code.
A length check cannot prove that the intended beneficiary can use the account.

`lock` and `lockWithPermit` feed `_pullAndRecord`. The contract records the
holder, amount and recipient hash under the next nonce, emits `Locked` and
uses `safeTransferFrom`. A wrong incoming balance delta reverts the transaction,
including its event. For allowances, verify the spender, amount, network and
unit scale. When replacing a nonzero allowance, confirm zero first or use a
bounded permit. Direct transfers do not create a lock record.

## 4. Proving a Base Lock on PFTL

Follow `verify_external_lane_lock` in
`crates/execution/src/external_lane_release.rs:167-292`.

1. Match lane, chain and contract. Checked subtraction of block number from
   observed head must reach `confirmation_depth`. Check proof bounds and
   active committee epoch and root.
2. Verify `EthereumExternalEventProofV1`'s checkpoint certificate. Match route
   ID and digest, chain, minimum confirmations, lock and token addresses
   and both runtime hashes to policy.
3. Verify the selected log under the certified receipts root. Decode `Locked`
   from the configured contract. Match nonce, amount, exact recipient bytes
   and their Keccak digest. Return a `VerifiedExternalLock`.

**What an observer actually checks.** In
`crates/node/src/external_lane_checkpoint_source.rs:324-405`,
`ActiveLane::observe` checks the RPC chain ID, reads the `finalized` block,
refuses a higher requested block and checks its distance from `eth_blockNumber`
and the runtime code hashes. `sign_external_lane_checkpoint_vote` re-observes
the selected height and rejects a mismatch or a regressed observed head
(lines 507–521). See `crates/node/src/tests/external_lane_checkpoint_source_tests.rs`
· `observe_refuses_chain_finality_depth_code_and_lane_mismatches` and
`sign_re_observes_refuses_non_members_and_never_signs_two_checkpoints_of_one_block`.

The head, block and root are committee assertions. Depth arithmetic alone
cannot demonstrate L1 data availability, canonical OP derivation, finalized
Ethereum inclusion or resolution of a disputed output. An observer policy
for stronger assurance would derive Base from finalized L1 inputs under
pinned rollup configuration, compare the execution header and receipts root
across independent clients and withhold signatures on disagreement. A claim
based on an output proposal would also need the applicable dispute and
settlement checks. Those checks are absent from this destination verifier.

### 4.1 The bridge committee and its lifecycle

`crates/bridge/src/ethereum_checkpoint.rs` maps `FastSwapCommitteeV1` into
the native quorum verifier in `verify_ethereum_checkpoint_certificate`.
`verifies_distinct_exact_committee_quorum_and_field_binding` tests signer
and checkpoint binding. A lane follows its configured quorum. After a
committee move, `GenesisExternalLane::committee_schedule_at` applies the new
binding from the next block. An outstanding event needs a current certificate.
Rotation depends on governance and a cooperative successor.

## 5. The genesis external lane and the release path on PFTL

`GenesisExternalLanePolicy` selects Base mainnet (8453) or Base Sepolia
(84532) in `crates/types/src/external_lane_types.rs`. The lane reserve is a
genesis allocation. `apply_external_lane_release` (execution lines 565–625)
checks lane source, cap and remaining reserve, then checked recipient balance
and account reserve. It applies an `ExternalLaneReleaseRecord` and credits
the recipient. A duplicate lane nonce fails even when submitted with another
proof. Retention of detailed records and membership in `released_lock_nonces`
are separate concerns.

### 5.1 The per-window release cap

`window_cap_atoms_for_bps` computes
`floor(reserved_atoms × cap_bps / 10,000)` using a widened product.
`ExternalLaneReleaseCaps::cap_bps_at` selects the applicable value.
`EXTERNAL_LANE_RELEASE_CAP_RAISE_DELAY_WINDOWS` is seven. A zero effective cap
stops releases and also blocks export on the gated path. It does not unlock Base
funds. At 200 basis points on 1,000 atoms, a window admits at most 20 atoms.
An attempted 21-atom release cannot be split by the verifier into partial claims.

### 5.2 Detecting and answering a false release

`python/postfiat_rpc/external_lane_watcher.py` · `watch_once` checks Base
records using `_lock_record` at the relevant block. Its cursor advances
after a clean view. See `python/tests/test_external_lane_watcher.py` ·
`test_every_backed_release_is_checked_at_its_own_source_block` and
`test_a_lock_made_after_the_release_does_not_back_it`.

Reconcile each record with an independently derived receipt by source chain,
contract, nonce, block hash, beneficiary and atoms. On disagreement, stop new
locks at the client, preserve both proofs and request a zero cap. A watcher
cannot compel governance to commit it. If two consecutive windows remain
open, exposure can include both budgets even when discovery takes less than
one window. A cap bounds throughput, with no guaranteed lifetime loss bound
below the reserve.

## 6. Return path

`apply_external_lane_export_with_caps` debits the exporter and returns atoms
to the lane. `crates/pft_lane_proofs/src/lib.rs` separates
`verify_external_lane_export_witness_v1` from
`verify_external_lane_checkpoint_witness_v1`. On Base, `release` calls the
immutable verifier's `verifyAndConsume`, rejects reused withdrawal or burn
commitments and excess payout, and checks both sender and recipient balance
deltas after `safeTransfer`. This export path is separate from lock cancellation.

## 7. Recovery decisions

| Observation | Safe response |
| --- | --- |
| Lock exists, no certificate | Retain the original receipt. Wait for the active committee. A second lock has a new nonce and creates a second obligation. |
| Cap exhausted or committee moved | Recheck effective policy and nonce before resubmitting. Rebuild the certificate after a move. |
| Recipient unusable or quorum unavailable | Record the unresolved obligation. There is no generic refund proof, forced rotation or unilateral beneficiary edit. |
| Source proof disputed | Suspend intake and reconcile finalized ledgers. A timer alone cannot establish non-release. |

## 8. Regression evidence

Tests in `crates/execution/src/external_lane_release.rs` include
`external_lane_release_requires_the_attested_confirmation_distance`,
`external_lane_release_rejects_checkpoint_below_quorum`,
`external_lane_release_after_a_committee_move_needs_the_new_committee`,
`external_lane_release_credits_recipient_once`,
`external_lane_release_refuses_cap_and_remainder_without_mutation` and
`external_lane_export_is_halted_by_a_zero_active_cap`. These test local
acceptance rules. They cannot certify the integrity of a quorum's observations.

## 9. Risks

A colluding quorum can certify a fabricated root. A withholding quorum can
strand genuine locks. Correlated control over the observer, signers and
emergency governance weakens all three defenses. No automatic slashing,
independent emergency veto, optimistic challenge period or verified OP light
client is implied. A future refund requires mutual exclusion between a
finalized destination cancellation and every later release, plus a source
verifier consuming the cancellation exactly once.

## Corrections (2026-11-06)

The original pre-genesis deployment sequence is superseded. The lock constructor
requires deployed verifier code. The [Phase 3 deployment design](pft-erc20-base-bridge-phase3-export-design-20261105.md)
describes predicting addresses and runtime hashes, pinning genesis, then
checking actual deployments against those commitments. The cross-chain bound
in §2 remains conditional even after successful deployment.

## Appendix: Academic Literature & Standards

1. [SoK: Communication Across Distributed Ledgers](https://eprint.iacr.org/2019/1128) — Alexei Zamyatin et al. (2021).
2. [OP Stack / Base Fault Proofs & L1 Settlement Architecture](https://specs.optimism.io/) — Optimism Collective (2024).
3. [EIP-20: Token Standard](https://eips.ethereum.org/EIPS/eip-20) — Fabian Vogelsteller, Vitalik Buterin (2015).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] A destination needs authenticated source state and replay protection | Release once per lane nonce from reserved supply | `verify_external_lane_lock` and `ExternalLaneState::check_release_within` | Authenticity and progress depend on the committee |
| [2] Distinguish L2 observation from L1-derived settlement | Certify a receipts root and check declared head distance | `crates/execution/src/external_lane_release.rs:167-276` | No independent L1 derivation or dispute verification |
| [3] Handle token transfer outcomes and allowances | Pin token code and verify actual balance changes | `PFTLockV1._pullAndRecord` and `release` | Six decimals are specific to `PFTToken`, and ERC-20 success cannot establish bridge finality |
