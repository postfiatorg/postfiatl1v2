# NAVCoin Reserve-Bounded Overlay & pfUSDC Bridge Cancellation Guardrails (v1)

**Target** `postfiatl1v2@c845b0632` · `c845b063211e3fe728813d6d34cfa17b9f028632`  
**Scope** Consensus execution, packet construction, Ethereum controller logs, checkpoint verification and Arc conformance.  
**Status** Engineering specification. Section 2 describes the target revision. Sections 3–8 prescribe the changes. No activation or deployment is asserted.

## 1. Executive summary

| Invariant | Acceptance rule |
|---|---|
| Reserve coverage | Only fresh, independently backed principal outside the proven base at the packet cutoff can augment net reserves. Freeze that snapshot and bound subsequent flows separately. A zero base has zero budget. |
| One claim, one disposition | An export can become wrapped supply or return to the original wallet exactly once. A rejected direct deposit can return only to its recorded depositor. Each leg conserves its own asset. |
| Governed finality | Verify every distinct vote under the authority pinned by the route or lane. Use strict signed-power supermajority. Unit weights reproduce every existing count threshold. |

A checkpoint authenticates an external receipts root under a committee assumption. It cannot by itself create NAV backing. The NAV guest authenticates a reserve statement. Validators authenticate the additional PFTL state and its age. The two contributions remain separately auditable.

**Non-goals.** No change to the deployed NAV or export guest binaries, program keys, Ethereum checkpoint signing bytes, FastSwap consensus, Base lane selection, Arc consensus, AMM pricing, token decimals or Orchard circuits. No proxy upgrade, new bridge, relayer trust, retroactive reclassification of finalized packets, automatic refund on timeout or claim of trustless Ethereum finality.

### 1.1 Change map

| Component | Gate on an existing chain | Depends on | Consensus change |
|---|---|---|---|
| 1. NAVCoin reserve-bound overlay (§3) | `H_nav = H_cancel + 10,000` | Cancellation gate, complete NAV commitments, strict scales and vault safety | Check the historical composite once, then enforce live backing, flow and supply limits. |
| 2. Bridge cancel/refund guardrails (§4) | `H_cancel = H_quorum + 10,000` | Quorum gate, authenticated route lineage and receipt index | Bind refunds to both chains, switch controller logs by lineage and disable legacy handoff exports. |
| 3. Weighted checkpoint quorum (§5) | `H_quorum = H_start + 10,000` | Validated roster and governed weights for weighted routes | Pin power and signer policy without changing signed checkpoint bytes. |

Read in component order. Deploy in reverse order. These are rehearsal targets. §7 defines effective heights, prerequisites and new-chain exceptions.

### 1.2 Notation & symbol glossary

| Names | Single meaning throughout |
|---|---|
| `H_start`, `H_quorum`, `H_cancel`, `H_nav` | Finalized rehearsal anchor and three activation heights above. `H_blk` is the PFTL block being evaluated. |
| `H_base`, `H_cutoff`, `H_sub`, `H_fin`, `H_exec` | Inclusive base reconciliation height, end-of-block packet snapshot, submission, finalization and price use. A prime denotes the next packet. `H_tree` selects a PFTL receipt prefix. |
| `epoch`, `t`, `age_blocks` | NAV packet epoch, original lot credit or retirement height, elapsed PFTL blocks since that height. |
| `V`, `Vᵢ`, `U`, `aᵢ` | NAV units per USD, settlement atoms per USD for row i, share atoms per share, remaining settlement atoms in that row. |
| `R`, `O`, `O_prev`, `T` | Proven net reserve, frozen overlay, prior finalized overlay and snapshot total `T = R + O`, all in NAV valuation units. |
| `S`, `S_live`, `nav_px`, `dust` | Packet supply and projected circulating supply in share atoms, valuation units per whole share and floor remainder. |
| `shares_added`, `shares_redeemed`, `shares_burned_direct` | Primary mints, primary redemptions and direct burns in share atoms since cutoff. |
| `credit`, `debit`, `flow_in`, `flow_out`, `net_flow`, `gross_flow` | Cumulative eligible backing added and removed, charged issue and redemption volumes, their difference and sum since cutoff. All in NAV valuation units. |
| `H`, `K`, `ABI`, `D`, `L`, `B16/B32/B64` | Domain-separated SHA3-384, Keccak-256, Solidity `abi.encode`, hex decoder, length prefix and big-endian encoders (§§3.4, 4.1). |
| `pkt_hash`, `tree_root`, `debit_hash`, `digest_tuple` | PFTL export hash, global receipt root, export receipt hash and upgraded handoff tuple. `packetDigest` is the distinct Ethereum digest. |
| `authorized`, `native`, `claims`, `wrapped`, `imports`, `other`, `qty`, `locked` | Route supply and its five partitions, NAV atoms moved and separate ERC-20 vault liability (§4.5). |
| `n`, `k`, `wᵢ`, `W_total`, `W_signed`, `quot`, `rem` | Roster size, distinct verified signer count, member power, total and signed power, quotient and remainder of `2n / 3`. |

Field names in layouts retain their code meanings. Subscripts index rows or members. All heights are PFTL unless explicitly qualified as Ethereum or Arc.

## 2. Codebase grounding & vulnerability audit (`postfiatl1v2@c845b0632`)

Line numbers are inclusive in the target tree. Paths in the tables are repository-relative. Subsequent references use the same file names. Proposed identifiers first appear in the normative sections.

### 2.1 Reserve and execution boundaries

| File and lines | Symbol and current behavior | Required protection |
|---|---|---|
| `crates/nav_reserve_protocol/src/lib.rs:1-50,52-81,83-153` | `nav_reserve_subscription_composite_source_root_v1` validates the statement, 48-byte hex root and nonzero overlay, checked-adds the total and hashes a textual preimage under `SUBSCRIPTION_COMPOSITE_SOURCE_ROOT_DOMAIN_V1`. Lines 11–14 explain the host boundary. | No ratio, absolute, growth or age budget. Keep the V1 vector intact. |
| `crates/types/src/nav_reserve_public_values.rs:1-27,29-109,111-210` | `NavReservePublicValuesV1` is 584 big-endian bytes, magic `PFNAV001`, version 1. Each `NavReserveTrustCountsV1` totals the source count, 1–64. Gross less liabilities equals net and the sum of classified values. | The statement contains neither PFTL overlay rows nor a proof of their economic disjointness. |
| `crates/types/src/account_owned_asset_types.rs:863-887,941-1019,1137-1154,1208-1228,3802-3883` | `NavTrackedAsset` selects the finalized packet. `NavReservePacket` checks nonzero price, proof plus overlay and gross less liabilities. `NavProofProfile` binds proof, trust and time settings. | The stored split supports a prior-epoch comparison. The packet alone does not enforce it. |
| `crates/types/src/market_nav_asset_types.rs:540-660,729-758,961-994,1017-1042` | Profile validation selects `nav_reserve_proof_profile_id_v2` for reserve V1. `nav_per_unit_floor_with_unit_scale` and `nav_amount_claim_ceil` scale by share precision. | Preserve profile identity and distinguish valuation units from share atoms. |
| `crates/execution/src/nav_vault_asset_execution.rs:170-238,476-575,576-644,645-719,726-765,1217-1251` | `vault_bridge_atoms_to_nav_value_with_mode` floors conversion. `nav_subscription_reserve_overlay_with_mode` selects matching retired NAV subscriptions, subtracts releases, checks active bucket and counted receipt, then clamps route reserves to remaining active outstanding backing per settlement asset. Sorting follows allocation of that backing. `nav_sp1_subscription_source_root` is the separate legacy aggregate composition. | Retirement need only be nonzero. No proof cutoff, component lifetime or source-specific age. A per-asset scan cannot by itself arbitrate competing routes globally. |
| `crates/types/src/account_owned_asset_types.rs:1803-1828,2027-2051,2245-2260,2293-2346,2408-2420` | `VaultBridgeDepositRecord`, `VaultBridgeReceipt`, `VaultBridgeBucketState` and `VaultBridgeAllocation` expose evidence, counted/expiry heights, distinct allocation pools and retirement/release data. | A bucket update does not date each contribution. |
| `crates/types/src/market_nav_asset_types.rs:2546-2558,3072-3112,5038-5071` and `crates/execution/src/pftl_source_settlement.rs:1-31,49-62,74-88` | `PftlUniswapSourceCustody` separates principal, spread and escrow outside the route witness. `pftl_legacy_principal` subtracts source principal from the aggregate. | Neither the aggregate nor a source row dates principal at this revision. |
| `crates/execution/src/nav_sp1_verifier.rs:19-44,60-81,106-144,146-170,216-295,297-313` | `NavReserveVerifyContext`, `validate_nav_reserve_public_values_context` and `verify_nav_reserve_sp1_groth16` bind proof, identity, epoch, observation window, expected net, source and valuation trust roots and controlled-source policy. | Context currently consumes a precomputed overlay and selects V1 composition. The legacy decoded aggregate has no authenticated observation cutoff. |
| `crates/execution/src/nft_escrow_asset_execution.rs:2517-2569,2616-2669,2670-2736,2741-2786` | Both SP1 branches subtract overlay from submitted total. Only `NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1` requires the exact positive-supply floor over that total here and populates the decoded split. | Check the proof independently before deriving a cutoff-dependent overlay. |
| `crates/execution/src/nft_escrow_asset_execution.rs:2788-2849,2896-2898,2900-2972,3027-3061,3536-3555,3617-3628` | `NavReserveChallenge` exempts ledger-transparent and legacy SP1, omitting reserve V1. Challenge can halt the asset. `NavEpochFinalize` installs packet supply and price. Direct mint checks supply headroom and can retire an allocation. | Add the missing exemption before bonding. Recheck the snapshot at finalization and bound subsequent issuance. |
| `crates/execution/src/nft_escrow_asset_execution.rs:860,900-965,1553-1569,1659-1681` | `AssetExecutionCompatibility` carries `navcoin_vault_safety_v1_activation_height` and `navcoin_valuation_scale_v1_activation_height`. The latter resolves genesis first. | Preserve historical evaluation at the executed height. |

### 2.2 Cancellation and custody boundaries

| File and lines | Symbol and current behavior | Required protection |
|---|---|---|
| `crates/bridge/src/ethereum_receipt.rs:13-18,43-51,146-160,213-239` | `PacketCancelledEventV1`, `verify_packet_cancelled_event` and `decode_packet_cancelled_event` cover emitter, three commitments and two times. | No explicit wallet, recipient, assets, route, amounts or block number. |
| `crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol:4-13,35-55,74-94,112-125,176-241,281-368` | `MintPacket`, `consumeMintOnly` and `cancelExpiredPacket` share three replay maps. `_packetDigest` excludes receipt fields. `PacketCancelled` emits their separate replay commitment. | The wallet and route ID are outside the packet. Preserve proof acceptance and the shared fence. |
| `crates/ethereum-contracts/src/PFTLUniswapHandoffController.sol:32-41,1197,1270-1318,1336-1424,1671-1690,1759-1866,1882-1906` | `PacketReplayRegistry.consumePacket` and `cancelPacket` share source keys. `MintAndSwapPacket` has `source_wallet_hash` and `settlement_amount_atoms`. Its full tuple enters the digest. `cancelExpiredPacket` checks config, verifier, amounts and expiry. | This controller has its own verifier and raw source-packet hash convention. Its cancellation event is also V1. |
| `crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol:40-83,122-124,138-142,228-311,395-423` | `verifyAndCancelExpired` uses `_consumeReceipt`, checks canonical proof outputs, ancestry and replay, sets `activeReceipt`, calls the market, clears it and emits `ReceiptCancelled`. | The active hash alone cannot be inverted to recover sender. The verifier event cannot substitute for the controller log. |
| `crates/pftl_uniswap_proofs/src/lib.rs:262-320,321-382,391-460` and `crates/pftl_uniswap_proofs/src/v2.rs:167-227` | `verify_receipt_witness` checks finalized inclusion, route state and exact schema-2 export. Lines 408–448 bind route, both assets, source wallet, receipt root/hash, digest, recipient, amounts, deadline and source height. V2 appends segment, stable export identifier, authorities and base commitment. | Use these primary-market outputs without attributing them to the handoff verifier. A receipt can occur in multiple trees. |
| `crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol:55-61,163-199,238-284` | `depositV2` measures receipt and records `RefundableDeposit` for direct ingress. `refundRejectedDeposit` checks verified route and ID, marks refunded and pays exactly. `withdrawWithProof` fences withdrawal and burn IDs. | `RejectedDepositRefunded` logs depositor and amount. Route binding resides in storage. |
| `crates/execution/src/nav_vault_asset_execution.rs:1498-1542,3126-3154,3291-3378,9253-9298` | `apply_arc_deposit_cancel` checks recovery gates, finality kind, unused evidence and authority or objective rejection. Claim creates a counted receipt and supply allocation. The Arc verifier checks proof commitments, Groth16 and ingress values. | A cancelled deposit cannot also supply overlay principal. |
| `crates/types/src/market_nav_asset_types.rs:2399-2405,2663-2750,3072-3160,3182-3248,3392-3415` | `PftlUniswapConsensusExportPacket` stores wallet, amounts, nonce, recipient, heights, status and optional digest/schema. `PftlUniswapConsensusRouteState` stores both assets, policy, packets and five supply terms. Route hashing includes the export digest when present. | No source receipt root/hash fields on the export. Recover them from consensus receipts. |
| `crates/types/src/transactions_mempool_receipts.rs:3769-3809,4014-4031` and `crates/execution/src/nft_escrow_asset_execution.rs:4392-4417` | `PftlUniswapRefundSourceOperation` signs a proof commitment with no declared event/head heights. Dispatch conditionally calls `verify_source_refund` before applying. | Restrict the replay bypass to historical execution. Sign all new selectors. |
| `crates/execution/src/pftl_uniswap_ethereum_verification.rs:162-186,235-277,290-301,340-378,414-467,502-534` | **Gap 1.** Line 248 discards `_checkpoint`. Unlike consume and return, refund omits `require_operation_heights`. **Gap 2.** Lines 265–269 compare digest, source packet and times but ignore `event.source_receipt_commitment`. | Existing certificate, route, depth and trie checks still run for verified routes. Add the two missing bindings and direct V2 field comparisons. |
| `crates/execution/src/nav_vault_asset_execution.rs:6789-6834,6870-6909,6948-6975,6977-7088,7115-7182,7201-7220,7312-7399` | Export records the locked debit. `apply_pftl_uniswap_refund_source` verifies status, canonical audit hash and refund window, credits the packet owner, moves claims to PFTL and records `source_refunded`. Consume and return move supply separately. | Keep the locked debit authoritative. An audit hash alone proves no Ethereum outcome. |

### 2.3 Checkpoint boundaries

