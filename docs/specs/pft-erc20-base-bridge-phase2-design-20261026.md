# Phase 2 — From ERC-20 PFT on Base to native PFT

A holder can recover a **pending deposit** after one day. Once the operator commits it,
only a proven lock can release native PFT. There is no timeout refund for committed backing.
Keep the Base transaction receipts and check the finalized Post Fiat execution result before
treating the recipient as paid.

This page describes the bonded lane at `4c467cf3f`. It makes no deployment claim.
Two checks must agree on the same Base block. The committee certifies its receipts root.
The Ethereum settlement witness independently authenticates that root and block hash. Certain genesis
configurations also require the [inbound proof](#42-when-the-inbound-gate-applies).

## 1. Check the lane before depositing

Check the source network, token, vault, native recipient and active lane policy. A new lane
must pin the intended `BondedPFTLock` and token addresses and runtime hashes, the Ethereum
seal emitter and trusted finality inputs. Verify the deployed contracts and their immutable
dependencies against those pins. The vault constructor requires code at both the token and
verifier addresses, and distinct nonzero operator and guardian addresses.

`crates/pft-token-contracts/src/PFTToken.sol` mints the initial supply to the treasury.
Both sides count integer atoms. One PFT is 1,000,000 atoms. Six decimals are specific to this
token. [EIP-20](https://eips.ethereum.org/EIPS/eip-20) makes decimals optional and requires
callers to handle failed transfers. Approve the vault for the intended amount. Clear an
existing allowance before replacing it. A transfer sent directly to the vault creates no claim.

## 2. Follow one deposit

| State | Who acts | Result |
| --- | --- | --- |
| Requested | Holder calls `lock(amount, recipient)` | Escrow receives tokens. The receipt gives a request ID and deadline. No bridge nonce exists for this request yet. |
| Committed before the deadline | Operator calls `commit(id, recipient)` | Escrow pays the vault. `Committed` links the ID to a new nonce. Prove the corresponding `Locked` event. |
| Still pending at or after the deadline | Anyone calls `refund(id)` | Only the original holder receives the refund. The operator loses the reserved bond and intake pauses. |
| Released on Post Fiat | A submitter proves the committed lock | Successful execution consumes the lane nonce and credits the specified recipient once. |

The two Base exits from pending are mutually exclusive. Both delete the deposit. A deadline
alone moves no tokens. The request ID and lock nonce have separate counters starting at zero,
so equal numbers convey no relationship.

## 3. The lock contract on Base

In `crates/pft-token-contracts/src/BondedPFTLock.sol`, the operator funds collateral with
`postBond` and can withdraw at most `bond − reserved`. A request reserves one bond atom
per deposited atom. The amount must be between 10 and `maxLockAmount` inclusive, within
free bond. Recipient length is 1–256 bytes. The contract cannot establish that a holder
controls the named Post Fiat account.

`lock` stores the holder, amount, Keccak digest of the recipient and Base timestamp plus
one day. It pulls the tokens into `PendingPFT`. The vault checks the pinned token code,
uses SafeERC20 and requires exact incoming balance changes for bond, escrow and backing.
Only the vault can instruct escrow to pay.

* **Commit** requires the original recipient digest, releases the reservation and increases
  `backing`. The transfer and `Locked` event identify escrow as the source. The permanent
  `lockRecord[nonce]` retains the original depositor for reconciliation.
* **Refund** reduces both `reserved` and `bond`, increases `slashed` and checks the holder's
  exact balance increase. Slashed tokens remain outside backing and withdrawable bond.
  The pause blocks new requests and commits, including other pending commits. Those holders
  can still obtain refunds at their own deadlines. This contract exposes no unpause function.

<a id="corrections-2026-11-06"></a>

**Historical lanes.** `PFTLockV1.sol` uses direct `lock` or `lockWithPermit` through
`_pullAndRecord`, a configured minimum and maximum, an exact token balance check and an
immediate nonce. Those calls have no pending interval, bonded operator or timeout remedy.
Changing the documentation cannot retrofit a deployed vault.

## 4. Proving a Base Lock on PFTL

`execute_external_lane_release` in `crates/execution/src/external_lane_release.rs` checks
the inbound gate first, then the lock proof, governed caps and committees, and Base finality.
Only then can it apply the release. Missing settlement policy or finality evidence fails closed.

### 4.1 The bridge committee and its lifecycle

`ActiveLane::observe` in `crates/node/src/external_lane_checkpoint_source.rs` checks the
RPC chain, finalized height, head distance and deployed code. Signing re-observes the block.
`verify_external_lane_lock` requires a quorum certificate under the committee active at
execution. A committee move takes effect in the following block. A delayed claimant then
needs the successor's certificate for the original lock.

Verify the epoch and root, route ID and digest, chain, configured confirmation depth, vault
and token addresses and runtime hashes. Checked subtraction of block height from observed
head must reach that depth. Under the certified receipts root, prove the selected vault log
and match nonce, atoms, recipient bytes and their Keccak digest. The node's proof builder
also looks for the corresponding token transfer in that receipt. The committee can delay
a release by withholding signatures. Depth and unanimous signatures alone cannot authorize it.

### 4.2 When the inbound gate applies

At or above a configured `inbound_proof_height`, `crates/execution/src/ethereum_beacon.rs`
requires an additional `proof.inbound` witness. For Base mainnet it checks a beacon transition,
the pinned settlement contract and finalized-hash storage proof, header ancestry and contract
code proofs. This branch accepts Base chain 8453 and rejects Base Sepolia 84532.
Before that gate, the Base settlement verifier supports both networks.

`external-lane-lock-proof --finality-file` supplies the Base settlement witness described
below. `build_external_lane_lock_proof` leaves `proof.inbound` empty. Where the gate applies,
the builder's output alone cannot pass execution. Assemble all required evidence before signing.

### 4.3 Binding the receipt to Ethereum

1. **Establish an L1 receipts root.** `l1_root` in `crates/execution/src/base_finality.rs`
   requires a root on the configured finalized list when no beacon proof is supplied.
   A beacon witness instead requires Base mainnet and a verified SP1 transition from
   the pinned Ethereum bootstrap using its verification key. An RPC response cannot add a root.
2. **Authenticate the seal.** Prove inclusion of `OutputSealed` in that receipts trie.
   `BaseSettlement.registry` names the **seal emitter**. The emitter's own immutable
   `registry` must point to the intended AnchorStateRegistry. Check this at deployment.
   `BaseOutputSeal.sol` pairs Ethereum with Base and Sepolia with Base Sepolia.
   Its `record` requires [a valid game claim](https://specs.optimism.io/fault-proof/stage-one/anchor-state-registry.html#isgameclaimvalid),
   defender victory, nonzero output and at least seven days **from creation**.
   This minimum is additional to the registry's post-resolution review.
3. **Verify the output.** Rust checks emitter, event layout, chain, height and
   `0 < created ≤ resolved ≤ sealed` with the same minimum age. Reconstruct the
   [OP Stack v0 commitment](https://specs.optimism.io/protocol/proposals.html#l2-output-commitment-construction)
   as Keccak of four concatenated 32-byte words in order — zero version, state root,
   message-passer storage root and output header hash. Require equality with the sealed root.
4. **Reach the lock block.** The output header is at most 4,096 bytes. The output height
   must equal checkpoint height plus the number of supplied parents. Follow at most 256
   verified links and match both the checkpoint block hash and receipts root. A valid seal
   for an unrelated fork or an output too distant to prove cannot release this lock.

## 5. Native release and backing

`apply_external_lane_release` checks source, nonce, reserve and window capacity before
crediting the recipient. Checked addition and the account reserve rule must pass.
Retaining a nonce in `released_lock_nonces` prevents replay even after detailed history rotates.

### 5.1 The per-window release cap

The budget is `floor(reserved_atoms × effective_cap_bps / 10,000)` per release window.
A 1,000-atom reserve at 200 basis points permits 20 atoms. An over-budget claim fails
as a whole. Retry the same unused nonce when sufficient capacity is available.
A zero cap stops ingress. Multiple open windows can each spend their budget.

### 5.2 Reconcile both ledgers

| Quantity in atoms | Local check |
| --- | --- |
| Native releases L less native exports E | `0 ≤ L − E ≤ genesis reserve` in `ExternalLaneState` (`crates/types/src/external_lane_types.rs`) |
| Base commitments B less Base payouts P | `backing = B − P ≥ 0` in `BondedPFTLock`. Pending funds, free bond and slashes do not count. |

If every release consumes one genuine equal-value commitment and every payout one genuine
equal-value export, then `L − E ≤ B − P`. For example, commit and release 100 atoms, then
export 30. Net native release is 70. Base backing stays at 100 until payout reduces it to 70.
The local bounds alone cannot establish this cross-chain inequality.

## 6. Return path and independent freezes

`apply_external_lane_export_with_caps` requires an enabled export path and active export root,
debits the sender subject to balance and reserve and restores lane capacity. A configured
`export_freeze_height` stops exports from that height inclusive. Only lanes without settlement
retain the legacy zero-cap export halt.

On Base, the guardian alone can call `freezeExports`. This permanently blocks `release` on
that deployment while permitting intake. It cannot reverse a native debit. Before payout,
`release` calls the immutable verifier's `verifyAndConsume`, checks a nonzero destination,
positive amount within backing and unused withdrawal and burn identifiers. It records both,
decrements backing and checks the exact vault and recipient balance changes. See the
[export design](pft-erc20-base-bridge-phase3-export-design-20261105.md).

## 7. Recovery

Reconcile source chain, vault, nonce, source block hash, recipient and amount against an
independent receipt. `python/postfiat_rpc/external_lane_watcher.py` checks lock records at
the source block. A later deposit cannot justify an earlier release. On disagreement, suspend
client intake, preserve the proofs and request a zero ingress cap. Evaluate each export freeze
separately. A watcher cannot compel governance to act.

## 8. Regression evidence

| Source | What to check |
| --- | --- |
| `crates/pft-token-contracts/test/BondedPFTLock.t.sol` | `testPermissionlessTimeoutSlashesAndPauses`, `testFinalizationExcludesRefundAndFreezeIsIndependent`, `testOnlyMatureAndValidGames` |
| `crates/execution/src/external_lane_release.rs` | `external_lane_l1_seal_rejects_depth_only_forgery_and_early_games`, `inbound_sunset_rejects_valid_committee_only_proofs`, `external_lane_release_after_a_committee_move_needs_the_new_committee` |
| Same Rust module | `external_lane_release_credits_recipient_once`, `external_lane_release_refuses_cap_and_remainder_without_mutation`, `external_lane_export_freeze_is_independent_of_ingress` |

## 9. Risks

The [cross-ledger communication SoK, Theorem 1](https://www.pure.ed.ac.uk/ws/portalfiles/portal/443773307/ZamyatinEtalFC2021SoKCommunicationAcrossDistributedLedgers.pdf)
motivates separating authenticity from progress. This bridge relies on correct deployment pins,
Ethereum finality, the registry, available proofs and a cooperative committee. The intake bond
covers a missed commit only. A committed lock can remain unpaid indefinitely. Refunding it by
elapsed time would allow a later valid proof to pay a second time.

## Appendix: Academic Literature & Standards

1. [SoK: Communication Across Distributed Ledgers](https://eprint.iacr.org/2019/1128) — Alexei Zamyatin et al. (2021), [Theorem 1, asynchronous communication with misbehaving nodes](https://www.pure.ed.ac.uk/ws/portalfiles/portal/443773307/ZamyatinEtalFC2021SoKCommunicationAcrossDistributedLedgers.pdf).
2. [OP Stack / Base Fault Proofs & L1 Settlement Architecture](https://specs.optimism.io/) — Optimism Collective (2024). See [L2 output commitment construction](https://specs.optimism.io/protocol/proposals.html#l2-output-commitment-construction) and [isGameClaimValid](https://specs.optimism.io/fault-proof/stage-one/anchor-state-registry.html#isgameclaimvalid).
3. [EIP-20: Token Standard](https://eips.ethereum.org/EIPS/eip-20#transferfrom) — Fabian Vogelsteller, Vitalik Buterin (2015).

| Source | Local application | Remaining assumption |
| --- | --- | --- |
| [1] Cross-ledger trust | `BondedPFTLock.refund` returns pending funds and slashes collateral | No unilateral recovery after commit |
| [2] OP settlement | `BaseOutputSeal.record` and `base_finality::verify` bind a mature output to a specific receipt block | Correct registry, issuer and bootstrap pins |
| [3] ERC-20 | `BondedPFTLock.lock`, `commit` and `release` check token transfers and balance changes | The pinned token must retain its expected semantics |