| File and lines | Symbol and current behavior | Required protection |
|---|---|---|
| `crates/bridge/src/ethereum_checkpoint.rs:1-57` | `verify_ethereum_checkpoint_certificate` validates committee, canonical votes and domain, compares count at line 38 and verifies every signature. `EthereumCheckpointVerificationError` wraps `FastSwapCodecError`. | Equal-weight authority is implicit in a FastSwap-specific interface. |
| `crates/types/src/fastswap_types.rs:18-25,96-110,129-140,148-267` | `FastSwapCommitteeDomainV1` requires 4–64 validators and `(2*n)/3+1`. `FastSwapValidatorV1` has ID and key only. `FastSwapCommitteeV1::computed_root` checks roster order and conditionally prefixes the scheme. | Preserve both historical root encodings and signature profiles. |
| `crates/types/src/ethereum_bridge_types.rs:1-43,45-143,145-202,238-278` | `EthereumRouteVerificationPolicyV1`, `EthereumFinalizedCheckpointV1`, `EthereumCheckpointVoteV1` and `EthereumCheckpointCertificateV1` use FastSwap domain, hashes, bounds or errors. Depth is checked addition. Votes are strictly ordered. | Replace type coupling while retaining every signed and serialized byte. |
| [`crates/arc-conformance/src/lib.rs:12-16,60-110,117-233,235-268`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/crates/arc-conformance/src/lib.rs#L12) | `Validator` carries `voting_power: u64`. `verify_fixture` binds the previous-height set, deduplicates addresses, rejects zero-power **signers**, verifies Ed25519 and checks strict two-thirds in checked `u128`. | The roster sum itself admits a silent zero. Share accounting while preserving Arc preimages. |
| `crates/execution/src/pftl_uniswap_ethereum_verification.rs:359,380-412` and `crates/execution/src/external_lane_release.rs:201-236` | Ethereum route lookup pins epoch and root. Base checks its active committee before line 217. | Neither caller may let a certificate choose the policy. |
| `crates/node/src/ethereum_checkpoint_signing.rs:335-370,501-559` and `crates/node/src/external_lane_checkpoint_source.rs:658-727` | Assembly verifies at line 368. Base sorts and truncates to count quorum before line 687 and verifies again at line 711. | Keep count truncation exclusive to equal-weight Base. Coordinate signer and executor authority resolution. |

## 3. Pillar 1 — NAVCoin reserve-bounded overlay guardrail

### 3.1 Quantities and immutable policy

#### Two authenticated heights

1. Set `cutoff_height = H_cutoff = values.observation_not_after`. The proof binds this exact end-of-block boundary. Require equality with the stored packet's `observation_not_after`. The signed operation already binds `sp1_public_values` and `source_root` (`transactions_mempool_receipts.rs:902-918`). No separate unsigned selector or guest field is added.
2. Set `H_base = values.observation_not_before`. The **new host and source policy** requires the proven base to account for surviving principal through this inclusive watermark, net of all subsequent removals through `H_cutoff`. Exclude later credits from the base. Only surviving credits in `(H_base, H_cutoff]` can enter the overlay. A retirement exactly at `H_base` contributes zero. Equal endpoints give an empty overlay.
3. The guest authenticates the interval and bounds observations (`tools/nav-reserve-proof/crates/reserve-proof-types/src/lib.rs:513-551,615-636`). It does not attest ledger completeness or this economic partition. Admit only manifests reconciled on that basis, including pending liabilities. A manifest unable to separate the two populations must reconcile through `H_cutoff` with equal endpoints or remain ineligible. Never infer proof coverage from lot age.
4. Require `H_cutoff < H_sub` and `H_sub − H_cutoff ≤ MAX_SUBMISSION_LAG_BLOCKS = 10`. At finalization and use require `H_fin ≤ H_exec ≤ H_cutoff + MAX_PRICE_USE_WINDOW` with `MAX_PRICE_USE_WINDOW = 100`. At finalization evaluate the upper bound at `H_fin`. All tighter profile, policy and existing freshness limits still apply.

#### Policy projection

Use `V = values.valuation_scale`, `U = 10^asset.precision` and `S = operation.circulating_supply` at cutoff.

For the reserve verifier define `NavOverlayPolicyV1` as the following immutable host projection of the validated profile and its bound valuation unit. The live projection is identical for all existing and newly registered reserve V1 profiles. No operation, issuer or node setting can override it. The protocol bounds also apply to direct helper calls.

| Field | Type | Live value | Validation and rationale |
|---|---|---:|---|
| `max_overlay_bps` | u16 | 1,000 | 1–2,500 inclusive. Ten percent limits reliance on short-lived balances. The helper refuses any budget above one quarter of proven reserves. |
| `max_overlay_abs_units` | u64 | `100_000 × V` | Positive, at most this value. Caps exposure even for large pools. |
| `max_overlay_epoch_delta_units` | u64 | `10_000 × V` | Positive, at most both this value and the absolute cap. Ten full growth steps consume the absolute budget. |
| `max_overlay_age_blocks` | u64 | 100 | 1–100 inclusive, matching the pricing horizon in `crates/types/src/core_chain.rs:269-271`. Profile bounds can shorten validity. |
| `bootstrap_max_overlay_units` | u64 | 0 | Zero is the only valid encoding. No overlay-funded bootstrap. |

The amounts are protocol risk limits in whole USD valuation units scaled by V. For a six-decimal profile the two budgets are 100,000,000,000 and 10,000,000,000. They are independent of the A666 token caps in `PFTLUniswapPrimaryMarketV2.sol:97-99`.

1. Derive V with `valuation_unit_scale_strict`, require exact equality to the proven scale and require `nav_reserve_valuation_unit_id(nav_asset.valuation_unit)` to equal the profile and proof IDs (`nav_reserve_public_values.rs:212-218`). Reject unrepresentable scales or products.
2. Preserve `NavProfileRegisterOperation::to_profile` and the ID preimage (`transactions_mempool_receipts.rs:1423-1498`, `market_nav_asset_types.rs:729-758`). The fixed projection avoids re-keying the profile embedded in existing guest outputs. The policy hash below commits its evaluated values.
3. For existing unit IDs that cannot be reproduced from the asset’s valuation unit, deny new reserve use with `nav_reserve_valuation_unit_mismatch`. Never rewrite an existing profile.

All sums, differences, products, height increments and narrowing conversions are checked. Use unsigned big-endian fixed widths for new binary commitments. Use `u128` intermediates for scale, multiplication, floor and ceiling, then require a `u64` result for amounts, prices and heights. Only explicitly specified positive differences saturate.

#### Quantitative design limits

These are proposed risk and sizing assumptions. For time planning take **5 seconds per PFTL block**. The chain header has optional `block_time_ms` (`core_chain.rs:1235`), with no fixed cadence implied by that field. Measure cadence, proof latency and settlement tails in rehearsal. Consensus always uses heights.

| Limit | Calculation and consequence |
|---|---|
| 1,000 bps | Require at least 10 proven units per unproved unit. With `R = 100,000` whole units the limit is 10,000. Even total overlay loss affects at most `1/11` of snapshot assets, about 9.09%. The helper ceiling of 2,500 bps would allow `1/5` and is never the live setting. |
| 100,000 absolute, 10,000 growth and `EPOCH_FLOW_CAP = 10,000 × V` | The absolute ceiling takes over at 1,000,000 proven whole units. Ten maximum positive steps from zero reach it. One packet can turn over at most one such step after cutoff, counting both directions. The ratio and remaining absolute headroom can bind earlier. |
| `MIN_INTAKE = 10 × V`, `MAX_OVERLAY_ROWS = 1,024` per asset | Ten whole units per new credit limits a full flow budget to 1,000 credits. At that floor 100,000 could still fund 10,000 rows, and partial debits leave dust. Independently bound outstanding unreconciled rows to the next power of two above 1,000. Retain smaller remainders. |
| Host witness size | §3.4 uses 224 bytes per allocation and `208 + len(route_id)` per principal, at most 464 (`transactions_validation_helpers.rs:12-29`, `core_chain.rs:287`). Thus at most `104 + 1,024 × 464 = 475,240` encoded bytes per asset snapshot, one checked conversion per row and one streaming row hash. This bounds encoded input, excluding allocator overhead and provenance indexes. Guest public values stay 584 bytes and guest sources stay capped at 64. |
| 100 blocks of lot age and price validity | Budget 60 blocks (300 s) for confirmation and settlement, 20 (100 s) for relay and 20 (100 s) for external reorg or retry margin. Total 500 s, matching the numerical route age limit in `core_chain.rs:271`. Keep the two clocks independent. No relaxation of bridge finality. |
| 10 blocks of submission lag | Allocate 50 s of the 500 s horizon to proving and submission, leaving at least 90 blocks before the outer deadline. Check that the profile challenge delay also fits before enabling pricing. |
| 10,000 blocks between gates | 2,000 for governance review, 3,000 for validator rollout and 5,000 for soak tests give 10,000 s + 15,000 s + 25,000 s = 13 h 53 min 20 s per step. Delay an uncommitted target if review, upgrade or replay is incomplete (§7.2). |

### 3.2 Conservation and admission

`subscription_overlay_atoms` denotes the derived **NAV valuation units** O, identical to `value_nav_units` and the packet's `consensus_overlay_value`. It is a mathematical name, never a wire input. For settlement row i with remaining atoms aᵢ and strict settlement valuation scale Vᵢ, convert each row before summing. Never round up collateral.

```text
R       = gross_assets − total_liabilities = values.verified_net_assets
        = cryptographically_verified_value + attested_value + controlled_value
O       = Σ floor(aᵢ × V / Vᵢ)
T       = R + O = operation.verified_net_assets
O       ≤ floor(u128(R) × u128(max_overlay_bps) / 10_000)
O       ≤ max_overlay_abs_units
O.saturating_sub(O_prev) ≤ max_overlay_epoch_delta_units
R = 0   ⇒  O = 0
S > 0   ⇒  nav_px = floor(T × U / S) = operation.nav_per_unit > 0
           T × U = S × nav_px + dust,   0 ≤ dust < S
           ceil(S × nav_px / U) ≤ T
```

The identity follows by Euclidean division. A larger price violates coverage, a smaller price violates exact pricing. Never classify O as guest-verified value.

#### Supply and bootstrap

1. Require `S` to cover cutoff issued supply including live shielded balances and never exceed the asset's configured maximum when present. Use the issued inventory in `crates/execution/src/issued_asset_ledger_helpers.rs:1386-1410,1462-1476,1517-1617` and the family/Orchard aggregation pattern of `nav_vault_asset_execution.rs:3228-3261`.
2. External claims and wrapped supply are already in native external custody. Do not add them twice. S can include reserved issuance headroom, as in `nft_escrow_asset_execution.rs:3536-3555`.
3. For zero supply require zero issued inventory, O zero and `nav_px = V` as a one-unit reference price. This creates no mint headroom. Zero proven reserves with positive S fail the price rule.

#### Predecessor and cutoff monotonicity

1. Require `epoch = nav_asset.finalized_epoch.checked_add(1)`. With finalized epoch zero require an empty finalized hash, no finalized packet for this asset and epoch = 1, then use `O_prev = 0`.
2. Otherwise require exactly one finalized packet for this asset at epoch−1, selected by `finalized_reserve_packet_hash`, matching issuer, profile and reserve schema. Validate the stored split, decode its stored public values and require its observation endpoints and net to match the packet. Set `O_prev` to its actual `consensus_overlay_value`, including on the first gated epoch.
3. Require `H_base ≥ H_nav − 1` and `H_cutoff ≥ H_nav`. Both endpoints must be nondecreasing, using the predecessor's observation end as the minimum base on the first gated transition.
4. A successor to a gated packet must satisfy `H_cutoff′ > H_cutoff` and `H_cutoff′ ≥ H_fin` for that predecessor. Reject regression or reuse with `nav_overlay_cutoff_regressed`.
5. Never substitute a pending, challenged, superseded or missing packet. A decrease consumes no positive budget. Subsequent growth starts from the reduced finalized value.

### 3.3 Deterministic component reconciliation

#### 3.3.1 Cutoff-height snapshot

1. Use the finalized ancestor at the **end of `H_cutoff`**, after all transactions. For each governed asset checkpoint its lots, releases, source and bucket balances, route bindings, backing evidence, inventory, pending liabilities and cumulative counters. Retain the last ten completed heights before execution, including the oldest admissible cutoff. Use immutable versions or an equivalent authenticated replay view. A builder and validator must resolve the same state root. Never substitute a tip, RPC answer or partial history.
2. At submission derive the exact §3.4 rows from that version. Validate all dates against `H_cutoff`. A record dated later **inside that version** is malformed. A genuine subsequent event belongs only to the flow ledger until the next cutoff. This distinction applies equally to deposits, retirements, releases, mutations and compaction.
3. Store an immutable snapshot record keyed by `(asset_id, epoch, reserve_packet_hash)` with the ancestor ledger root, both endpoints, counter origins, cutoff inventory, §3.4 rows, policy hash and composite. Pin it through finalization and active use even after the rolling history advances. Identical ancestor versions may share storage. Release pinned rows on supersession, rejection or expiry once no longer needed for pricing or finalization. Retain the commitment for replay. Do not append anything to the guest or route witness.
4. Commit the link separately from the composite. Define `snapshot_id = H("postfiat.nav_cutoff_snapshot.v1", D(packet_id) || B64(H_base) || B64(H_cutoff) || D(ancestor_ledger_root) || D(source_root) || B64(S) || B64(nav_px))`. Use the finalized header's 48-byte `state_root` at cutoff as `ancestor_ledger_root`, including the complete ledger commitment (`state_commitment.rs:57-101`). On submission independently persist `snapshot_id` on the packet and in the snapshot index. At finalization pin the same ID on the active asset. Require equality with the recomputed ID, key, root, origins and frozen packet fields. Missing or conflicting records fail closed.
5. Extend the full state commitment next to `state_commitment.rs:1664-1678,1884-1923,2903ff`. Commit packet and active IDs as canonical lowercase hex strings, index entries sorted by packet ID and asset counters sorted by asset ID. Use the existing canonical field encoders with distinct prefixes `ledger.nav_cutoff`, `ledger.nav_flow`. Commit the same fields through the keyed ledger path when selected (`state_commitment.rs:57-79`). Omit all new state before activation. The authenticated ancestor and frozen composite commit the snapshot contents. A cached projection must reproduce them on restore. Never hash the current block's own root into itself.

#### 3.3.2 Provenance and reconciliation

1. **Verified ingress.** Admit only finalized `NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1` deposits. Require the exact active bucket, immutable policy, source domain, impairment factor 10,000 and `allocated_atoms() ≤ counted_value_atoms`. For every counted receipt in a contributing bucket require one finalized deposit matching `bridge_deposit_evidence`, asset and policy, nonempty proof and public-value hashes, positive finalized and counted heights through cutoff and canonical `vault_bridge_deposit_claim:{evidence_root}`. Recompute `vault_bridge_deposit_evidence_root` (`account_owned_asset_types.rs:1575-1583`). Enforce unique receipt IDs and unique (route binding, deposit ID).
2. **Backing.** Check `ensure_vault_bridge_receipt_fresh` with the pinned settlement profile (`nav_vault_asset_execution.rs:9524-9545`). Require qualifying counted value to cover all allocated atoms. A mixed or unverifiable bucket fails closed. Enforce these invariants at admission and maintain indexed totals, evidence status and earliest effective expiry on each mutation. Do not allocate counted claims again.
3. **Allocations.** Select unique `VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION` IDs via `nav_subscription_consumer_matches` (lines 17–22, 476–549). Compute `aᵢ = amount_atoms.checked_sub(released_atoms)`. Skip unretired allocations. Reject retirement before creation or after cutoff. Validate releases before skipping zero remainders. Exclude `t ≤ H_base` before testing age. Require exact counted receipt and active bucket, with remaining claims within receipt and bucket capacity.
4. **Releases.** Append `last_release_height: u64` to `VaultBridgeAllocation`, default zero and omitted at zero. On each gated release (lines 1154–1182) set it to `H_blk`. When nonzero commit `released_atoms`, then `last_release_height` as canonical u64 fields under the allocation prefix (`state_commitment.rs:3860-3898`). In each version require `retired_at_height ≤ last_release_height ≤ version height` for nonzero release heights. Historical releases are covered by the first gated base. Sum unreleased subscriptions across **all** consumers against `nav_subscription_allocations_atoms`. The conversion at lines 4532–4556 already transfers capacity out of outstanding supply.
5. **Source custody.** Extend `PftlUniswapSourceCustody` with trailing `principal_by_height: BTreeMap<u64,u64>` and `last_principal_update_height: u64`, default empty/zero and omitted when empty/zero. Commit in the existing sorted JSON row (`state_commitment.rs:1884-1898`). Keys serialize as minimal unsigned decimals and iterate numerically. Reject duplicate keys, zero entries, keys outside the activation-to-last-update interval, future last updates or negative residual. Unmapped principal equals `principal_atoms − sum(map.values())` and includes the opening balance. It never contributes to the overlay.
6. **Fold before debit.** On each nonzero mutation remove keys older than 100 blocks at `H_blk` without changing total principal. Add only new base principal at `H_blk`, coalescing same-height credits. Debit newest mapped keys first, deleting exhausted entries, then unmapped principal. Record the update height even on a zero closing balance. Never refresh old keys. At most 101 heights remain per map. Keep original provenance for reconciliation even after folding. Apply atomically in `pftl_source_settlement.rs:49-62,74-88`, `b23_facility.rs:9-38` and `nav_vault_asset_execution.rs:5648-5656,6133-6171,6266,6311-6312`.
7. **Route attribution.** Require `sum(source principal) ≤ settlement_reserve_atoms` per route. Index the latest reserve update from `primary_subscription`, `private_primary_subscription`, `redemption_funded`, `primary_redeemed` and `private_primary_redeemed` receipts (lines 4900, 5716, 5940, 6167, 6388). At cutoff it must cover every source update without exceeding cutoff. Require matching credit evidence at each lot height. Only live, unpaused schema-2 routes with exact `pftl_source_asset_check` binding contribute. Exclude pooled residual, untracked private flows, spread, escrow, reservations and entitlements.
8. **Age.** For each remaining `H_base < t ≤ H_cutoff` require `age_blocks = H_cutoff − t ≤ 100`. Once a route has gated principal activity, also require `H_base ≥ max(0,H_cutoff − 101)` even for an empty map. Thus a folded key cannot silently qualify. **Allocation-only carve-out** — without gated route principal activity this compaction guard does not apply. Individual allocation age, observation span and receipt freshness still apply. Reconcile expired principal into a later base, never re-date it.
9. **Global capacity.** Group all routes and NAV assets by actual source bucket. Require both (i) aggregate source principal plus spread and reservation escrows and (ii) full issued source series including live shielded custody to fit `outstanding_vault_bridge_atoms`. These overlapping tests are independent. Reject any shortfall before assigning backing. Convert each qualifying allocation and each (route, series, credit height) separately. Omit zero conversions from the encoded rows only. Preserve every atom in custody.

#### 3.3.3 Bounded intake and next-epoch accounting

1. Enforce the budget **before** creating or increasing a NAV principal lot. Serialize by canonical block and transaction order across every route of the asset, including direct retirements and reserve funding. Require the new credit alone to convert to at least `MIN_INTAKE`, even if coalesced. Reserve at most `MAX_OVERLAY_ROWS` distinct outstanding unreconciled keys per asset, counting sub-floor remainders and folded but unreconciled lots. Free a slot only on exhaustion or finalized base reconciliation. No new intake without an active gated price and available budget.
2. Stage the §3.5 flow, exposure and coverage checks on the whole operation. If any bound fails, reject **only that operation**, including any dependent mint. No partial allocation, priority queue, discarded excess or persistent reservation of flow. An independent deposit remains ordinary custody until admitted. A new receipt cannot dilute a contributing bucket's verified coverage or shorten its backing horizon. Isolate it in a distinct eligible bucket or reject the conflicting write. A failed subscription retains its prior releasable escrow. Every qualifying admitted nonzero row is mandatory at cutoff. Validators still reject an incorrect packet or an overstatement.
3. A post-cutoff subscription retirement introducing fresh principal starts a lot on its actual retirement height (`nav_vault_asset_execution.rs:1253-1411`). A transfer of previously counted value retains its original age and cannot create a second lot. A release or redemption reduces its actual funding lots once. Age or folding transfers no value. At `H_cutoff′` take the then-current remaining atoms, including all changes through that block. Surviving lots through `H_base′` belong solely to the reconciled proof base, later eligible survivors solely to the overlay. A fully spent lot contributes zero. If a lot has expired or compacted, advance the base through it and reconcile its disposition before claiming the new price.
4. Require an asset-level roll-forward in settlement atoms for each source and allocation. Opening plus admitted credits equals ending mapped plus unmapped balances plus actual debits, counting transfers between custody classes once per side. Rebuild `T′ = R′ + O′` from scratch. Never add prior totals or rededuct flows already reflected at the new cutoff. If reserve value falls or eligibility changes, advance the base to include the affected balances or supply corrected evidence. Admission limits protect against unsolicited intake, not genuine losses.

### 3.4 Canonical host commitments

Define `H(domain, bytes) = SHA3-384(ASCII(domain) || 0x00 || bytes)` following `nav_reserve_protocol/src/lib.rs:65-81`. Concatenate without delimiters except as specified. `B16/B32/B64` encode unsigned widths in bits, `L(bytes) = B32(byte_length(bytes)) || bytes`. Text is exact UTF-8 without normalization. `D(hex_text)` strictly decodes 96 lowercase hex digits to 48 bytes. Use raw digests internally and lowercase hex without prefix externally.

Sort allocation rows by allocation ID and principal rows by (route ID bytes, series ID, numeric height). Reject duplicate sort keys. `controller20` is the decoded 20-byte `handoff_controller`. Bind the stable route identity here because a pricing epoch changes `route_config_digest` when it references the newly finalized packet (`nav_vault_asset_execution.rs:6434-6441,6487-6496`). Encode the following fields in order. In the grammar, identifiers inside D denote the corresponding ledger hex strings, including the source-series asset ID.

```text
allocation = D(allocation_id) || D(asset_id) || D(bucket_id) || D(receipt_id)
          || B64(amount_atoms) || B64(released_atoms) || B64(retired_at_height)
          || B64(value_nav_units)
principal  = L(route_id) || B64(ethereum_chain_id) || controller20 || D(settlement_asset_id)
          || D(series_id) || D(bucket_id) || B64(credit_height)
          || B64(last_principal_update_height) || B64(remaining_atoms) || B64(value_nav_units)
rows       = D(nav_asset_id) || D(valuation_unit_id) || B32(allocation_count)
          || concat(allocation) || B32(principal_count) || concat(principal)
overlay_source_root = H("postfiat.nav_subscription_source_root.v2", rows)
policy     = B16(max_overlay_bps) || B64(max_overlay_abs_units)
          || B64(max_overlay_epoch_delta_units) || B64(max_overlay_age_blocks)
          || B64(bootstrap_max_overlay_units) || B64(H_cutoff)
overlay_policy_hash = H("postfiat.nav_overlay_policy.v1", policy)
public_values_hash = H("postfiat.nav_reserve_public_values_hash.v1", values.encode())
composite  = public_values_hash || D(values.source_observation_root) || B64(R)
          || overlay_source_root || B64(O) || overlay_policy_hash || B64(T)
source_root = H("postfiat.nav_reserve_subscription_composite_source_root.v2", composite)
```

Policy payload length is 42 bytes. Composite payload length is 216 bytes. The statement hash binds genesis, asset, profile, manifest, unit, epoch and both endpoints. The last policy word repeats the authenticated observation end.

1. Use proposed `nav_reserve_subscription_composite_source_root_v2` in `crates/nav_reserve_protocol/src/lib.rs` for **every** gated provider-neutral submission, including empty row sets. It takes validated values, the derived root, O, policy and O_prev, checks the arithmetic and returns (hex source root, T).
2. Extend the execution builder next to `nav_subscription_reserve_overlay_for_asset_with_compatibility` (`nav_vault_asset_execution.rs:737-765`) to take the decoded proof values and authenticated cutoff version. Use the same construction from the packet builder and execution.
3. A V1 root or bare observation root never substitutes after activation.

**Codec vector.** Use the exact fixture at `nav_reserve_protocol/src/lib.rs:88-123`, O = 75, O_prev = 0 and the synthetic component digest `0b` repeated 48 times. This isolates composition from ledger eligibility.

```text
public_values_hash  2ad13ae26a86865412d7acceedc2c5a4522fb991d9e52a37b2051ea4523788a859ab4a58dd2361bfa89bafd2fd5292f3
overlay_policy_hash 2cbc385dacee8ccb28623143f9273b754e66387875350f905b912f5302081b89bf53b19b2028cdad63ebbf0f4748d880
source_root         02954390462ecb7d793abfa1258ed98f75075d82e391dc291be1c84b1cad2ef216a2852835f7c315ea13af47baad3319
T                   1000075
```

### 3.5 Consensus order and error contract

#### 1. Dispatch

Keep transaction shape, authorization, asset/profile, duplicate and existing collateral checks. Resolve activation at `H_blk`. Require the registered verifier for governed assets. Other verifier kinds gain no overlay authority.

For legacy `NAV_PROFILE_VERIFIER_SP1_GROTH16` require the strict aggregate proof for the **entire** submitted total with zero overlay and no cash-omission exception. Require `source_root = hex(H("postfiat.nav_sp1_public_values.v1", sp1_public_values))` using the existing domain at `nav_vault_asset_execution.rs:1233`. Return `nav_subscription_source_root_mismatch` on inequality. Its ABI supplies no authenticated cutoff. Never infer one from submission height. Historical replay retains its original rules.

#### 2. Submit at `H_sub`

1. For reserve V1 split verification after bounded Groth16 and exact decode. Check statement identity, profile, observation window, attestor and trust policy before relying on either endpoint. Require `attestor_root == values.valuation_trust_root`.
2. Validate epoch, predecessor, endpoints, strict unit and policy. Apply the §3.1 lag bound. Load **only** the §3.3.1 ancestor for component selection. Validate `S` against cutoff inventory. Require `operation.verified_net_assets.checked_sub(O) == Some(R)`, all snapshot limits, exact §3.4 composite, total and floor price.
3. Persist the split, proof fields and immutable record together. There is no operator overlay input. Post-cutoff changes are counted from the saved origins, including operations earlier in the submission block.

#### 3. Finalize at `H_fin`

1. Require the submitted state, issuer, predecessor, challenge deadline and both submission and observation freshness. Reject pre-gate SP1 submissions. Check the authenticated stored bytes against the packet and frozen snapshot. Recheck the §3.4 digest from frozen rows. Never select a new lot set at finalization.
2. Apply step 4 to the candidate through the current transaction prefix, substituting the submitted candidate for the active pin and omitting the pending route rebind. Recheck continuing evidence including receipt expiry. Accept recorded normal dispositions. Reject an invalidated backing claim. A recovery packet requires repaired state and authorized clearance. An expired predecessor alone cannot prevent refresh.
3. Atomically install the epoch, hash, frozen price, snapshot ID and **projected** `S_live`, replacing the unconditional packet supply assignment at `nft_escrow_asset_execution.rs:3054-3059` on this branch. Keep `S` in the packet immutable. Never reset counters at submission, finalization or route rebind. On failure keep the prior active epoch. A corrected candidate needs a distinct packet hash.

#### 4. Use the finalized price at `H_exec`

Apply to direct mint and redemption and every public or private primary issue and redemption through `ensure_nav_asset_live_for_epoch` and `pftl_uniswap_pricing_nav_asset` (`nav_vault_asset_execution.rs:7545-7627,9734-9779`). Stage the entire transition before committing any effect.

1. **Window and identity.** Resolve the current finalized packet by asset, epoch and hash. Require matching price, active profile, no halt or supersession, `H_fin ≤ H_exec ≤ H_cutoff + 100`, valid observation age, epoch gap and applicable route policy, including its epoch/hash pin, height range and freshness from finalization. Earliest expiry wins.
2. **Frozen commitment.** Compare the packet and active `snapshot_id` with the committed record and recomputed ID (§3.3.1). Require its frozen composite to equal the packet source root. **Never compare the live composition to that root.** Later credits, releases, normal settlement, folding and age cannot change the record.
3. **Continuing backing.** Reconcile each included lot to its authenticated remainder, normal debits and any value-preserving custody transfer. Check backing capacity and freshness for the still-relied-on value. A normal retirement that merely reclassifies already counted backing carries its identity and value forward with zero new credit. Any actual outflow is charged once. Age alone never debits backing. An unexpected reversal, slash, cancellation, duplicate, unexplained loss, impaired bucket or corruption trips the asset circuit breaker below.
4. **Volume and drift.** Compute asset-wide cumulative differences from end-of-cutoff through the proposed post-state. Include every intervening block, the pre-finalization interval and every earlier successful transaction in the same block. Require the following inclusive bounds.

```text
net_flow   = flow_in − flow_out
gross_flow = flow_in + flow_out
abs(net_flow) ≤ gross_flow ≤ EPOCH_FLOW_CAP
O + credit ≤ min(floor(R × 1,000 / 10,000), 100,000 × V)
S_live = S + shares_added − shares_redeemed − shares_burned_direct
issued_inventory_after ≤ S_live ≤ configured_max_supply  (when configured)
ceil(S_live × nav_px / U) ≤ T + credit − debit
```

**Accounting.** Use the table below. Check the issued lower bound even without a configured maximum. Check intermediate backing and supply for underflow. At exact cap no further positive charged volume fits. Refuse only a proposed excess. Offsetting trades cannot recycle gross capacity. Asset-level limits never replace route order, supply, issue or redemption limits. The snapshot growth test compares `O` with `O_prev` once per packet. The post-cutoff flow cap bounds subsequent additions relative to that frozen `O`.

| Event | Backing and supply effect | Flow charge |
|---|---|---|
| Qualified primary issue | Increase `credit` by floor-converted base principal and `shares_added` by minted share atoms. Exclude spread and escrow. | Increase `flow_in` by the greater of ceiling-converted base and ceiling NAV claim of the mint. |
| Direct mint or separate reserve funding | Direct mint uses existing headroom, no increase to `S_live`. Count independently qualified new backing once, including a new retirement. Funding alone creates no shares. | Same maximum, taking the absent leg as zero. Never treat unqualified settlement as backing. |
| Primary redemption | Increase `shares_redeemed` by burned share atoms. Increase `debit` by the **full** removed base converted with ceiling, including any retained spread. Preserve floor payout at `nav_vault_asset_execution.rs:250-260,6239-6266`. | Increase `flow_out` by the greater of that debit and the ceiling NAV claim burned. |
| Direct redemption then settlement | At burn increase `shares_burned_direct` and reserve the full `redemption_claim` as a debit. Reduce the gated circulating supply then, preventing reuse of pending headroom. At settlement discharge that liability once against the payment. No second supply reduction or second deduction for the same release. | Charge `flow_out` at claim creation. The claim remains a liability across refresh until paid. Any excess removal needs separate coverage and flow capacity. |
| Existing lot age, internal reclassification, reservation, spread, entitlement release, pure export, refund or return | No new backing or priced supply change. No double credit for settlement of an existing receivable. | Zero. |

Use the actual staged ledger deltas (`nav_vault_asset_execution.rs:4824-4825,4895,5592,5711,5856,5935,6098-6115,6339-6356`, `nft_escrow_asset_execution.rs:3536-3555,3632-3748,3832-3858`). An issue requiring new principal must have qualified provenance. Untracked private or pooled principal cannot finance it. Charge all redemption paths even when drawing unmapped or proven principal. Keep the original direct claim rounding (`account_owned_asset_types.rs:3704`).

For a multi-leg write sum individual floor credits and ceiling debits, then charge the maximum once per economic operation. The ceiling claim for `qty` share atoms is `ceil(qty × nav_px / U)`. Do not net separate operations. A direct mint charges the larger of the mint claim and the new backing, without adding them together. Check direct mints against available headroom, including at finalization if the prior price was used during proving.

**Counter discipline.** Maintain monotone, checked `u128` totals per asset in this order — `credit`, `debit`, `flow_in`, `flow_out`, `shares_added`, `shares_redeemed`, `shares_burned_direct`. Serialize each as two canonical u64 words, high then low. The last three count share atoms. Subtract cutoff origins before using the equations, using checked signed `i128` for the bounded net difference. Record origin values in the same order. Reconcile prior ledger supply to the current active projection before mutation. Only `net_flow` may be negative. A rejected transaction advances no counter.

**Circuit breaker and exits.** Update authenticated lot dispositions, backing status and aggregate counters on the same atomic writes as custody. Check the committed backing status at use, including credits admitted since cutoff. Preserve `stale_vault_bridge_receipt` for ordinary evidence expiry. A confirmed adverse transition must record impairment and block new price use until reconciled by a later proof through the incident, repaired backing and authorized recovery. A local root mismatch requires verified restore before processing. A rejected candidate cannot set a persistent halt. Ordinary price expiry and budget exhaustion need only a fresh eligible packet, finalization and route rebind.

Keep the additional price gate out of shared pure exits. Preserve export freshness at `nav_vault_asset_execution.rs:6770-6783`. Permit existing reservation and entitlement release (lines 5410–5456), settlement of already reserved claims, cancellation, refund and return under their own guards. Before rebind require no active reservations or entitlements, then increment route and policy epochs, install the new pin and reset only route capacity counters (lines 6414–6506).

#### 5. Challenge

In `NavReserveChallenge`, after existing state checks and before bonding, include `NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1` alongside `NAV_PROFILE_VERIFIER_LEDGER_TRANSPARENT` and `NAV_PROFILE_VERIFIER_SP1_GROTH16`. Return `nav_packet_consensus_verified` without moving funds, changing packet state or halting. Preserve already challenged records and existing bond resolution. Never reopen finalized packets.

#### 6. ABI and errors

Keep `PFNAV001`, version 1, size 584 and the registered key fixed. No secondary guest mode is accepted. For a separately versioned guest the reserved commitment is exactly the 48 raw bytes of the V2 source root appended to the 584-byte statement. A 632-byte input is invalid in this release. Host reconciliation remains mandatory.

Retain all existing `NavSp1VerifyError::code()` mappings at `nav_sp1_verifier.rs:146-170`. Execute checks in the numbered order above. Apply the following mappings after unchanged outer validation. New codes are literal execution strings unless a Rust variant is named.

| Failure | Variant or layer | Code |
|---|---|---|
| Invalid proof / invalid ABI | `Groth16Invalid` / `PublicValuesDecode` | `sp1_proof_invalid` / `sp1_public_values_decode_failed` |
| Future / span / snapshot age | `ObservationInFuture` / `ObservationSpanExceeded` / `ObservationStale` | `nav_reserve_observation_in_future` / `nav_reserve_observation_span_exceeded` / `nav_reserve_observation_stale` |
| Unknown scale / mismatched scale or unit | execution / `ValuationUnitMismatch` | `invalid_nav_valuation_unit` / `nav_reserve_valuation_unit_mismatch` |
| Bad projection / epoch gap or predecessor / cutoff regression | new execution | `nav_overlay_policy_invalid` / `nav_overlay_predecessor_invalid` / `nav_overlay_cutoff_regressed` |
| Invalid row or duplicate / future component / expired component | new execution | `nav_overlay_row_invalid` / `nav_overlay_height_invalid` / `nav_overlay_expired` |
| Unqualified backing or capacity / unreconciled principal or debit | new execution | `nav_overlay_backing_invalid` / `nav_overlay_reconciliation_required` |
| Expired receipt / amount overflow / submitted total below O | execution | `stale_vault_bridge_receipt` / `nav_subscription_overlay_overflow` / `nav_subscription_overlay_exceeds_assets` |
| Wrong residual / zero base with O positive | `PublicValuesMismatch` / new `OverlayZeroBase` | `sp1_public_values_mismatch` / `nav_overlay_zero_base` |
| Ratio / absolute / positive delta, in this order | new `OverlayRatioExceeded` / `OverlayAbsoluteExceeded` / `OverlayDeltaExceeded` | `nav_overlay_ratio_exceeded` / `nav_overlay_absolute_exceeded` / `nav_overlay_delta_exceeded` |
| Wrong composite / valuation trust | `SourceRootMismatch` / `AttestorRootMismatch` | `nav_reserve_source_root_mismatch` / `nav_reserve_attestor_root_mismatch` |
| Bad supply or zero-supply bootstrap / floor / deficient coverage | new execution / execution / execution | `nav_overlay_supply_invalid` / `nav_reserve_nav_floor_mismatch` / `nav_reserve_undercollateralized` |
| Pre-gate packet at finalize or price use | new execution | `nav_overlay_resubmit_required` |
| Same-block cutoff or excessive submission lag / missing or inconsistent snapshot | new execution | `nav_cutoff_lag_invalid` / `nav_cutoff_snapshot_invalid` |
| Outer price deadline / abnormal backing disposition | new execution | `nav_price_window_expired` / `nav_backing_invalidated` |
| Dust or row-limit admission / volume / live exposure | new execution | `nav_intake_limit_exceeded` / `nav_epoch_flow_exceeded` / `nav_overlay_live_limit_exceeded` |

### 3.6 Worked snapshots

These are independent cutoff calculations before submission, with profile spans chosen to fit each interval. Take V = U = 1,000,000, H_cutoff = 1,000, H_base = 930. With gross 105,000,000,000 and liabilities 5,000,000,000, R = 100,000,000,000.

A 2,000,000,000 retirement at 930 is already within the proof window and contributes zero. A retirement of 5,000,000,000 at 940 and source principal of 3,000,000,000 at 950 contribute 8,000,000,000. An older 12,000,000,000 principal credit at 900 remains excluded despite the top-up.

With O_prev = 2,000,000,000 the growth is 6,000,000,000. T = 108,000,000,000. S = 40,000,000,000 gives nav_px = 2,700,000 and zero dust.

At a later cutoff with unchanged balances, when H_base advances to 950 and the proof includes both contributions, R = 108,000,000,000 and O = 0, leaving price unchanged.

| Independent input in valuation units | Result |
|---|---|
| R = 100,000,000,000, O_prev = 1, O = 10,000,000,001 | Ratio exceeds 10,000,000,000 by one. |
| R = 2,000,000,000,000, O_prev = 100,000,000,000, O = 100,000,000,001 | Ratio passes, absolute cap fails by one. |
| R = 500,000,000,000, O_prev = 4,000,000,000, O = 14,000,000,001 | Ratio and absolute pass, delta exceeds 10,000,000,000 by one. |
| Allocation-only snapshot, H_base = 890, H_cutoff = 1,000, retirement at 899 / 900 / 1,001 | Age 101 fails, age 100 passes, future height fails. Assume a fresh proof under the profile and a still-valid receipt. |
| R = 0, O = 1 | Reject before applying the ratio. A count certificate cannot bootstrap a pool. |
| T = 10, U = 100, S = 3 | nav_px = 333, dust = 1, ceiling claim = 10. Price 334 demands 11. |

### 3.7 Normative multi-issuance lifecycle

Use a gated asset with `U = V = Vᵢ = 1,000,000`. Below, **each whole share or USD represents exactly 1,000,000 atoms or valuation units**. Use par multipliers (10,000 bps), no spread, two proof-backed source series on one schema-2 route, adequate balances and unchanged external valuations. Both orders have valid prior reservations, distinct nonces and adequate escrow. Use order bounds 10–10,000 shares and issue and redemption capacities of 20,000 shares each. Set the challenge window to five blocks, observation span limit at least 80, other age limits at least 100 and continuing evidence valid beyond 1,140.

The first series holds 1,000 credited at 924. The second starts empty. Epoch 7 is the predecessor, with `O_prev = 1,000`. Use `H_base = 920` and `H_cutoff = 1,000` for epoch 8. Set `R = 100,000`, `O = 1,000`, `T = S = 101,000` in the displayed units. The price is exactly `nav_px = 1,000,000`. Through epoch 8 the two flow counters equal the backing counters in this par example. The supply column equals both the issued inventory and the ceiling claim expressed in whole USD at par.

| Block | Required transition | Series balances | In / out | Net / gross | Supply / available backing |
|---:|---|---:|---:|---:|---:|
| 1,000 | Freeze epoch 8 at block end. The first lot is 76 blocks old. | 1,000 / 0 | 0 / 0 | 0 / 0 | 101,000 / 101,000 |
| 1,005 | Submit the epoch 8 Groth16 proof and packet. Lag 5 passes. | 1,000 / 0 | 0 / 0 | 0 / 0 | 101,000 / 101,000 |
| 1,010 | Finalize after five blocks and bind the empty route order book to epoch 8. | 1,000 / 0 | 0 / 0 | 0 / 0 | 101,000 / 101,000 |
| 1,012 | Issue 2,000 against series two. | 1,000 / 2,000 | 2,000 / 0 | 2,000 / 2,000 | 103,000 / 103,000 |
| 1,015 | Issue 3,000 more against series two using the same packet. | 1,000 / 5,000 | 5,000 / 0 | 5,000 / 5,000 | 106,000 / 106,000 |
| 1,016 | Subscribers release both export entitlements. No shares move. | 1,000 / 5,000 | 5,000 / 0 | 5,000 / 5,000 | 106,000 / 106,000 |
| 1,018 | Redeem 1,000 from series two. The 1,015 lot falls to 2,000. | 1,000 / 4,000 | 5,000 / 1,000 | 4,000 / 6,000 | 105,000 / 105,000 |
| 1,025 | Lot 924 reaches age 101. Fold it, then settle a 1,000-share redemption from that series' unmapped balance. | 0 / 4,000 | 5,000 / 2,000 | 3,000 / 7,000 | 104,000 / 104,000 |
| 1,040 | Freeze epoch 9. Reconcile through 1,040. Begin proof refresh. Epoch 8 still prices. | 0 / 4,000 | 5,000 / 2,000 | 3,000 / 7,000 | 104,000 / 104,000 |
| 1,043 | Submit epoch 9 with `H_base′ = H_cutoff′ = 1,040`, `R′ = 104,000`, `O′ = 0`, `S′ = 104,000`. | 0 / 4,000 | 5,000 / 2,000 | 3,000 / 7,000 | 104,000 / 104,000 |
| 1,048 | Finalize epoch 9, then advance the drained route and policy by one and pin the new hash. | 0 / 4,000 | 0 / 0 | 0 / 0 | 104,000 / 104,000 |

The snapshot ID for epoch 8 never changes. Its oldest lot ages out of **new** overlay eligibility without impairing custody. The two issues and both redemptions pass coverage at equality. Peak `O + credit = 6,000 ≤ 10,000`. The two remaining 2,000 lots appear exactly once in the new base. New counters read zero because no flows occurred after 1,040. With a 500-share issue at 1,042 instead, epoch 9 starts with 500 in, zero out and 104,500 supply and backing after entitlement release. Its price and frozen supply remain unchanged.

**Throughput bound.** With cutoffs 40 blocks apart, zero overlap traffic and sufficient route, row, backing and ratio room, maximum sustained gross volume is `10,000 / 40 = 250` whole USD per block on average. For equal par orders of 1,000 that is ten issues per refresh, one per four blocks on average, or eight issues with two 1,000 redemptions. At the 10-unit intake floor the volume ceiling is 1,000 such issues per refresh (25 per block on average). These are volume bounds, not promised transaction throughput.

For the specific epoch 8 opening overlay, only 9,000 of fresh backing fits the ratio. Deduct any flow already charged since the new cutoff before computing remaining capacity. Proof and rebind must complete before the old deadline to avoid a gap.

**Independent halt branches.** Fork the trace after 1,025.

1. Issue another 3,000 at 1,026. Gross becomes 10,000, net 6,000, exposure 9,000 and supply and backing 107,000. Release its entitlement. The next 10-unit issue or redemption fails without mutation. Reconcile 107,000 at 1,040, submit at 1,043, finalize and rebind at 1,048. A fresh 10-unit issue now passes.
2. Suppress the refresh. Use a profile with observation age limit 150, an epoch gap of 150 and a valid route policy. At 1,100 the window still permits use. At 1,101 even a fully backed 10-unit order fails. With no intervening trades, checkpoint and reconcile 104,000 at 1,101, submit at 1,104, finalize and rebind at 1,109. A 10-unit issue then passes under the new pin. Neither retry nor route rotation alone extends a packet.

## 4. Pillar 2 — Bridge `PacketCancelledV2` event & refund conservation

### 4.1 One canonical controller log

Both upgraded controllers emit exactly one non-anonymous cancellation log of this form. Keep the public packet structs intact. The verifier may additionally emit its existing audit event. Only the governed controller is a refund emitter.

```solidity
event PacketCancelledV2(
    bytes32 indexed packetDigest,
    bytes32 indexed sourcePacketCommitment,
    bytes32 indexed routeIdCommitment,
    bytes32 sourceReceiptCommitment,
    bytes32 senderCommitment,
    address ethereumRecipient,
    bytes32 assetCommitment,
    bytes32 settlementAssetCommitment,
    uint64 refundAmountAtoms,
    uint64 settlementValueAtoms,
    uint64 deadline,
    uint64 cancelledAt,
    uint64 cancelledBlockHeight
);
```

```text
PacketCancelledV2(bytes32,bytes32,bytes32,bytes32,bytes32,address,bytes32,bytes32,uint64,uint64,uint64,uint64,uint64)
```

Let K be Ethereum Keccak-256, ABI be Solidity `abi.encode`, and pkt_hash, tree_root and debit_hash be the decoded 48 bytes of the source packet hash, finalized receipt root and export receipt hash. Strings in ABI are Solidity strings, pkt_hash/tree_root/debit_hash dynamic `bytes`. The EVM digest is 32 bytes and differs from pkt_hash. The ABI has four topics and ten 32-byte data words, exactly 320 data bytes. Offsets below are byte offsets from the start of event data.

| Location | Value | Required binding |
|---|---|---|
| Topic 0 | K of the ASCII signature above | `cf3501c0ffc9144006f8abedd3f1c871161be568932382840309d957ff8075ef` |
| Topic 1 | `packetDigest` | Decoded `packet.ethereum_packet_digest` |
| Topic 2 | `sourcePacketCommitment` | Handoff `K(pkt_hash)`. Primary `K(ABI("postfiat.pftl_uniswap.source_packet.v1", pkt_hash))`. |
| Topic 3 | `routeIdCommitment` | `K(UTF8(route.route_id))` |
| 0 | `sourceReceiptCommitment` | `K(ABI("postfiat.pftl_uniswap.source_receipt.v1", tree_root, debit_hash))` for both controllers |
| 32 | `senderCommitment` | `K(UTF8(packet.source_wallet))` |
| 64 | `ethereumRecipient` | Twelve zero bytes and the locked 20-byte address |
| 96 | `assetCommitment` | `K(D(route.native_nav_asset_id))` |
| 128 | `settlementAssetCommitment` | `K(D(route.settlement_asset_id))` |
| 160 | `refundAmountAtoms` | `packet.amount_atoms`, the positive NAV mint amount |
| 192 | `settlementValueAtoms` | Exact positive locked `packet.settlement_value_atoms`. No settlement credit. |
| 224 | `deadline` | `packet.destination_deadline_seconds` |
| 256 | `cancelledAt` | Controller block timestamp, strictly greater than deadline |
| 288 | `cancelledBlockHeight` | Controller block number, equal to certified inclusion block |

Addresses compare as bytes. For each `uint64` the high 24 bytes must be zero. No strings, arrays, offsets or trailing data occur in the log. Dynamic ABI encoding applies **only** inside the replay-key hashes. In the receipt commitment the three offsets are 96, 192 and 288. The complete encoding is 384 bytes. For tree_root = `01` × 48 and debit_hash = `02` × 48 the digest is `fa184c36d4c02bb02950bd9b1549d928512430d73cd6d664ad4a1c151725bc7b`. Do not hash hex text, use packed encoding here or reverse tree_root and debit_hash.

### 4.2 Controller emission and finality binding

Use **authenticated controller context**. No additional caller-supplied sender or route argument is accepted. Both controller generations keep their existing packet layouts and verifier trust classes. Only the primary controller has the SP1 active-receipt callback.

**Primary market.** In the upgraded `PFTLReceiptFinalityVerifierV2`, retain the active hash at lines 274–281. Add private `bytes32 activeSenderCommitment` and `bool activeCancellation`. After the existing proof, canonical encoding, receipt, ancestry and replay checks, set them from `decoded.sourceWalletCommitment` and the internal cancel flag before calling the controller. Expose exactly

```solidity
function activeCancellationContext(bytes32 receiptKey)
    external view returns (bytes32 routeId, bytes32 sender);
```

1. Require `msg.sender == controller`, cancellation mode, nonzero `activeReceipt == receiptKey` and a nonzero active sender. Revert `WrongBinding("cancel_context")` otherwise.
2. Return the existing immutable `routeIdCommitment`, checked against decoded values at lines 395–402, and the active sender. Declare the getter in a separate Solidity interface and cast the immutable verifier address to that interface at the call site.
3. The controller computes `receiptKey = K(ABI(K(tree_root), K(debit_hash), K(packet.routeConfigDigest), packetDigest))` and still requires `isReceiptAccepted`. Its configured verifier must implement the getter.
4. Check the digest returned by the market, delete both added fields and `activeReceipt` before emitting `ReceiptCancelled`. No external call may intervene between context installation and market dispatch. Failure rolls back the flags, tip, nullifier, receipt identifier and replay writes.
5. The export identifier in `pftl_uniswap_proofs/src/v2.rs:200-225` deliberately excludes the tree and checkpoint. A later inclusion cannot reopen it.

**Handoff.** The existing `receipt_verifier` at `PFTLUniswapHandoffController.sol:1452-1458,1823-1831` authenticates a different packet.

1. Add `bytes32 routeIdCommitment` to deployment `RouteConfig` only, store it as an immutable and reject zero with `PacketConfigMismatch("route_id")`. Pin the resulting runtime code and verify the deployment value against the registered route.
2. Use the packet's existing `source_wallet_hash` as sender, require nonzero with `PacketConfigMismatch("source_wallet_hash")`, and require the approved digest to cover it. The accepted source wallet is independently compared on PFTL.
3. Map `native_nav_asset_id`, `settlement_asset_id`, `ethereum_recipient`, `mint_amount_atoms` and `settlement_amount_atoms` to their corresponding event fields.
4. Retain the bound config, receipt acceptance, amount checks and registry authorization. No primary-market proof is implied.

#### 4.2.1 New handoff digest rule

Primary `_packetDigest` stays byte-identical. The historical handoff digest at line 1883 includes the receipt fields. The route state commits the digest and the receipt commits the resulting state (`market_nav_asset_types.rs:3392-3415,3548-3572`).

1. To avoid a circular debit for a newly deployed handoff controller, use `K(ABI("postfiat.pftl_uniswap.mint_and_swap_packet.v2", digest_tuple))` in both mint and cancel, where digest_tuple is a memory copy of the exact `MintAndSwapPacket` tuple in declaration order with only `source_receipt_hash` and `source_receipt_root` set to empty bytes.
2. Validate both original 48-byte fields separately in `isReceiptAccepted` and the receipt replay key.
3. Use this digest in the handoff builder and verifier acceptance as well. Preserve the outer packet schema 1 and raw packet replay key. This rule is selected only by the upgraded controller binding.
4. Never recompute an old locked digest under the new rule. A legacy tuple lacking a matching canonical export receipt cannot authorize a refund.

#### 4.2.2 Ban on legacy handoff exports

From H_cancel reject new verified exports to full-tuple handoff controllers initialized before H_cancel with `pftl_uniswap_legacy_handoff_export_disabled`. Their proven consume, return and strict refund exits remain available. The immutable primary controller already excludes receipt fields and can keep exporting.

#### 4.2.3 Common state transition

1. Before any narrow cast in the upgraded paths require timestamp, block number and both amounts ≤ `type(uint64).max`. Require positive block number, deadline and amounts.
2. Introduce `CancelFieldInvalid(bytes32)` with field argument exactly `"timestamp"`, `"block_number"`, `"mint_amount"`, `"settlement_value"` or `"deadline"`, in that check order. Apply the time range check to mint as well.
3. After ordinary authorization and replay checks, mint admits time ≤ deadline. Cancel requires time > deadline or reverts `CancellationBeforeDeadline`.
4. The primary marks all three consumed maps. Handoff invokes `replay_registry.cancelPacket`.
5. Emit V2 only after the shared fence succeeds. Cancellation creates no token, swap, allowance, settlement transfer or mint counter change. Keep cancellation available while minting is paused. Never dual-emit the legacy cancellation log.

### 4.3 Rust proof and version selection

In `crates/bridge/src/ethereum_receipt.rs` add `PacketCancelledEventV2` with `controller: [u8;20]` followed by all thirteen event fields in declaration order, named in snake case. Use `[u8;32]` for bytes32, `[u8;20]` for address and `u64` for every integer. Implement

```rust
fn decode_packet_cancelled_event_v2(log: &EthereumLogV1, expected_controller: [u8; 20])
    -> Result<PacketCancelledEventV2, EthereumProofError>;
fn verify_packet_cancelled_event_v2(log: &EthereumLogV1, expected: &PacketCancelledEventV2)
    -> Result<(), EthereumProofError>;
```

Export both functions and the event type alongside their predecessors at `crates/bridge/src/lib.rs:3978-3995`. Decode with `require_event_header`, `data_word` with exact count 10, `data_address` and `data_u64`. Compare the complete decoded structure with `require_exact_event` (`ethereum_receipt.rs:357-370,411-439,465-484,519-589`). Keep semantic time comparisons in execution. The successful-receipt and trie verifier remains mandatory before decoding (`ethereum_receipt.rs:146-160,717-819,872-966`).

**Version rule.** Let H_cancel be the effective `bridge_cancel_v2_activation_height`. For execution before H_cancel, use the historical code and old signing bytes. Do not retrofit extra checks onto archived blocks. From H_cancel, use the §4.4.1 index to validate the unique stored `route_init` receipt for the route (`nav_vault_asset_execution.rs:4722-4730,5099-5107,7421-7453`). Bind its creation height and the immutable controller address and code hash to the same route lineage. Policy updates must echo both code hashes and finality depth (`nav_vault_asset_execution.rs:6594-6617`). Require the certificate's matching runtime hash. Select exactly one log layout.

| Governed lineage at H_blk ≥ H_cancel | Event | Additional rule |
|---|---|---|
| Unique initialization before H_cancel, unchanged pinned controller and runtime | V1 only | Full hardened fallback below, including both receipt and height checks. This includes immutable primary schema-2 controllers. |
| Initialization at or after H_cancel | V2 only | Require an upgraded controller deployment, nonzero locked settlement value and the V2 event. Refuse reuse of an old controller address or runtime bound to a legacy route. |
| Missing or ambiguous lineage, inconsistent schema, changed pin | Neither | Reject. Never try a second decoder after failure. |

At upgraded export admission require `PftlUniswapExportDebitOperation.settlement_value_atoms` to be `Some(value > 0)` or return `pftl_uniswap_cancel_settlement_missing`. Its existing signed encoding is at `transactions_mempool_receipts.rs:3610-3627,3667-3697`. For a new verified route without committed weighted authority return `pftl_uniswap_bridge_policy_committee_not_governed`.

The stored packet schema still follows `require_packet_schema` at `pftl_uniswap_ethereum_verification.rs:502-534` independently of event layout. Existing `CONTROLLED` rehearsals must remain non-live, policy-free and outside external proof claims (lines 94–108, 242–247). Retain their local transition with all three new fields absent. A verified route cannot select this exception by pausing or setting `live_value_enabled` false.

### 4.4 Signed operation and `verify_source_refund`

Append three `Option<u64>` fields to `PftlUniswapRefundSourceOperation`, in order `cancelled_height`, `finalized_height`, `source_receipt_height`. Use serde default and omit `None`. The last selects the PFTL receipt tree, independently of both Ethereum heights. Require all absent or all positive and present. Append the following exact UTF-8 suffix **after** the existing `append_external_event_proof_commitment` only when present, with minimal base-10 unsigned integers and LF including the final LF.

```text
cancelled_height={cancelled_height}
finalized_height={finalized_height}
source_receipt_height={source_receipt_height}
```

Height-independent validation accepts the two well-formed shapes. Reject a present suffix before H_cancel. From H_cancel require it for every verified route. Reject partial values before signature construction. Retain the proof commitment binding certificate, vote list, transaction index, receipt RLP, trie nodes and log index (`ethereum_bridge_types.rs:245-278`). At H_blk ≥ H_cancel dispatch must verify even if `allow_unverified_pftl_uniswap_bridge_replay` is set.

1. Resolve the route and its exact `export_packets[operation.packet_hash]`. Validate route, packet, map key, route ID, schema, locked digest, source-debited status, native-asset operator, canonical `pftl_uniswap_non_consumption_proof_hash` and `H_blk ≥ refund_not_before_height`. Do this before expensive evidence checks or credit. The PFTL delay is independent of the destination timestamp. Keep the audit domain `postfiat.pftl_uniswap.non_consumption_commitment.v1` and existing preimage (`market_nav_asset_types.rs:1617-1638`).
2. Run `verified_external_log` and retain **both** outputs. Preserve authority, chain, genesis, protocol, route/config, addresses, code hashes, depth, receipts root, successful receipt and selected log. Call `require_operation_heights(checkpoint.block_number, checkpoint.observed_head_number, cancelled_height, finalized_height)`. Require checked `cancelled_height + route.return_finality_blocks ≤ finalized_height`. The existing checkpoint carries no timestamp (`ethereum_bridge_types.rs:46-63`). Derive cancellation time from the included, pinned controller log. No local clock comparison.
3. Set `H_tree = source_receipt_height`. Require `packet.source_height ≤ H_tree < H_blk`. Use §4.4.1 to obtain the unique `export_debit` for the route and packet and the all-route root at the signed height. Require exact block height = `packet.source_height`, wallet = `Some(packet.source_wallet)`, amount = `Some(packet.amount_atoms)`, absent burn and redemption fields, and canonical computed `debit_hash`. No caller-supplied root or current-tip substitution.
4. Compute topic 1, topic 2 and the receipt commitment from locked state and `tree_root` and `debit_hash`. Require the selected controller, digest, packet commitment, **receipt commitment**, exact locked deadline and `cancelled_at > deadline` in both versions. V1 is `PacketCancelled(bytes32,bytes32,bytes32,uint64,uint64)`, topic 3 is the receipt commitment, data is exactly 64 bytes. Recover route, asset pair, wallet, recipient and amount exclusively from the route and debit. No missing event field defaults to a supplied claim. A legacy absent settlement value remains absent and confers no payout.
5. V2 additionally requires every field in §4.1, with `cancelled_block_height == checkpoint.block_number`. The timestamp is the validated log value. Compare route and sender as hashes of exact stored bytes. Require the amount to equal the debit even when a smaller payout is requested. Do not derive settlement value using the current price or current route epoch. Lock it at export.
6. Apply `apply_pftl_uniswap_refund_source` once. Preserve the gated `EscrowCancelRefund` credit to `packet.source_wallet` in `route.native_nav_asset_id`, route wallet map, checked claim decrement, PFTL supply increment, terminal status, route validation and single receipt. Never restore an export entitlement or nonce. Any failure discards all staged changes. A valid late proof remains usable while the claim is outstanding. An old proof is stale when its authority, packet or state no longer matches.

| Failure layer | Exact result |
|---|---|
| Bad field group or missing required heights / bad lineage / wrong selected cancellation version | New `pftl_uniswap_cancel_heights_invalid` / `pftl_uniswap_cancel_lineage_invalid` / `pftl_uniswap_cancel_version_mismatch` |
| Missing verification / invalid certificate / route pin failure | `pftl_uniswap_external_verification_required` / `invalid_pftl_uniswap_ethereum_checkpoint` / `pftl_uniswap_ethereum_checkpoint_route_mismatch` |
| Operation or V2 event height mismatch / packet schema mismatch | `pftl_uniswap_ethereum_height_mismatch` / `pftl_uniswap_ethereum_packet_schema_mismatch` |
| Missing, noncanonical, ambiguous or out-of-range source evidence | New `pftl_uniswap_export_receipt_invalid` |
| Header, size, integer or address error | `ethereum_event_emitter_mismatch`, `ethereum_event_topic_count_invalid`, `ethereum_event_topic_mismatch`, `ethereum_event_abi_size_invalid`, `ethereum_event_integer_overflow`, `ethereum_event_address_padding_invalid`. Execution wraps decode/trie errors in `invalid_pftl_uniswap_ethereum_receipt_proof` (lines 563–568 of the execution verifier). |
| Well-formed but unequal commitment, field or invalid expiry | Bridge equality helper returns `ethereum_event_binding_mismatch`. Execution returns `pftl_uniswap_ethereum_cancellation_binding_mismatch`. |
| Wrong status / audit hash / local delay | `pftl_uniswap_packet_not_refundable` / `pftl_uniswap_non_consumption_proof_mismatch` / `pftl_uniswap_refund_before_window` |
| Claim underflow / native supply overflow | `pftl_uniswap_claim_underflow` / `pftl_uniswap_supply_overflow` |

For version selection, first require emitter and four topics. An exact opposite-version topic 0 yields the version error. An unknown topic yields the header error.

#### 4.4.1 Mandatory persistent receipt index for both log versions

At the target, `LedgerState.pftl_uniswap_receipts` is a `LedgerVec` (`market_nav_asset_types.rs:3851,4711-4730`). The 131,072 bound (`core_chain.rs:270`) limits the **collection**. The prefix scan in `crates/node/src/b23_facility_queries.rs:235-255` is an offline reference only. The recent-root cache at `market_nav_asset_types.rs:4190-4211` cannot authenticate arbitrary historical heights.

1. **Bootstrap once.** Before `H_cancel`, replay finalized state or restore a verified checkpoint with full receipt commitments (`state_commitment.rs:1912-1923`). Validate receipt fields, recompute hashes, reject duplicates and establish complete history. Build persistent indexes for unique `route_init` by route, unique `export_debit` by `(route_id, pkt_hash)` and receipt hash membership. The debit entry points to the exact immutable receipt and its creation height. Do not index a bare deposit ID from another bridge.
2. **Store the global root by height.** For each nonempty receipt prefix record a change point at each receipt-writing block. Use `pftl_uniswap_consensus_receipt_root` over all routes through block end, sorted unique hashes, duplicating the odd sibling (`market_nav_asset_types.rs:3465-3482,3548-3628`). Compare with the finalized header whenever present. For a legacy-only prefix without a header root derive it from the fully committed ledger. A height without writes inherits the preceding root. Never compute a route-only tree.
3. **Maintain incrementally.** Update debit, lineage and duplicate indexes on writes, including new V1 primary exports. Replace the linear duplicate check at `nav_vault_asset_execution.rs:7421-7453` with indexed membership. Publish only final receipt hashes after any settlement enrichment at lines 6388–6409. Reuse the canonical block root once per changed block, computing it once there if the legacy header omits it. Commit indexes with their block and bind checkpoint data to the authenticated parent history. Roll back staged writes on failure. Never advance a refund's historical view into the executing block.
4. **Bound lookup work.** Use 48-byte radix keys `H("postfiat.refund.lineage.v1", L(route_id))`, `H("postfiat.refund.debit.v1", L(route_id) || pkt_hash)` and the raw receipt hash, plus 64-bit height keys. Require exact stored keys and reject collisions. Resolve the greatest change height ≤ `H_tree` by bounded predecessor lookup. One lineage, one debit and one prefix lookup plus one duplicate test cost **O(1) in receipt count**. A binary radix implementation needs at most 384 bit decisions per digest key and two 64-bit descents for the height, at most 1,280 decisions total with subtree maxima. Validate one debit and hash one 384-byte ABI preimage. No cross product of packets and heights. At most 131,072 distinct change points require 7,340,032 raw bytes for height plus root, excluding index overhead.
5. **Fail closed.** A missing, ambiguous or noncanonical debit or prefix rejects the evidence. Missing or ambiguous initialization fails lineage. A node missing verified index coverage must restore or rebuild before validating that parent, never decide consensus from a local cache miss. No on-chain fallback scan, loop over heights or RPC. Bootstrap and block-root work are separate from per-refund work. Measure those costs independently before activation.

### 4.5 Conservation across the two bridges

Use a single finality cut for the route ledger. Let `(native, claims, wrapped, imports, other)` denote `pftl_spendable_supply_atoms`, `outstanding_bridge_claims_atoms`, `ethereum_spendable_supply_atoms`, `pending_return_import_claims_atoms` and `other_registered_venue_supply_atoms` respectively. `authorized` is `authorized_valid_supply_atoms`.

```text
authorized = native + claims + wrapped + imports + other
native = Σ native_spendable_balances_atoms[wallet]
claims = Σ amount_atoms of source_debited exports
schema 2: wrapped + claims + Σ active reservation mint amounts + Σ remaining entitlements ≤ route_supply_cap_atoms
schema 1: authorized ≤ route_supply_cap_atoms
```

The first two identities and cap computation are in `market_nav_asset_types.rs:3209-3269`. Enforce the third as an additional reconciliation check. For a fixed authorized supply each row below sums to zero. Issuance and redemption separately change authorized and native by the same signed share quantity.

| Transition of qty NAV atoms | Δ native | Δ claims | Δ wrapped | Δ imports | Δ other |
|---|---:|---:|---:|---:|---:|
| Source debit | −qty | +qty | 0 | 0 | 0 |
| Ethereum cancellation before source credit | 0 | 0 | 0 | 0 | 0 |
| Certified source refund | +qty | −qty | 0 | 0 | 0 |
| Certified destination consume | 0 | −qty | +qty | 0 | 0 |
| Return burn, economic decomposition | 0 | 0 | −qty | +qty | 0 |
| Return delivery, economic decomposition | +qty | 0 | 0 | −qty | 0 |
| Actual atomic PFTL return import | +qty | 0 | −qty | 0 | 0 |

Use either the two economic return steps or their sum. Execution at `nav_vault_asset_execution.rs:7342-7399` books the sum. It does not persist a new intermediate claim. For reconciliation during relay lag, subtract unreported mints from claims and add them to wrapped, then subtract unimported burns from wrapped and add them to imports. Never add a live token balance to its still-unsettled source claim. A held return remains custody under the existing asset gate (lines 7312–7323).

**Direct pfUSDC ingress.** In vault token atoms, for the same chain, vault and token, let deposit range over unique successful deposits and withdrawal over unique paid withdrawals. With zero initial accounted custody,

```text
locked = Σ[deposit with refunded = false] amount(deposit) − Σ[withdrawal] amount(withdrawal)
  = Σ deposits − Σ rejected-deposit refunds − Σ withdrawals ≥ 0
Δlocked(deposit, rejected refund, withdrawal) = (+amount(deposit), −amount(deposit), −amount(withdrawal)) respectively
```

For non-direct deposits use refunded = false. `locked` is the underlying ERC-20 liability. With exact transfers and no unsolicited transfers it equals the vault token balance. Reconcile any external surplus separately, never as issuance authority.

1. Require actual balance ≥ locked. A deficit halts new exposure.
2. A deposit proof establishes custody. Claim and rejection are exclusive under `apply_arc_deposit_cancel`, which rejects duplicate admission, a claim allocation or counted backing.
3. Only the signed recipient can abandon an otherwise admissible deposit. A third party must establish the existing objective cap/overflow rejection.
4. After final rejection the vault verifies (route, ID), checks stored route, unused status and depositor, sets `refunded` before `_payExact`, then emits `RejectedDepositRefunded(bytes32 indexed depositId, address indexed depositor, uint256 amount)`.
5. Refund never debits an admitted pfUSDC balance. A NAV export cancellation never pays out pfUSDC. The shared rule is one terminal settlement of one locked claim in its original asset.

**Trace.** Start with (800,0,150,0,50), authorized = 1,000. Debit 60 to (740,60,150,0,50). A cancellation at timestamp 501 for deadline 500 in Ethereum block 140, certified head 152 and depth 12, restores (800,0,150,0,50) after the local delay. A different export of 40 consumed on Ethereum gives (760,0,190,0,50). A 25 burn yields economic (760,0,165,25,50), then (785,0,165,0,50) on import. Independently, direct deposits of 700 and 90, rejection/refund of 90 and a proved withdrawal of 120 leave locked = 580. Neither NAV branch changes 580.

## 5. Pillar 3 — Unified bridge attestation quorum model (`BridgeQuorumPolicy`)

### 5.1 Types and compatibility boundary

Introduce `crates/types/src/bridge_quorum_types.rs` and `crates/bridge/src/quorum.rs` as source modules in the existing crates. The following definitions specify the data model. Borrow member IDs and keys from the validated roster. The Arc caller owns the decoded bytes for the duration of verification.

```rust
pub struct BridgeOpaqueHash48(pub [u8; 48]);
pub struct BridgeCommitteeRoot(pub [u8; 48]);
pub struct BridgeChainDomain {
    pub chain_id: String,
    pub genesis_hash: BridgeOpaqueHash48,
    pub protocol_version: u32,
}

pub enum BridgeQuorumPolicy {
    EqualWeight,
    WeightedSupermajority {
        numerator: u64,
        denominator: u64,
        min_signers: u16,
        max_single_signer_bps: u16,
    },
}

pub struct BridgeMember<'a> {
    pub member_id: &'a [u8],
    pub public_key: &'a [u8],
    pub voting_power: u64,
}

pub struct BridgeAttestationCommittee<'a> {
    pub schema_version: u32,
    pub signature_scheme_tag: u8,
    pub quorum_policy: BridgeQuorumPolicy,
    pub members: Vec<BridgeMember<'a>>,
    pub committee_root: BridgeCommitteeRoot,
}
```

Keep chain domain and epoch as separately authenticated inputs. The Ethereum wrapper compares the checkpoint to the resolved chain, epoch and root. Arc compares fixture chain, height, previous-height validator set and certified block. Never create a fictitious PFTL genesis for Arc.

Move the two hash definitions to the bridge names using the identical `hash48_newtype!` serialization and `ZERO` behavior (`fastswap_types.rs:22-94`). Move the chain domain unchanged. Define `BridgeCodecError` with precisely the non-exhaustive variants and payloads at `fastswap_types.rs:129-140`. Re-export the bridge definitions under `FastSwapOpaqueHashV1`, `FastSwapCommitteeRootV1`, `FastSwapChainDomainV1` and `FastSwapCodecError` using Rust `pub use ... as ...` so tuple constructors and pattern matches still work. Keep the two hash roles distinct. No unsafe casts, transmutation, new serde tags or nested wrappers.

Use native names throughout `ethereum_bridge_types.rs` and `EthereumCheckpointVerificationError::Codec(BridgeCodecError)`. Move the shared fixed-width encoder primitives without altering big-endian integers, byte lengths or domains (`fastswap_types.rs:2287-2309,2391-2416`). Preserve `PFETHROUTEPOLICY`, `PFETHCHECKPOINT`, `PFETHCHECKPOINTVOTE`, `PFETHEVENTPROOF`, checkpoint schema 1, the 4,096-byte string bound, 64-vote bound, 16 KiB signature bound and `postfiat-l1-v2/ethereum-checkpoint/v1`. Keep the existing digest and proof domains and field order from `ethereum_bridge_types.rs:1-43,112-202,251-278`. A V2 committee root occupies the same 48-byte slot. The committed root authenticates the policy.

### 5.2 Formation and canonical roots

**V1 adapter.** Implement `impl<'a> From<&'a FastSwapCommitteeV1> for BridgeAttestationCommittee<'a>` at the compatibility boundary. Conversion alone conveys no authority. The V1 wrapper first calls `validate()`, checks `computed_root()` and preserves the exact supplied order and root. Set bridge schema 1, scheme from the validated domain, policy `EqualWeight`, each ID to its exact UTF-8 bytes, each power to 1. No inference from balances. Never pass an unvalidated projection into an authority-bearing verifier.

For V1 the existing root is `H("postfiat.fastswap.committee.v1", prefix || concat(L(id) || L(key)))`. Prefix is empty for ML-DSA-65 and the existing compact tag for the active ML-DSA-87 profile. Preserve its feature and width checks (`fastswap_types.rs:177-215,231-267`, `crates/types/src/validator_profile.rs:18`, `crates/types/src/compact_vote.rs:61-76`). Bridge schema 1 is independent of the FastSwap signing-suite schema. Do not add a key uniqueness or width restriction to historical validation. Strict signer-ID uniqueness remains mandatory.

**V2 formation.** Use bridge schema 2. Scheme tags are 0x01 for ML-DSA-65, 0x02 for ML-DSA-87 and 0x80 for Arc Ed25519. The first two must match the governed validator profile and the implementation's `public_key_len()`. Only Arc accepts 0x80 with 32-byte keys and derived 20-byte address IDs. Ethereum IDs are 1–4,096 UTF-8 bytes. Sort by unsigned lexicographic member ID bytes at construction. Require canonical order at verification. Reject duplicate IDs, duplicate public keys, zero weights, invalid keys and unknown schemes. Require 4–64 Ethereum members. Arc conformance retains 1–256 members and 1–256 signatures. No Arc committee authorizes an Ethereum route.

| Policy | Encoding | Formation rules |
|---|---|---|
| `EqualWeight` | `0x00` | Every power = 1. Effective fraction 2/3, minimum `floor(2n/3)+1`. |
| `WeightedSupermajority` | `0x01`, then `B64(numerator)`, `B64(denominator)`, `B16(min_signers)`, `B16(max_single_signer_bps)` concatenated | Positive denominator, `2 × numerator ≥ denominator`, `numerator < denominator`, reduced fraction, signer and concentration limits below. |

#### Signer minimum and single-member veto

1. For **all weighted rosters with `n ≥ 4`**, require `1 ≤ min_signers < n` and `1 ≤ max_single_signer_bps ≤ 3_333`. Sum every power into `W_total > 0`. For every member, including nonvoters, require both `wᵢ × 10_000 ≤ W_total × max_single_signer_bps` and `(W_total − wᵢ) × denominator > W_total × numerator`. Thus neither count nor power gives a single member a veto. Even exactly one third fails the 3,333 bps limit.
2. Ethereum weighted authority uses exactly `(2,3,3,3333)` with 4–64 members. Equal weights at `n ≥ 4` give each member at most 1/4. Historical V1 formation stays unchanged.
3. Arc conformance uses `(2,3,1,3333)` at `n ≥ 4`. Both [archived fixtures](https://github.com/postfiatorg/postfiatl1v2/tree/8a59736d05e75561b8b755121d1852b0b6bb6c2c/crates/arc-conformance/fixtures) `arc-block-{a,b}.json` have 20 members, 20 signatures, total power 29,002 and maximum individual power 2,000. Neither exercises the small-set branch.
4. **Arc test fixtures only**, `n ∈ {1,2,3}` — use `(2,3,1,10000)` with `1 ≤ min_signers ≤ n`. Waive concentration and residual no-veto tests only here. Keep positive power, identity, signature and strict power checks. Equal powers require respectively 1, 2 and 3 valid signatures. A singleton therefore passes with one signer. No small roster can authorize Ethereum.

#### Canonical V2 encoding

```text
memberᵢ = L(member_idᵢ) || L(public_keyᵢ) || B64(voting_powerᵢ)
payload = B32(2) || signature_scheme_tag || policy_encoding || B16(n) || concat(memberᵢ)
root    = H("postfiat.bridge.committee.v2", payload)
```

No epoch, chain, JSON, sorting locale or certificate input enters this roster digest. The outer signed checkpoint binds domain, epoch and root. An encoding-only vector with tag 0x80, weighted (2,3,3,3333) and four members i = 1…4, ID = byte i repeated 20 times, key = byte i repeated 32 times, power = 1, has 300 payload bytes and root `8aca23a33e04e3d6495485c63ef41bfdb9c34c61e3dfa87a131a1396d251932f268454c085d6053f9582965db1ed393b`. These artificial ID/key pairs are for serialization only.

### 5.3 Authority and weight selection

PFTL has no weight on `FastSwapValidatorV1`. For a weighted route, governance binds **explicit voting power** to the exact governed roster. Use the existing amendment kind/value and activation-record mechanism (`crates/types/src/external_lane_types.rs:84-99,112-130`, `crates/types/src/shielded_bridge_governance.rs:1941-1972,2558-2581`).

1. Add one kind format `bridge_quorum_v2:<root96>:<weights>`. Here root96 is the lowercase V1 roster root, weights is exactly 2n lowercase hex characters in V1 roster order, each byte in 1–255 widened to u64, value is the positive authority epoch representable in u32.
2. At 64 members the kind occupies 17 prefix bytes + 96 root digits + 1 separator + 128 weight digits = 242 bytes, within the 256-byte text bound. The compact governance encoding applies only to PFTL. Arc uses its full u64 powers.

Validate the source roster, matching epoch, scheme, chain and derived weighted policy before amendment acceptance. Reject conflicting or repeated bindings for the same epoch and roster. Require a committed activation record and use the binding starting in the following block. Pass the derived committee through the same governance-to-execution resolution path as lane committees. No local weight file or unsigned certificate metadata is admissible. At an exact policy lookup, a pinned V1 root uses its equal adapter. A pinned V2 root must match the single reconstructed weighted root at that epoch. Reject missing, ambiguous or mismatched authority. No retry under another policy after failure.

Preserve `PftlUniswapRouteBridgePolicyUpdateOperation` (`transactions_mempool_receipts.rs:3503-3559`). Resolve a weighted root back to the governed source committee for the existing newest-committee and prepare-fence checks. Keep issuer authorization, exactly +1 epoch, unchanged code hashes/depth, zero outstanding and zero pending claims (`nav_vault_asset_execution.rs:6577-6662`). A weighted route never transitions back to a V1 root. Base retains its existing selector and effective-height rules. Governance power is a policy assignment. No balance-to-stake conversion or guarantee of independent beneficial ownership follows from these weights.

### 5.4 Shared verification

Implement `verify_bridge_checkpoint_certificate` in the proposed bridge module as a typed verifier over a validated committee, the authenticated expected root, a bounded vote slice and a scheme-specific membership/signature adapter. The adapter supplies the signer ID and validates a signature over the caller's canonical statement. It cannot supply voting power or choose a threshold. Return `(verified_signers: u16, signed_power: u128, total_power: u128)` as named report fields. Use the following order.

1. Validate formation and recompute the bound root. Require matching domain, authority epoch and root in the outer verifier. Reject empty, oversized or noncanonical Ethereum vote vectors before signature work. Preserve historical V1 below-count rejection before signature verification.
2. Build an ID lookup. Checked-add every roster power into W_total once. For each vote reject duplicate IDs, unknown members or zero power. Verify the exact signed preimage and key under the bound scheme. Only then increment k and add its roster power to W_signed. Never return early on quorum. Invalid extra signatures invalidate the entire certificate.
3. Use checked `u128` for all power sums, concentration tests, fraction validation and both products. Require `0 < W_signed ≤ W_total`, `k ≥ min_signers` and `W_signed × u128(denominator) > W_total × u128(numerator)`. Overflow rejects. Never use a float, saturating product, rounded percentage or division to decide weighted acceptance.

Use these proposed shared error variants and deterministic translations. Retain the original V1 canonical-order errors and validation precedence.

| `BridgeQuorumError` | Ethereum wrapper | Arc `ConformanceError` |
|---|---|---|
| `InvalidPolicy`, `InvalidRoster`, `ConcentrationExceeded` | `Codec(BridgeCodecError::NonCanonical("bridge committee"))` | `InvalidField { field: "validator_set", reason: "invalid bridge committee" }` |
| `RootMismatch` | `CommitteeMismatch` | `InvalidField { field: "validator_set", reason: "root mismatch" }` |
| `DuplicateSigner` | `Codec(BridgeCodecError::NonCanonical("ethereum checkpoint vote order"))` | `DuplicateSigner(address)` |
| `UnknownSigner` / `InvalidSignature` | `UnknownValidator` / `InvalidVoteSignature` | `UnknownSigner(address)` / `InvalidSignature(address)` |
| `PowerOverflow` | `Codec(BridgeCodecError::NonCanonical("bridge power overflow"))` | `VotingPowerOverflow` |
| `BelowQuorum` | `BelowQuorum` | `SubQuorum` |

**Ethereum.** Keep `verify_ethereum_checkpoint_certificate` as the public V1 compatibility wrapper with the same arguments and return shape. Use the shared core after adapter validation. Weighted calls resolve the native committee directly and return the original checkpoint reference and digest.

1. Retain `EthereumCheckpointVoteV1::signing_bytes` and `ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1`.
2. The node must check the same chain and scheme as execution, and observe RPC chain, block, receipts root and runtime code at the certified block (`ethereum_checkpoint_signing.rs:288-346`).
3. At the target, execution selects by `root_account_hash.is_some()` at line 403 of the execution verifier, while node lookup uses `validator_profile.is_some()` at line 534.
4. For weighted authority require both predicates to agree and the existing scheme match to pass. Preserve historical V1 validation.

**Arc.** Add the path dependency on `postfiat-bridge` to [`crates/arc-conformance/Cargo.toml`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/crates/arc-conformance/Cargo.toml) and re-export the native quorum types through the bridge crate. Keep the dependency one-way.

1. In `verify_fixture` retain schema, chain, bounds, previous Arc height validator query, block match, address derivation, duplicate-validator check, base64 decoding, SSZ `commit_preimage` and `verify_strict`.
2. Derive the roster digest from the queried set for internal consistency. Arc does not sign the PFTL committee root.
3. Preserve fixture-specific parsing errors. Reject any zero-power roster member at formation, even if absent from the votes.
4. Use the shared report in `VerificationReport`. Fixture conformance supplies no new trust anchor for live Arc ingress.

**Caller contract.** Route execution at `pftl_uniswap_ethereum_verification.rs:359` and assembly at `ethereum_checkpoint_signing.rs:368` resolve the same pinned root. Sort all supplied valid weighted votes, never truncate by count. The Base verifier at `external_lane_release.rs:217` and both builders at `external_lane_checkpoint_source.rs:687,711` keep the equal-weight wrapper, including active-committee enforcement and existing count truncation at lines 678–685.

### 5.5 Equivalence and limits

For n ≥ 4 let every wᵢ = 1. Then W_total = n and W_signed = k because distinct valid signers are counted once. Write `2n = 3 × quot + rem` with `0 ≤ rem ≤ 2`. If k ≤ quot then `3k ≤ 3 × quot ≤ 2n` and strict acceptance fails. If k ≥ quot+1 then `3k ≥ 3 × quot+3 > 3 × quot+rem = 2n`. Thus

```text
3k > 2n   ⇔   k ≥ floor(2n/3) + 1.
```

The minimum signer test duplicates that bound. With unchanged roster validation, vote order, preimages, scheme and signature checks, the adapter preserves the complete acceptance set for every supported V1 size, including Base. The equivalence is arithmetic for all n ≥ 4 even though V1 wire validation stops at 64.

For the live weighted fraction, two accepted signer sets intersect in power strictly greater than W_total/3 by inclusion-exclusion. Conflicting certificates require equivocation above that intersection bound if honest members sign at most one outcome per domain and height. The result relies on actual honest power and correct chain observation. Splitting an assigned weight into several keys preserves total power but can change signer count. Governance must validate membership independently.

## 6. Adversarial threat model & invariant proofs

Assume canonical PFTL finality, correct execution and cryptography, authenticated profile and controller registration, and exact-transfer vault tokens. A submitter, relayer or minority signer can supply arbitrary evidence. The security of a committee-certified external root depends on the enrolled signers. Treat source accounting and chain observation as distinct trust assumptions.

| Threat | Ordered defense | Invariant or limit |
|---|---|---|
| Count quorum attributes unsupported value to NAV | 1. Resolve each settlement source to independent verified ingress. 2. Reconcile receipt, allocation and outstanding ledgers. 3. Apply all three budgets and post-issue coverage. | A count certificate alone contributes zero. The ratio alone would still allow false value within budget. |
| Off-chain sweep followed by reuse across epochs | Bind both endpoints. Partition surviving principal at `H_base`, reconcile all removals through `H_cutoff` and rebuild T. | A lot belongs to at most one side. Source disclosure remains a trust assumption. |
| Stale principal appears current after a top-up | Keep original heights. Fold before mutation. Require the base to cover compacted keys. | Only the increase is a new credit. |
| Pre-deadline cancellation, competing mint or repeated cancellation | 1. Check strict expiry. 2. Check packet and both source keys. 3. Fence before effect. 4. Revert all writes on failed dispatch. | The time predicates partition timestamps. Even across blocks the second terminal action fails a shared key. |
| Reused cancellation after refund or consume | 1. Resolve locked packet. 2. Require `source_debited`. 3. Change exactly one terminal status and decrement exactly one claim. | Neither `source_refunded` nor `destination_consumed` satisfies the common predecessor. A second action cannot move supply. |
| Cross-route, cross-asset, wrong wallet or over-refund | 1. Bind checkpoint domain, code and emitter. 2. Recompute packet and receipt keys. 3. Match all V2 fields or recover V1 from the debit. 4. Pay only locked owner and amount. | Substitution changes a verified equality. Neither Ethereum recipient nor relayer controls source credit. |
| Discarded checkpoint or inconsistent heights | 1. Verify full certificate and receipt inclusion. 2. Match both signed heights and depth. 3. Compare V2 block number and enforce local delay separately. | A proof of a different inclusion block or head cannot satisfy the signed declaration. V1 relies on certified inclusion for its block number. |
| Weight skew or identity splitting | 1. Require approved roster, epoch, key uniqueness for V2 and concentration bound. 2. Count verified identities once. 3. Check power and minimum signers. | Example weights (30,25,20,15,10) give four signatures of power 70 a pass. For (30,25,20,15,5,5), four signatures of power 45 fail. A signer count cannot substitute for power. |
| V1 downgrade | 1. Select by activation and immutable route lineage. 2. Resolve exact authority root. 3. Decode once and reject mismatches. | A legacy event cannot settle a V2 controller debit. A V1 roster cannot validate a V2 root. |

### 6.1 Liveness & griefing resistance

| Attempt | Required defense | Residual limit |
|---|---|---|
| Change composition after cutoff with one small issue or by waiting for a lot to age | Compare only the frozen snapshot ID and composite. Reconcile actual debits and cumulative flow against that fixed opening state (§3.5 step 4). | A real shortfall, invalidated backing, tighter freshness bound or exhausted budget still stops affected price use. Age alone cannot force a new proof. |
| Submit one oversized credit or many dust deposits to poison the next packet | Apply the floor, row limit and asset-wide budget at the individual admission write (§3.3.3). A refused inflow has no overlay or counter effect. Unallocated custody does not join the candidate set. | Fully funded orders can consume real capacity. Gross accounting bounds turnover even with wash trades. Refresh remains possible by proving the reconciled base. No fairness or guaranteed order inclusion is assumed. |
| Race proof generation with a retirement, release or redemption | Read exactly end-of-cutoff state. Record later events once in live counters and custody. Repartition remaining principal at the next cutoff, including retirement at its actual height. | No blanket veto based on a receipt later than cutoff. Unexpected invalidation still triggers the breaker. |
| Repeat legacy refunds against the largest receipt history | Use the mandatory debit and prefix indexes (§4.4.1) even for a V1 log. Check terminal state first. Never rebuild the global tree within a refund. | Fixed lookup cost independent of history size. Certificate and trie verification retain their separate bounds. The ledger receipt ceiling remains a capacity constraint. |

**Refresh dependencies.** A valid prover, permitted submitter and finalizer, fresh evidence, route operator and a drained order book are required. Stop taking reservations that outlive a planned rebind, release outstanding entitlements and use the existing post-expiry release path. A policy permitting long-lived orders can delay route rotation. Alert before the remaining window falls below measured proof, challenge and drain time. An expired price never delays proof submission or an independently valid bridge exit.

**Safety boundary.** A fully compromised checkpoint quorum can certify a false receipts root and matching log. Inclusion against that root and additional event fields cannot prove actual Ethereum non-consumption. Local mutual exclusion still holds, but global refund-versus-mint exclusion requires an honest external-finality assumption. Likewise the NAV guest's attested inputs retain their declared trust class. No unconditional economic guarantee follows from a ratio cap, an event signature or a committee root. Halt affected exposure on contradictory observations.

## 7. Height-gated migration & rollout sequence

### 7.1 Consensus switches

Add these exact `Option<u64>` fields to `AssetExecutionCompatibility` and `Genesis`. The same strings name the governance kinds. All compatibility constructors initialize them to `None`. Use default/skip-none serde on genesis. Historical constructors preserve absence. `Genesis::for_new_chain` sets H_quorum and H_cancel to `Some(1)` and H_nav to `None`. New chains schedule H_nav by amendment with vault safety effective no later than H_nav. Vault safety is governance-only at `shielded_bridge_governance.rs:2061-2063` and `execution_actions.rs:955-957,1029-1031`.

| Symbol | Field and amendment kind | First effect | Invalid schedule code |
|---|---|---|---|
| H_quorum | `bridge_quorum_policy_v2_activation_height` | Authorize weighted governance bindings and native V2 lookup | `invalid_bridge_quorum_policy_v2_activation_height` |
| H_cancel | `bridge_cancel_v2_activation_height` | Signed refund fields, strict fallback, V2-only new controllers | `invalid_bridge_cancel_v2_activation_height` |
| H_nav | `navcoin_overlay_guardrails_v1_activation_height` | Component accounting, caps, new root, finalize/use checks and challenge guard | `invalid_navcoin_overlay_guardrails_v1_activation_height` |

For each field stem add `with_<stem>_activation_height`, `<stem>_active` and `<stem>_active_for_genesis` following `nft_escrow_asset_execution.rs:1553-1569,1659-1681`. Resolve `genesis.stem_activation_height.or(compatibility.stem_activation_height).is_some_and(|gate| gate > 0 && H_blk >= gate)`. Compatibility uses the earliest positive committed amendment. A malformed zero genesis height is invalid at genesis validation. A raw zero in compatibility is inactive. Evaluate at the executed PFTL height, including during replay, independently of wall clock, software version or Ethereum height.

1. Mirror `core_chain.rs:441-446,565-572,640-679`, `shielded_bridge_governance.rs:147-148,2112-2127` and both builders, future-value check and current-value readback at `crates/node/src/execution_actions.rs:983-986,1057-1060,3826-3835,4183-4186`. Include genesis inventory at `state_commitment.rs:2349-2383`.
2. Use uppercase `GOVERNANCE_KIND_` plus uppercase field name for the three constants.
3. Values must fit the amendment's u32 and exceed the committing block height. Reject a second schedule for the same gate, H_cancel without a scheduled H_quorum at or before H_cancel, or H_nav without H_cancel, strict scaling and vault safety scheduled at or before H_nav.
4. For missing active prerequisites return `bridge_guardrail_prerequisite_missing` on dependent transitions.
5. Reject malformed or conflicting weight bindings with `invalid_bridge_quorum_v2_binding`. Keep ordinary V1 verification available while no weighted binding exists.

### 7.2 Ordered cutover

For an existing chain let H_start be the finalized height recorded at the start of the release rehearsal. Set H_quorum = H_start + 10,000, H_cancel = H_quorum + 10,000 and H_nav = H_cancel + 10,000 using checked arithmetic. These deployment offsets define the scheduling procedure. Commit each schedule only after its preceding checks pass and while its value remains strictly in the future. If a target expires before commitment, take a fresh finalized H_start for the uncommitted step and schedule it 10,000 blocks later, preserving at least 10,000 blocks between existing-chain gates. Never change a committed target.

1. **Baseline.** Require full NAV state commitments, including allocation and receipt history (`state_commitment.rs:1845-1858,1912-1923`), before H_cancel or H_nav. Inventory pinned routes, controller and verifier deployments, committee roots, all outstanding packets, unique debit and initialization receipts, source balances, finalized NAV predecessors and pending challenges. Recover the actual inclusion height for each outstanding cancellation from finalized history. Build and verify the §4.4.1 indexes, including legacy-only prefixes. Compare `tree_root`, `debit_hash` and the emitted receipt commitment. Unreconstructable claims stay locked. Do not schedule H_cancel until all outstanding claims can settle under their pinned evidence rules. Replay archived blocks with the new readers and all new fields absent. Require identical transaction IDs, signing bytes, receipt roots, packet hashes, ledger roots, header hashes and acceptance codes.
2. **Authority.** Deploy compatible validators, signer, certificate assembler, packet builders and relayers before activation. At H_quorum keep existing V1 pins. Register the independently approved weight vector for the governed roster, verify both root computations and run equal-weight differential tests. New weighted routes require committed binding. Require a V2 weighted authority for new verified routes initialized at or after H_cancel on existing chains. On new chains with H_quorum = H_cancel = 1 wait for the first committed weight binding before verified route initialization. Existing route rotation follows §5.3 only after drain. Never rewrite a live committee in place.
3. **Controllers.** Rehearse both log families at H_cancel−1/H_cancel/H_cancel+1. Deploy upgraded contracts at fresh addresses with the correct immutable dependencies, verify runtime Keccak hashes and route commitments, and register fresh routes from H_cancel. For schema 2 start with live value disabled as required by `pftl_uniswap_ethereum_verification.rs:17-44`. Preserve the original controller and registry for every old packet. Route policy rotation cannot change runtime pins. New inventory must satisfy `nav_vault_asset_execution.rs:4983-5015`. Do not copy opening balances, nonces or entitlements. Enable exposure only through the existing route epoch path at lines 6414–6465 and 6487–6506 after successful mint, cancellation, refund and return rehearsal.
4. **NAV.** Reconcile principal predating H_nav into the proof base, resolve pending challenges through existing procedures and stop new affected issuance across the transition. Rehearse snapshot restoration, initialize counter origins and confirm manifest partitioning. No historical age backfill. At H_nav existing custody maps decode empty, old principal stays excluded and previously finalized packets remain history and delta anchors. Require the first gated proof to have `H_base ≥ H_nav−1` and `H_cutoff ≥ H_nav`. Refuse packets submitted before H_nav at new price use or finalization. Resubmit the next sequential epoch from the finalized cutoff version, obtain the V2 composite, finalize and rebind the route pricing packet. Restore affected issuance only after the new coverage checks pass.
5. **Read-back.** At each gate verify the effective height on independently replayed state and the first accepted and first intentionally refused fixture at that height. Compare canonical bytes and state roots between validators. In production observe outcomes without generating invalid live transfers. A local test, fork or deployed contract alone does not establish live settlement.

**Rollback and halt**

1. Before any committed schedule, revert the candidate binaries and retain the old route pins.
2. After scheduling, keep activation-capable validators. After activation never clear a flag, restore an older ledger, reinterpret a V2 log as V1 or reverse a terminal receipt.
3. On a discrepancy stop new issuance and exports on the affected route via `apply_pftl_uniswap_route_pause` (`nav_vault_asset_execution.rs:6519-6548`) and use primary `setMintPaused` (`PFTLUniswapPrimaryMarketV2.sol:206-210`). A route pause intentionally permits refunds and returns.
4. If checkpoint integrity is suspect, stop signing and relaying affected evidence, quarantine conflicting certificates and coordinate a consensus halt before accepting suspect credits. Pausing alone does not revoke existing certificates.
5. Resume only after replay from the last agreed state, reconciliation of each claim, matching roots and a forward-compatible correction under the active rules.

**Telemetry.** At each finalized PFTL block report exact integers and reason codes.

- Per asset record R, O, T, O_prev, H_base, H_cutoff, snapshot ID, net and gross flow, oldest included height, ratio/absolute/delta headroom and floor dust.
- Per route record authorized, native, claims, wrapped, imports, other, outstanding packet sum, authority epoch/root, verified signer count and signed/total power.
- Per vault record locked, measured balance, unique refunds and withdrawal commitments.

Alert immediately on negative headroom, duplicate terminal keys, nonzero supply residual, backing deficit, root disagreement, version mismatch on a pinned deployment or a certificate below policy. Reject invalid candidate state before commit. An unexplained surplus is quarantined. One confirmed accounting or finality discrepancy triggers the halt procedure. Routine rejected user inputs do not themselves trigger a halt.

## 8. Rust & Solidity verification & test acceptance matrix

These are required implementation tests. Paths resolve against §2 unless given in full. Each negative transition must also leave application balances, packet status, custody, terminal keys and consensus receipt collections unchanged. Compare transaction-level fees and sequence handling against the existing rejection path. For semantic mutations regenerate the containing proof fixture or test the post-verification predicate directly. Distinguish a synthetic verifier from a real proof in every result.

### 8.1 Rust reserve, custody and replay

| ID | Target and class | Input or single mutation | Required result |
|---|---|---|---|
| N01 | `crates/nav_reserve_protocol/src/lib.rs:88-153`, codec | Original fixture, O = 75, repeated 0b root, O_prev = 0 | V1 vector unchanged. V2 exactly §3.4. Mutating any encoded policy byte changes the digest. |
| N02 | `nav_sp1_verifier.rs:801-855`, real proof | Qualified 584-byte fixture at height 776, expected net 1,100. Flip proof byte 100. Separately decode 583, 585 and 632 bytes. | Original proof passes historical context. The fixture interval is [1,3]. Test the gated unit check independently of submission lag. The synthetic `05` × 48 unit ID at `nav_sp1_verifier.rs:759` cannot substitute for the derived asset unit. Gated unit validation with `micro_usd` rejects it with `ValuationUnitMismatch`. Mutation gives `Groth16Invalid`. Wrong sizes give `PublicValuesDecode` at decode boundary. |
| N03 | `nav_sp1_verifier.rs:216-313`, unit | Valid proof context, change only the attestor root, composite root, proven residual or valuation scale binding | Respectively `AttestorRootMismatch`, `SourceRootMismatch`, `PublicValuesMismatch`, `ValuationUnitMismatch`. |
| N04 | Host helper, boundaries | V = 1, R = 100,000, O_prev = 0. Try O = 10,000 and 10,001. Separately R = 0, O = 1 and R = u64::MAX, O = 1. | Pass at 10,000. Then `nav_overlay_ratio_exceeded`, `nav_overlay_zero_base`, `nav_subscription_overlay_overflow`. |
| N05 | Host helper, independent limits | Use the absolute and delta rows of §3.6. Reduce each O by one. Lower O from 14,000,000,000 to zero. | Named absolute and delta errors, equality passes, decrease passes. At the next epoch zero is the new baseline. |
| N06 | `market_nav_asset_types.rs:961-994`, arithmetic property | For T = 1…1,000, S = 1…128 and U ∈ {1,100,10⁶}, compare integer division and claim ceiling. Test BPS 0, 1, 1,000, 2,500, 2,501 separately. | Every positive floor covers S and nav_px+1 fails. Zero floor cannot finalize. Helper admits only 1…2,500, live projection always 1,000. |
| N07 | `crates/execution/src/navcoin_vault_safety_tests.rs:450,616`, differential | `micro_usd` with precision 8, `usd_1e8` NAV, 3 settlement atoms. Then unknown unit and `usd_1e39`. | Strict value 300. Both malformed/overflowing units give `invalid_nav_valuation_unit`. Pre-gate scaling fixtures unchanged. |
| N08 | `crates/execution/src/market_nav_execution_tests.rs:3416`, allocation-only component | No gated route activity. Permit a 110-block observation span. H_cutoff = 1,000, H_base = 890. Set retirement in that version to 890, 899, 900, 1,001 independently. Replace a qualifying receipt by count-only evidence. | Excluded, `nav_overlay_expired`, included, `nav_overlay_height_invalid`, then `nav_overlay_backing_invalid`. |
| N09 | `pftl_source_settlement.rs:49-88`, isolated custody arithmetic before intake checks | Source principal 80 at height 900 and 20 at 980, H_base = 930, H_cutoff = 1,000. Redeem 7 at 1,001. | Only 20 qualifies at cutoff. At 1,001 fold the 80 first, then debit 7 from key 980. Map `{980:13}`, unmapped 80, principal 93. Frozen 20 stays committed. Account for the debit once in live coverage. No spread or escrow enters O. |
| N10 | `nav_vault_asset_execution.rs:476-719`, cutoff capacity helper | Two routes use the same series with principal 60 and 41 against 100 outstanding. Swap ledger iteration order. Reduce 41 to 40 and compare again with no other series custody. | Both overcommitted permutations fail backing. Both exact fits yield identical root and O = 100 at equal scales. |
| N11 | `nft_escrow_asset_execution.rs:2550-2569,2900-2972`, state | Finalized epoch 7, submit 9, remove packet 7, regress cutoff, then expire the receipt between valid submit and finalize | `nav_overlay_predecessor_invalid` for gap or missing packet, `nav_overlay_cutoff_regressed`, `stale_vault_bridge_receipt`. No new finalized epoch. |
| N12 | `nft_escrow_asset_execution.rs:2788-2849`, activation | Same valid unchallenged provider-neutral packet, sufficient bond, challenge at H_nav−1 and H_nav on separate states | Historical challenge behavior before H_nav. At H_nav `nav_packet_consensus_verified`, unchanged challenger balance and halt state. Ledger and legacy SP1 guards remain active. |
| N13 | `crates/node/src/state_commitment.rs:1884-1898,5625-5641`, differential | Deserialize old custody, serialize empty extensions, then move one principal atom from key 950 to 951 at fixed principal and last update 960 | Old root identical for absent extensions. Full ledger and newly derived overlay roots change for eligible keys at that cutoff. Existing frozen IDs do not change. Export route hash stays unchanged. |
| N14 | End-to-end epoch 8, §3.7 | Run blocks 1,000–1,025, two subscriptions, two entitlement releases and two redemptions, including the age-101 fold. | Same packet ID, snapshot ID, composite and price throughout use. Gross 7,000, net 3,000, supply and backing 104,000. Series balances 0 and 4,000. |
| N15 | Cap and recovery, §3.7 | Add 3,000 at 1,026. Try either direction for 10 more. Refresh and rebind at 1,048. | Equality passes. Both excesses give `nav_epoch_flow_exceeded`. New baseline 107,000, counters zero, issue 10 succeeds. A route-only rotation cannot reset usage. |
| N16 | Expiry and recovery, §3.7 | With longer independent freshness bounds, test the same order at 1,100 and 1,101 on separate branches. Reconcile, submit and finalize at 1,101/1,104/1,109. | Pass at equality, then `nav_price_window_expired`. Old pin fails after rotation. New pin admits 10. |
| N17 | Cutoff lag and restore | With `H_cutoff = 1,000`, submit independently at 1,000, 1,001, 1,010 and 1,011. At finalization evict rolling history but retain the pinned record. Then alter its ancestor root. | `nav_cutoff_lag_invalid`, pass, pass, `nav_cutoff_lag_invalid`. Pinned record survives eviction. Alteration gives `nav_cutoff_snapshot_invalid`. |
| N18 | In-flight activity and rollover | Run epoch 9 twice, with and without the §3.7 issue at 1,042. Repeat with that issue after submission at 1,045. | Frozen `S′ = 104,000` in all cases. No issue gives 104,000 live and zero flow. Either issue gives 104,500 live, 500 in and zero out. No reset at finalize or rebind. |
| N19 | Retirement race and impairment | With 100 shares of direct headroom in both packets, retire 100 of qualified new backing at 1,003 via direct mint at par under epoch 7. Independently simulate a value-neutral transfer, a reconciled release and a confirmed slash of an included lot. | New retirement absent from epoch 8 rows, charged once as 100 in and present once at next reconciliation. Transfer costs zero. Release deducts once. Slash gives `nav_backing_invalidated` until repaired and reproved. |
| N20 | Intake and conservation | Use whole USD with ample ratio, order and supply limits. Start at zero flow and try 10,001, then 9, then 10. Independently try a new key with 1,024 occupied, then reconcile through cutoff. | `nav_epoch_flow_exceeded`, `nav_intake_limit_exceeded`, pass. Extra key fails intake. Rejected writes change no lot or budget. Valid packet still finalizes. Dust remainders survive. |
| N21 | Same-block ordering and drift | In whole USD with 9,980 gross and room, issue 10, redeem 10, issue 10 in one block. Separately set `R = 100,000`, `O = 9,995` and try a 10-unit credit. | First two pass at unchanged net and 10,000 gross. Third fails volume. Second case gives `nav_overlay_live_limit_exceeded`. No partial writes. |
| N22 | Direct claim and settlement | At par burn 100 shares into a pending direct claim, refresh with liability included, settle exactly 100, then try duplicate settlement. | Burn reduces live supply and available backing by 100 and charges outflow once. Settlement discharges liability without a second debit or flow charge. Duplicate fails. |

### 8.2 Controller, receipt and accounting tests

Use independently seeded gate heights for boundary tests. The §7.2 rollout spacing applies to deployment rehearsals. Use the valid §4.5 cancellation with PFTL export at 10, tree at 12, refund window opening at 20 and execution at 20. For the legacy controller case use H_quorum = 1, initialization at 1 and H_cancel = 15 so the debit precedes H_cancel. For upgraded lineage use H_quorum = 1, a committed weight binding at 3 and initialization at H_cancel = 5. Include a second route receipt at 12 and another receipt at 13 to distinguish all three roots.

| ID | Target and class | Input or single mutation | Required result |
|---|---|---|---|
| C01 | `ethereum_receipt.rs:213-239,411-439,465-484`, Solidity/Rust differential | Encode §4.1 in both upgraded controllers, decode and re-encode all 4 topics and 320 bytes | Exact topic 0 and receipt vector, full struct equality. V1 decoder reports `ethereum_event_topic_mismatch`. |
| C02 | `ethereum_receipt.rs:519-589`, ABI boundary | 319 or 321 bytes, three topics, byte 64 = 1, byte 160 = 1, wrong emitter, each separately | `ethereum_event_abi_size_invalid`, `ethereum_event_topic_count_invalid`, `ethereum_event_address_padding_invalid`, `ethereum_event_integer_overflow`, `ethereum_event_emitter_mismatch` by case. |
| C03 | `pftl_uniswap_ethereum_verification.rs:235-277`, binding | Change one of route, sender, recipient, native asset, settlement asset, amount 60→59 or 61, settlement value +1, packet digest, source commitment, receipt commitment or deadline in an otherwise included V2 log | Each gives `pftl_uniswap_ethereum_cancellation_binding_mismatch`. Test both source-packet encodings. |
| C04 | Same verifier, legacy | Valid V1 handoff and primary logs. Replace topic 3 by the old fixture filler at `ethereum_checkpoint_signing.rs:1830-1834`. Separately select H_tree = 10, 13 or 20. | Both originals pass with correct pins. Filler and wrong valid tree fail cancellation binding. Current height gives `pftl_uniswap_export_receipt_invalid`. |
| C05 | `transactions_mempool_receipts.rs:3769-3809`, signing | Old operation with all extensions absent. Add (140,152,12), then remove one or change any one height. | Old bytes unchanged. Every changed complete tuple changes signing bytes. Partial tuple invalid. Missing post-gate verified tuple gives `pftl_uniswap_cancel_heights_invalid`. |
| C06 | `crates/node/src/ethereum_checkpoint_signing.rs:1370,1836-1878`, integration | Sign declaration (141,152) or (140,153) over certificate (140,152). Separately set log height 139, certified head 151, or execute at 19. | First three give `pftl_uniswap_ethereum_height_mismatch`. Under-depth certificate fails checkpoint validation. Early refund gives `pftl_uniswap_refund_before_window`. |
| C07 | `market_nav_execution_tests.rs:4068`, state machine | Enumerate both orders of consume/refund and duplicate each terminal operation. Replay the §4.5 trace. | Exactly one terminal transition. Subsequent refund gives `pftl_uniswap_packet_not_refundable`, subsequent consume `pftl_uniswap_packet_not_consumable`. authorized stays 1,000. |
| C08 | `crates/ethereum-contracts/test/PFTLUniswapPrimaryMarketV2.t.sol:187-213,240,250`, Solidity | Deadline 500. Cancel at 500 and 501 on separate states. Pause mint before the latter. Retry cancel and test mint after expiry. | `CancellationBeforeDeadline`, then one V2 log, zero mint, three keys fenced, retry `PacketReplay`. Unpaused late mint gives `DeadlineExpired`. |
| C09 | `crates/ethereum-contracts/test/PFTLUniswapHandoffController.t.sol:180-215`, Solidity | Cancel at 1,501 for deadline 1,500. Separately mint at 1,600 for deadline 1,600 and cancel at 1,601. Mutate only receipt root in the upgraded digest helper. | First cancel fences registry with no token movement. Consumed packet gives `PacketReplay`. Receipt-only mutation leaves upgraded debit digest unchanged but fails original receipt acceptance. |
| C10 | `crates/ethereum-contracts/test/PFTLReceiptFinalityVerifierV2.t.sol:213-272,295,616-673`, atomicity | Request context outside callback, use wrong key, force early cancellation rollback, retry after expiry, then reprove same identifier at a later tree | `WrongBinding("cancel_context")` for unauthorized reads. Failed call leaves both replay records clear. Retry succeeds once, later proof gives `ReceiptAlreadyConsumed`. |
| C11 | Both upgraded controllers, fuzz | Block number or timestamp = 2⁶⁴, then either amount = 2⁶⁴. Compare up to 2⁶⁴−1 at the conversion boundary only. | `CancelFieldInvalid` with the exact §4.2 field. No truncation. In-range conversion never bypasses unchanged caps. |
| C12 | `crates/ethereum-contracts/test/PFUSDCTier4.t.sol:308-331`, escrow | Deposit 42 for Alice, independent relayer, wrong route, valid rejection while paused, duplicate rejection, token recipient delta 41 for promised 42 | Wrong route and duplicate give `DepositNotRefundable` after proof acceptance. Valid payout goes only to original depositor. Bad delta gives `UnexpectedTokenBalanceDelta` with refund flag rolled back. |
| C13 | `nav_vault_asset_execution.rs:1498-1542`, Arc | Attempt rejection with counted receipt, unused deposit within cap by unrelated caller, signed abandonment by recipient on unused refundable deposit | `arc_deposit_already_used`, `arc_deposit_not_rejected`, then cancelled with no issued credit. |
| C14 | `crates/ethereum-contracts/test/PFTLUniswapOfficialFork.t.sol:14-36`, fork | Select chain 1 at block 25,440,306. Verify existing code checks, deploy isolated upgraded fixtures, exercise deadline equality and +1, capture logs for C01 and compare runtime pins. | Only the expired branch emits V2. No real funds or broadcasts. Missing pinned fork data blocks fork acceptance. Mock proof success does not satisfy the real-proof gate. |
| C15 | Historical index differential, §4.4.1 | Bootstrap mixed and legacy-only prefixes, include an unchanged height, odd leaf count, duplicate, wrong route and enriched redemption. Compare to offline roots, restart and replay. | Every valid prefix matches sorted all-route reconstruction. Reject ambiguous or invalid records. Same indexes after restart. Missing local coverage requires restore. |
| C16 | Refund work bound | Instrument lookup at 1, 65,536 and 131,072 receipts using a helper fixture. Exercise a full refund with room for its terminal receipt. | Same fixed lookup bound, one debit validation and no historical scan, root rebuild or RPC per refund. No bypass of the receipt collection limit. |
| C17 | Handoff gate | Try a new verified legacy handoff export immediately before and at `H_cancel`. Exercise its pre-existing refund and an immutable primary export. | Historical rules before the gate, then `pftl_uniswap_legacy_handoff_export_disabled`. Strict old exit and permitted primary export still work. |

### 8.3 Quorum and cutover tests

| ID | Target and class | Input or single mutation | Required result |
|---|---|---|---|
| Q01 | `ethereum_checkpoint.rs:70-99,158,199` and proposed `quorum.rs`, differential | Every n = 4…64, k = 0…n, unit powers. Compare original wrapper and adapter, including empty input, wrong order, duplicate ID, unknown voter and invalid trailing signature. | Identical V1 outcomes, error precedence and digest. For otherwise valid votes accept exactly k ≥ floor(2n/3)+1. |
| Q02 | Proposed `bridge_quorum_types.rs`, encoding | §5.2 vector. Reverse input before construction, mutate one weight, policy tag, scheme byte or key byte. | Construction sorts to the golden root. Each distinct valid encoding changes root. Unsorted stored roster and duplicate keys fail formation. |
| Q03 | Proposed `quorum.rs`, strict threshold | Weights (3,3,2,2,2), W_total = 12. Sign 3+3+2 then 3+2+2+2. Separate weighted roster n = 5 with all powers 1 and minimum 5. | 8 fails `BelowQuorum`, 9 passes. Weighted minimum 5 of 5 fails formation under the no-veto rule. |
| Q04 | Same, concentration and arithmetic | (3333,3333,1667,1667) then (3334,3332,1667,1667). Separately use zero power, fraction 1/3, denominator zero, 3/3, or checked multiply u128::MAX by 3. | First roster passes. Second gives `ConcentrationExceeded`. Invalid roster, invalid policy and `PowerOverflow` respectively. |
| Q05 | [`crates/arc-conformance/src/lib.rs:300-310,351-368`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/crates/arc-conformance/src/lib.rs#L300), golden | Run both referenced Arc fixtures. Then keep one signature, duplicate one address and set an unsigned member's power to zero independently. | Each original reports 20 signatures and total power 29,002. Mutations yield `SubQuorum`, `DuplicateSigner`, and invalid committee. |
| Q06 | `external_lane_release.rs:1617,1707,1877`, `external_lane_checkpoint_source.rs:678-711`, Base | Replay valid lock, one below count quorum and prior committee certificate after effective move | Identical accepted operation bytes, `BelowQuorum` at assembly and `EXTERNAL_LANE_COMMITTEE_INACTIVE` at release. |
| Q07 | `ethereum_checkpoint_signing.rs:349-370,1924`, rotation | Sign a weighted (30,25,20,15,10) roster with the last four members. Attempt rotation with one outstanding claim, then drain and move to the next governed epoch. | Power 70 passes. Undrained update gives `pftl_uniswap_bridge_policy_handoff_active`. After valid rotation old authority is refused. |
| Q08 | Proposed `quorum.rs`, minimum signers | Weighted (2,3,4,3333), powers (25,25,20,15,15). Sign the first three then the first four. | Power 70 with k = 3 fails `BelowQuorum`. Power 85 with k = 4 passes. |
| Q09 | Small Arc fixtures, §5.2 | Generate valid unit-power Ed25519 sets of size 1, 2 and 3 with the Arc-only policy. Submit all signatures, then remove one. Try each size on Ethereum. | All three complete sets pass. Empty singleton vote list gives `Bounds`, other reduced sets `SubQuorum`. Ethereum rejects all three rosters. |
| G01 | `execution_actions.rs:955-986,1029-1060,3826-3835`, replay | H_start = 100. Compare 10,099/10,100, 20,099/20,100 and 30,099/30,100. Test unset, raw zero, equal-to-commit height and genesis precedence. | Gates switch at 10,100, 20,100 and 30,100 exactly. Unset/zero inactive. Nonfuture governance rejected. Genesis wins. |
| G02 | Route verifier and packet builder, downgrade | V1 on lineage initialized at or after H_cancel, V2 on lineage initialized before H_cancel, V1 composite on a gated reserve submission, old pending packet at H_nav | `pftl_uniswap_cancel_version_mismatch` in both log cases, `nav_reserve_source_root_mismatch`, `nav_overlay_resubmit_required`. |
| G03 | Node and execution, archived-chain differential | Replay the same finalized archive with baseline and candidate through each inactive prefix. Run the boundary blocks under candidate validators twice from independently restored parent state. | Zero byte differences before the relevant gate. Identical candidate receipts and state roots across runs. Preserve exact historical Orchard state where the inventory calculation crosses that boundary. |

**Release acceptance.** Require all rows, one genuine qualified NAV Groth16 proof, one genuine export receipt proof through the pinned verifier and a successful finalized cancellation-log inclusion through the Rust verifier. Report fixture, real-proof, fork, archive and deployed observations separately. A skipped proof, missing archive or unavailable fork leaves the corresponding gate unsatisfied.
