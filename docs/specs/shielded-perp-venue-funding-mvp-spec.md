# Shielded perpetual-venue funding with pfETH

**Decision — stop before deposit.** No destination has both a usable burn admission and a complete delivery procedure. This is a specification for evaluating a route and recovering an interrupted attempt.

The wallet selects a route (F1). The user locks wrapped ether on Ethereum (F2) and claims pfETH on Post Fiat, then shields it in one note (F3). An association publisher supplies the approved root for a private spend (F4). The spend returns public pfETH (F5). A venue observer signs a market observation before the user burns that pfETH. A separate proof releases WETH on Ethereum (F6). A sponsor can relay calls (F7). Only a matched venue credit counts as funding (F8). If any step stalls, reconcile the last confirmed state (F9).

## 1. What would permit a deposit?

| Destination | Burn rule (F6) | Delivery (F8) | Privacy (F4) | Deployment | End-to-end test |
| --- | --- | --- | --- | --- | --- |
| Hyperliquid core | Blocked | Design only | Uncalibrated | Unverified | Missing |
| Lighter | Blocked | Design only | Uncalibrated | Unverified | Missing |
| Hyperliquid HIP-3 | Supported for matching policy | Missing | Uncalibrated | Unverified | Missing |

### What would open one route?

HIP-3 is the only candidate with a matching burn rule. Its unresolved delivery step is a blocker even for an otherwise valid admission. The verifier’s chain check in F6 is a second independent blocker until a deployment demonstrates that the configured chain ID equals the execution chain ID.

The following proposed responsibilities apply in order to a single row. An admission for one market cannot establish delivery to another.

| Step | Responsible role | Evidence needed to advance |
| --- | --- | --- |
| 1. Admission | Protocol implementer | Add a native rule for core or Lighter, or exercise the existing HIP-3 rule. Show acceptance of the intended market and rejection of substituted indices, labels and asset number. |
| 2. Delivery | Venue integrator | Bind that admission to the collateral path, customer account and credit record. A market signature cannot direct the released WETH. |
| 3. Privacy | Wallet implementer | Calibrate both F4 models and test refusal on incomplete history, unbounded remaining weight or a known source-to-exit map. |
| 4. Deployment | Deployment operator | Verify the live vault, token, verifier, chain IDs including `arbitrumChainId`, code hashes, circuits, proof programs and observer keys. |
| 5. Recovery | Integration tester | Reconcile one deposit through credit. Interrupt and retry exit, burn, release and delivery. Check for double consumption and duplicate payment. |

### What the components establish

**A successful private exit leaves public pfETH on Post Fiat.** The user still needs a burn, a proven WETH release and a venue credit before counting any margin. This specification follows one user, one whole note and one destination account at source revision `13a1affac19915333bf46854d352a5d45d9dff2f`.

| Status | What a successful step establishes | What remains outside that step |
| --- | --- | --- |
| CODE · Ethereum vault | Exact scaled token deltas and a record of each obligation or payout | Correct token behavior, verifier configuration, owner availability to unpause and finality |
| CODE · Asset-Orchard | A spend authorized against a retained root moves value from the pool to a public account without publishing the note opening | Source anonymity, accuracy of the approval list, protection of wallet metadata and external delivery |
| CODE · delegated account | A signed, ordered batch completed its low-level calls | Economic success, safe calldata, independent relays and margin availability |
| SPEC ONLY · combined route | The wallet rules below define when to advance, hold or reconcile | No LIVE deployment, venue terms, end-to-end privacy measurement or guaranteed refund is asserted |

Assume honest ledger finality, sound proofs, pinned contract code and a wallet that protects keys, witnesses and the source-to-exit map. A watcher can match public amounts, timing, gas funding and return flows. A sponsor can retain requests. A venue sees its customer account. Treat an operator with the map as able to link both ends.

**Evidence boundary.** No test cited here runs this entire path. The WETH tests substitute fixed finality. The verifier tests exercise another asset. The Orchard tests exercise issued assets independently of the WETH contracts. The combined route below is a wallet acceptance specification.

### Terms used at the handoffs

| Term | Meaning |
| --- | --- |
| pfETH | An issued Post Fiat asset accounted for in integer atoms. WETH is the wrapped token held by the Ethereum vault. |
| NAV state | Net asset value accounting in the ledger. Redemption checks the registered asset, issuer and live valuation epoch. |
| Source series | The route-specific asset used for balance movement when series accounting is active. Check it against the source bucket even when the family code is pfETH. |
| Reserve packet hash | The redemption's `reserve_packet_hash` identifies the reserve evidence for the requested NAV epoch. It is distinct from the venue signature. |
| Disclosure hash | The `disclosure_hash` supplied to the exit verifier binds the disclosure reference into the spend. It cannot by itself establish membership. |
| DEX and market | The exchange and instrument labels in the funding policy. HIP-3 identifies a builder-deployed exchange by a nonzero index. |
| Sound circuits | The height-dependent verifier selection for Asset-Orchard. Funding needs the v3 private-egress circuit. |

## 2. Follow one principal

```text
F1  User freezes terms in the wallet. No value moves.
F2  User ── WETH ──> Ethereum vault (obligation recorded)
F3  Deposit evidence ──> Post Fiat public pfETH ──> private note
F4  Association publisher ── signed approved root ──> wallet
F5  Wallet ── two proofs ──> Post Fiat spends note and credits public pfETH
F6  Venue observer ── signed status ──> user submits burn on Post Fiat
    Finalized burn evidence ──> Ethereum vault ── WETH ──> recipient
F7  Sponsor relays user-authorized calls where the route permits
F8  Core proposal   Ethereum ──> Arbitrum ──> venue account
    Lighter proposal             Ethereum ──> venue account
    HIP-3                        delivery undefined
F9  Wallet reconciles at the first uncertain step on any path
```

**Where funds can stall.** After F3, exclusion from the approved tree can strand the note indefinitely. After F5, the nullifier prevents reuse even if the venue closes. After the F6 burn, failure to release WETH cannot restore public pfETH. The wallet must expose these risks before F2.

Use this route only when the chance to obscure which exit belongs to a public deposit warrants the extra waiting, proof costs and bridge exposure. Direct funding avoids those steps. An unusual amount can remove the entire privacy benefit.

| Step | Advance only on | Value after confirmation |
| --- | --- | --- |
| F1 | Eligible route and complete quote | WETH still held by user |
| F2 | Vault deposit record and finality | WETH backing a recorded obligation |
| F3 | Finalized claim, then authorized shielding | Public pfETH, then one spendable note |
| F4 | Both proofs and wallet approval | Note still unspent |
| F5 | Accepted exit and matching nullifier | Public pfETH on the exit account |
| F6 | Finalized redemption, then proven payout | Queued claim, then WETH on Ethereum |
| F7 | Successful calls and verified balance deltas | Assets at the last reconciled address |
| F8 | Matched venue ledger entry | Credited collateral |
| F9 | Reconciliation after interruption | Resume from the last confirmed row |

A missing transition leaves the operation at its last confirmed state. F6 has two irreversible boundaries. Record the burn before attempting release.

### F1 — Authorize the route (wallet policy)

First require an eligible F8 row and a calibrated privacy decision under F4. Before sending, freeze the chain and genesis, route epoch, vault, token and code hashes, asset ID, pool, principal, recipient on each chain, venue account, collateral, margin mode, quote expiry, minimum credit, maximum spend, fee budgets and recovery account. Reject incomplete or changed terms. Keep the signed bytes and identifiers encrypted locally before broadcast.

Use the [configurable denomination amendment](shielded-funding-configurable-denomination-20260905.md). Parse a positive decimal ETH string with at most nine fractional digits into integer pfETH atoms `D`. Reject floats, missing amounts, excess digits and values above `2^64 − 1`. There is no default size. One pfETH atom represents 1,000,000,000 WETH wei. Reserve gas, proof costs and PFT separately.

### F2 — Lock WETH (CODE)

In `WETHBridgeVaultL1.depositV2`, let `O` be total obligations in atoms. Require an unpaused vault, `1 ≤ D ≤ 2^64 − 1 − O`, 1–256 recipient bytes and a nonzero 32-byte route binding. The vault checks length. The wallet must validate the actual destination. With `K = keccak256`, compute the 32-byte ID using standard Solidity ABI encoding.

```text
id = K(abi.encode("postfiat.erc20_bridge.deposit.v2", block.chainid,
       address(this), address(token), msg.sender, D,
       K(bytes(pftlRecipient)), nonce, routeBinding))
```

Reject a seen ID. Require successful transfer and an exact vault increase of `D × 10^9` wei. Mark the ID, add D to O and store the depositor, amount, recipient hash, route binding and nonce. Slot 0 holds O. Slot 1 is the record mapping. The event reveals the recipient text. Direct transfers create no deposit record.

### F3 — Mint and shield (CODE with stricter wallet acceptance)

The Post Fiat ledger calls each source-backed accounting partition a bucket. A trust line records an account's balance in an issued asset.

1. **Prove the deposit.** For the Ethereum WETH profile match `VaultBridgeDepositPropose` evidence to the F2 event and permanent record. The Ethereum ingress check compares `PfEthEthereumIngressPublicValuesV1` with the selected source route, policy, manifest, depositor, recipient and hash, amount, nonce, binding, deposit ID and evidence root. Substituting an arbitrary token fails with `ethereum_ingress_source_route_unsupported`. Require the ledger's finalized deposit state before claiming.
2. **Claim.** Submit `VaultBridgeDepositClaim` for D under the recorded policy. The claim checks finalization, expiry and amount. Where source series are active, match the route epoch and derived series. Require the original authorized recipient even where delegation is allowed. Reconcile the receipt, bucket and exact trust-line credit. An asset gate can route value to a hold. A hold is insufficient to shield. Never claim a second time to clear it.
3. **Shield.** Submit a validated `AssetOrchardIngressV2ActionPayload` with a signed transparent burn, matching asset, D, encrypted output and fresh commitment. The node checks pool identity, commitment uniqueness and entry permission. It executes the burn with the supplied delivery on a copy, adds the commitment and encrypted record, credits D to the pool and appends a new root. Both states commit after validation. On `duplicate_output_commitment` or `asset_orchard_ingress_burn_rejected`, no new note is created. Recover the opening locally and verify its value and commitment before counting it.

The ingress burn moves value into the pool. It creates no Ethereum withdrawal. Keep the source-to-note map off the relay.

## 3. Spend the note and release WETH

### F4 — Bind one exit and obtain both witnesses

1. **Select the policy.** For current pfETH require `Genesis.shielded_funding` with the exact asset ID, nonempty `dex` and `market` and distinct Ed25519 association and venue keys. The policy matches by asset ID first. A missing or mismatched policy closes pfETH (ASCII case insensitive), including on a new chain. Use `shielded-funding.v1` and satisfy the governed egress checks.
2. **Freeze the exit.** Use pool `asset-orchard-v1` and schema `postfiat-asset-orchard-private-egress-action-v1`. Check note domain, asset and tag. Require `amount = note.value > 0` and `fee = 0`. There is no change. Require active sound circuits and `asset_orchard.private_egress.v3`. The earlier v2 verifier cannot satisfy this funded route.
3. **Authenticate the set.** The publisher signs the compact JSON array `["postfiat.funding.association.v1", genesis_hash, height, root]` with no formatting spaces. Height is the execution height. The publisher decides which commitments qualify. The signature authenticates that decision without establishing its accuracy.
4. **Prove both memberships.** Supply ordered `commitments`, `height` and a `root_signature` byte array to `asset-orchard-private-egress-create --association-file approved.json`. Prove the same note against the pool and approved trees. Put the second root, root signature, randomized verification key, proof and spend authorization in `association`. Both proofs must bind the same nullifier and exit. See the distinct two-tree precedent in reference 3.
5. **Before export**, repeat the wallet privacy decision below. A valid proof does not conceal the approved root, amount or timing.

#### Privacy decision before export (wallet policy)

| Parameter | Proposed threshold | Evidence needed before use |
| --- | --- | --- |
| Delay after finalized shielding | Six hours, then common hourly windows | Observed arrivals and spend timing by denomination |
| Waiting prompt | 48 hours | Tested recovery workflow |
| Data age | At most one hour | Timestamped, complete history |
| Plausible clusters | At least eight | Ownership grouping and cover labels |
| Maximum cluster probability | At most 1/8 | Validated weights for each observer |

These thresholds are uncalibrated. Without validated models return **inconclusive** and block automatic export.

1. **Freeze inputs.** Record payload, anchor, nullifier, denomination, venue, destination, observation cutoff, candidate window and model versions under `funding-destination-denomination-v3`. At entry check feasibility. After the delay select randomly among eligible windows locally.
2. **Separate observers.** The public view includes amounts, creation and spend timing, gas funding and return flows. The operator view adds known cover assignments and sponsor and relay records. If the operator knows the source-to-exit map, fail that view immediately.
3. **Enumerate histories.** Condition on the target making a completed exit. Assign eligible notes to observed spends without reuse. Respect creation times, retained anchors, exact asset and amount, known ownership, venue and spent status. Keep other denominations as constraints. Group destinations by common control.
4. **Bound each cluster.** Precommit a nonnegative weight per history under each timing, volume, ownership and cover model. Let T be total explored weight and W(C) the subtotal assigning the target to cluster C. With complete enumeration, probability is W(C)/T. With a certified upper bound U on unexamined weight, use `(W(C) + U) / (T + U)`. This pessimistically assigns the entire remainder to C. Check unseen clusters too, with W(C) = 0.
5. **Decide.** Fail a deterministic link or established threshold violation. Return inconclusive on missing, stale or unbounded inputs, zero total weight, or an unresolved threshold. Pass only when both views meet every bound under every model. Show both results. Repeat before each export or retry. At the prompt offer waiting or F9 reconciliation without waiving any check.

#### Reproducible search bound (proposed wallet algorithm)

For each view, freeze a maximum number of expanded states, a deterministic ordering of spends by height and transaction position, and candidate notes ordered by commitment. Use a depth-first traversal. Each branch assigns one distinct candidate to the next spend. Prune only impossible histories. At a leaf add the model weight to T and the target cluster’s subtotal. Retain one record for each unexplored branch when the expansion limit is reached.

If a validated model supplies a finite upper bound M on each leaf weight, an unexplored branch with r remaining spends and at most n candidates per spend contributes at most `M × n^r`. Use one as the count for zero remaining spends. This overcounts histories with reuse, which is safe for the upper bound. Sum across disjoint branches to obtain U. For example, two remaining spends, three candidates each and M = 1 give U ≤ 9 for that branch. With T = 80 and W(C) = 8, even one such remaining branch permits a bound of 17/89, above 1/8. That bound alone cannot establish a pass or a violation. Continue or return inconclusive.

Record the cutoff, model identifier, input digest, search limit, T, U and per-cluster totals locally. Require a specified weight function and a justified bound for each observer. The repository supplies no calibrated model for this route. The default decision remains inconclusive.

### F5 — Verify and apply once (consensus)

1. **Check the witness.** Validators resolve the ledger asset and execution height under F4. For a configured exit, `approved_tree` requires the funding policy ID and a publisher signature for this height. The root string must contain exactly 64 bytes. The association proof string must be nonempty and have **exactly the same byte length** as the ordinary proof string. Section 6 records the historical replay exception and field dimensions.
2. **Verify the two spends.** Validators check the ordinary exit. For the approved path, they substitute only the root, proof, randomized key and spend signature. Reverify with sound circuits and require the same nullifier. An ordinary proof error can surface first. A failed association check returns `shielded_funding_association_invalid` before public credit or nullifier consumption.
3. **Apply atomically.** Validators require the matching pool, retained pool anchor and unused nullifier. On trial state credit the recipient through issued-asset policy, validate asset and NAV state, debit D from the pool, insert the nullifier and validate shielded state. Commit together. Public balance rises by D, pool inventory falls by D and issued supply stays constant. An `unretained_orchard_anchor`, `duplicate_nullifier` or failed credit leaves these effects unapplied.

### F6 — Admit the market, burn and release

1. **Prepare the redemption.** The wallet must bind owner, issuer, asset, bucket, D, epoch, reserve packet hash and destination reference to the intended withdrawal. Verify the Ethereum destination locally. The code checks the issuer and live NAV epoch before venue admission.
2. **Obtain a current observation.** The observer should resolve the exchange in `perpDexs` and its market in `meta.universe` and check trading status (reference 2). Sign the compact JSON array of `"postfiat.funding.venue.v1"`, genesis hash, execution height and the entire burn with `venue.signature` cleared to an empty array. Use `vault-bridge-burn-to-redeem-bundle --venue-file admission.json` for the next height. The owner authorizes the transaction separately.
3. **Verify before debit.** For the matching policy validators require `VenueAdmission` signed by the venue key at execution height, exact DEX and market strings, `available = true`, `halt_trading = false`, `dex_index > 0` and `market_index < 10000`. Require checked u32 equality `venue.asset_id = 100000 + 10000 × dex_index + market_index`. This number differs from the burn's ledger asset ID. Failure maps to `shielded_funding_venue_refused`. Validators trust the observer for index lookup and actual status. They make no live query.
4. **Queue once.** Require the matching active or impaired source bucket, source policy, applicable series, sufficient trust-line balance and outstanding supply. Reject duplicate redemption. Execution debits D, reduces outstanding supply by D, increases queued redemption by D and records the redemption. For D = 5 million atoms, 12 million outstanding and 2 million queued become 7 million each.
5. **Prove release separately.** Wait for the accepted finalized burn. Track withdrawal and burn commitments independently. The vault calls its configured `verifyAndConsume`. When using `PFTLFinalityVerifierV1`, check bounded canonical public values, accepted receipt, program and route bindings, committee progression, known prior checkpoint, fresh proof and withdrawal identifiers and SP1 verification. Its field named `arbitrumChainId` must equal the configured ID **and** `block.chainid`. Verify the actual configuration before assuming Ethereum compatibility.

The unpaused vault requires a nonzero recipient, `1 ≤ D ≤ O` within uint64 and unused withdrawal **and** burn commitments. Subtract D, consume both and transfer exactly `D × 10^9` wei. Check both the vault debit and recipient credit. A revert rolls back this transaction, including nested verifier writes. It cannot undo the earlier burn. With honest WETH and no external drains, `balanceWei ≥ O × 10^9` is preserved because each successful deposit or payout changes both sides equally.

## 4. Deliver and reconcile

### F7 — Authorize sponsored calls (CODE)

An externally owned account (EOA) on the selected execution chain may delegate to `ExitExecutorV1`. Verify the delegation separately. For `execute`, sign the EIP-712 batch in call order. Domain name `PostFiatExitExecutor`, version `1`, current chain ID, verifying account = EOA, salt = implementation address left-padded to 32 bytes. Each call binds target, uint256 value and the Keccak hash of calldata. The batch binds the hash of concatenated call hashes, uint256 nonce and uint256 deadline.

Require `block.timestamp ≤ deadline`, exact executor nonce and a 65-byte low-s signature recovering the account. The nonce increments before calls. A reverting call raises `CallFailed` and rolls back batch effects including the increment. A token returning `false` without reverting can still pass the low-level call. Inspect balances and receipts. A failed batch can leave delegation in place. Check the transaction nonce and executor nonce separately. The self-funded `executeSelf` path requires the account itself as caller.

### F8 — Select a destination and require actual credit

The following delivery examples are conditional wallet designs. They grant no permission to enter F2. For Hyperliquid, F7 applies **only on Arbitrum**, after direct Ethereum delivery. For the Lighter example it applies on Ethereum. A shared sponsor funds the public Post Fiat exit account with a common PFT allowance for reserve and burn fees. A separate common ETH allowance covers the two direct Ethereum transactions for Hyperliquid. Never fund either from the source or reimburse through a user-specific address. Common funding still reveals service membership. Include sponsor records in the operator view.

Reserve capacity before entry. For the direct transactions, require the sum of each gas limit times its maximum fee per gas to fit the allowance. For example, 200,000 gas in total at a cap of 20 gwei requires 0.004 ETH **in addition** to 0.005 ETH principal. This illustrative upper bound alone is 80% of principal. Reject if it exceeds the approved subsidy. Reserve relay fees, proof charges and venue fees separately. No upper bound on finality or credit delay is assumed.

For the core example apply the [route hardening rules](shielded-perp-venue-funding-privacy-hardening-20260905.md) with F1's selected denomination.

| Destination | Can this pfETH burn pass F6? | Wallet delivery gate |
| --- | --- | --- |
| Hyperliquid core | No native admission. DEX zero always fails, even with matching labels and a valid signature. Omitting the policy or admission also fails. | Block entry. The proposed route would unwrap at an undelegated Ethereum account, call the pinned Inbox directly, verify unaliased delivery to the same Arbitrum account, then use a bounded exact-output swap and Bridge2 native USDC deposit. Require matched credit and retain unspent ETH. |
| Lighter | No native admission or Lighter-specific configuration. The same HIP-3 arithmetic is mandatory. | Block entry. The Ethereum example would require verified asset, tick, minimum, capacity, withdrawal support and matched credit after sponsored unwrap and deposit. |
| HIP-3 builder-deployed market | Yes for this check only, with the F4 policy and F6 admission. For example, indices 1 and 3 require asset 110003. | Exclude from the core quote. Hold until a separate route verifies deployer, oracle, collateral, leverage, margin isolation, settlement and account credit. No slashing compensation is assumed. |

The code compares labels and arithmetic. An observer could sign HIP-3-shaped fields under another name and pass those checks. The wallet must reject that substitution. No admission binds the eventual use of released WETH.

Public conversion exposes order size and execution risk. Never widen slippage automatically. Per asset, reconcile opening holdings plus confirmed inflows minus outflows and fees to closing holdings, including separately identified funds in transit. Record both legs of a conversion. On return, include realized profit or loss, withdrawals and dust. Keep residual funds under user control.

### F9 — Recover by evidence (wallet policy)

The wallet must stop on conflicting results. Resume only the first unconfirmed step after reconciling earlier effects. Rebroadcast identical bytes only while valid and unconsumed.

| Last operation | Check | Safe next action |
| --- | --- | --- |
| F2 deposit | Final receipt, deposit ID, vault record and WETH delta | Wait on ambiguity. Never duplicate a pending deposit. |
| F3 claim | Claim receipt, bucket, series, trust line and hold | Resolve a hold against the original claim. It is not spendable. |
| F3 shield | Public debit, pool credit, encrypted record and commitment | Recover the opening and verify the value before counting the note. |
| F4 approval | Membership path, retained root, publisher signature and height | Preserve the opening if excluded or the publisher is unavailable. Wait for inclusion and a fresh signature. No bypass, forced inclusion or timed refund is specified. |
| F5 spend | Nullifier, pool debit and public credit | Rebuild stale witnesses only after confirming an unspent note. A confirmed spend leaves public pfETH. |
| F6 admission | Market status, observed height, debit, queue and redemption ID | If the observer is unavailable or trading halted before admission, retain public pfETH. Obtain a fresh admission after recovery. Never repeat a recorded burn. |
| F6 release | Both commitment flags, final receipt, obligation delta and both WETH balances | A failed proof leaves the original claim to resolve. A later halt cannot reverse the burn. Hold released WETH. |
| F7 batch | Delegation, both nonces, call results and token balances | Suspend further calls on disagreement. Review any surviving delegation before reuse. |
| F8 conversion or credit | Each swap leg, bridge message, fees, destination and actual venue entry | Keep partial funds in reconciliation. Escalate missing credit to the bridge or venue. Never reburn. |

## 5. Worked decisions

### Why eight addresses can fail

Eight equally weighted histories assigning a different destination each give a maximum of 1/8. Give one history double weight because of a distinctive sponsor timestamp. Its share becomes 2/9 and fails. If the other seven are known cover or have the wrong amount, one destination remains with probability one. These examples illustrate sensitivity only.

### How a stale observation fails

Assume the approved root was signed for height 70 and the ordinary proof still verifies at 71. Reusing the signature at 71 fails F5 because the message includes height. The note remains unspent by that attempt. If F5 instead succeeded at 70 and the burn admission for 71 arrives at 72, F6 rejects the observation. The note stays spent and the user still holds public pfETH. These two failures require different recovery actions.

### Amounts and replays

- **Arithmetic only, no implied route eligibility or economic recommendation.** For 0.005 ETH, D = 5,000,000 and the vault receives 5,000,000,000,000,000 wei. Starting at 12,000,000 atoms owed, O rises to 17,000,000. After mint and shielding, F5 moves 5,000,000 atoms back to a public account. Only the later proven release restores O to 12,000,000. If a bounded conversion spends 0.0048 ETH for exactly 12 USDC, 0.0002 ETH remains before separate costs. With six decimals, a receipt for 11,999,999 atoms misses a 12,000,000-atom minimum by one. Only a matching credit clears the hold.
- **Rejected spends.** Requesting 3,500,000 atoms from that note returns `asset_orchard_private_egress_amount_mismatch`. Requesting all 5,000,000 with fee 1 returns `unsupported_asset_orchard_private_egress_fee`. Reusing a consumed burn with a different withdrawal ID still fails the vault's burn check if it reaches that check. Replaying a successful executor batch at nonce 7 when the stored nonce is 8 yields `BadNonce`.

## 6. Rule → code → test

### Execution reference for F4–F6

**Historical exception to F5 and F6.** Only heights 1–2,259 of the exact `DEVNET2_GENESIS_HASH` with no funding policy keep the legacy pfETH path. The private exit must omit association and avoid the funding policy ID. The burn must omit venue admission. The chain name cannot select this exception. At 2,260 unconfigured pfETH closes. For an unmatched non-pfETH asset, a burn without venue data can pass this particular check. A private exit taking the unconfigured path also requires that genesis have no funding policy.

| Action data | Decoded dimensions or binding |
| --- | --- |
| Pool domain, anchor, nullifier, randomized verification key | 32 bytes each. The anchor identifies a tree root and the nullifier marks a spent note. |
| Asset tag, amount, fee | Two 128-bit tag limbs and two unsigned 64-bit quantities |
| Exit binding | Two 32-byte Poseidon field encodings. Bind proof system, circuit, schema, pool, note version, chain, 32-byte genesis field, protocol version, pool domain, public recipient, asset, amount, fee, policy and disclosure hash. |
| Proof and spend authorization | Proof byte cap 1,048,576. Signature 64 bytes. Verify both against the selected action and domain. |

Recompute the binding from the supplied exit fields. Changing only the recipient can produce `asset_orchard_private_egress_exit_binding_mismatch` inside the verifier. The node maps ordinary verifier errors to `asset_orchard_private_egress_bad_payload`. A policy string commits to text. It cannot attest origin.

### Observer files and signature reconstruction

Use the Rust field types in `crates/types/src/shielded_bridge_governance.rs` and `crates/types/src/transactions_mempool_receipts.rs`. Files are JSON. The signatures cover reconstructed compact JSON bytes, independent of input whitespace.

| Input | Fields in serialization order |
| --- | --- |
| `approved.json` | `height` (u64), `root_signature` (byte array), `commitments` (ordered string array). Derive the root from the membership proof. Only the F4 tuple is signed. |
| `admission.json` | `dex`, `market` (strings), `dex_index`, `market_index`, `asset_id` (u32), `halt_trading`, `available` (booleans), `signature` (byte array). |
| Burn in F6 signature | `venue` (admission with `signature=[]`), `owner`, `issuer`, `asset_id`, `bucket_id` (strings), `amount_atoms`, `epoch` (u64), `reserve_packet_hash`, `destination_ref` (strings). |

Both Ed25519 signatures are 64 raw bytes as arrays of integers 0–255. The approved root is encoded as 64 hex characters. The verifier checks the signed string before the second proof is decoded.

### Component evidence

Paths start at `crates/`. Solidity files below are under `ethereum-contracts/`. These are component checks. F1 and F8–F9 are wallet requirements. For F3–F6 the following tests isolate individual transitions.

| Rule | Implementation | Focused test and limit |
| --- | --- | --- |
| F2 | [`src/WETHBridgeVaultL1.sol`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/crates/ethereum-contracts/src/WETHBridgeVaultL1.sol) · `depositV2`, `_takeWeth` | [`test/WETHBridgeVaultL1.t.sol`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/crates/ethereum-contracts/test/WETHBridgeVaultL1.t.sol) · `testOneEthDepositStoresOneBillionPfethAtoms`, `testDepositRejectsTotalPfethSupplyOverflow` |
| F3 · mint | `execution/src/nav_vault_asset_execution.rs` · `ensure_ethereum_ingress_public_values_match`, `apply_vault_bridge_deposit_claim_with_orchard_and_holds` | `execution/src/market_nav_execution_tests.rs` · `pfeth_ethereum_ingress_selects_only_the_weth_route`, `ethereum_backed_claim_grows_cap_and_converges_across_six_replicas` |
| F3 · shield | `node/src/orchard_state_application.rs` · `apply_asset_orchard_ingress_action_to_state` | `node/src/tests/asset_orchard_issued_tests.rs` · `asset_orchard_ingress_and_disclosed_egress_round_trip_issued_asset` |
| F4 | `privacy_orchard/src/asset_orchard_action_builders.rs` · `build_asset_orchard_private_egress_action_with_cutover` and `privacy_orchard/src/verify.rs` · `verify_serialized_asset_orchard_private_egress_action_for_execution` | `privacy_orchard/src/asset_orchard_circuit_tests.rs` · `private_egress_mock_prover_binds_note_to_public_exit_instance` and `verify.rs` · `legacy_vk_ids_are_archive_only_at_the_verifier_policy_boundary` |
| F4–F5 · proof schedule | `privacy_orchard/src/verify.rs` · `validate_asset_orchard_private_egress_vk_policy` | `node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs` · `builders_batch_wrappers_and_real_proof_differential_switch_at_cutover_height` uses real proofs |
| F4–F5 · association | `execution/src/shielded_funding.rs` · `policy`, `approved_tree`, `association_message` and `node/src/orchard_policy_actions.rs` · `create_asset_orchard_private_egress_with_association` | `privacy_orchard/src/asset_orchard_circuit_tests.rs` · `shielded_funding_two_trees_bind_same_exit_and_nullifier` and `node/src/tests/asset_orchard_egress_policy_tests.rs` · `shielded_funding_authenticates_root_height_and_route`, `shielded_funding_devnet2_cutover_keeps_legacy_pfeth_exits_in_history` |
| F6 · admission | `execution/src/shielded_funding.rs` · `check_burn`, `venue_message` and `node/src/vault_bridge_workflows.rs` · `vault_bridge_burn_to_redeem_bundle_with_venue` | `signed_live_market_required_before_burn` checks signed observations, not delivery |
| F5 | `node/src/orchard_state_application.rs` · `apply_asset_orchard_private_egress_action_to_state` | `node/src/tests/asset_orchard_issued_tests.rs` · `wan_devnet_invalid_asset_orchard_swap_proof_is_rejected_and_valid_swap_still_applies` applies a private exit after the swap and asserts spent status, exact credit and unchanged supply |
| F6 · queue | `execution/src/nav_vault_asset_execution.rs` · `apply_vault_bridge_burn_to_redeem` | `execution/src/core_asset_execution_tests.rs` · `vault_bridge_stage2_redeem_settle_requires_observed_withdrawal_execution` checks the later settlement boundary |
| F6 | [`src/WETHBridgeVaultL1.sol`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/crates/ethereum-contracts/src/WETHBridgeVaultL1.sol) · `withdrawWithProof` and `src/PFTLFinalityVerifierV1.sol` · `_requireBindings` | [`test/WETHBridgeVaultL1.t.sol`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/crates/ethereum-contracts/test/WETHBridgeVaultL1.t.sol) · `testDepositReplayAndWithdrawalReplayReject` uses fixed finality. `test/PFUSDCTier4.t.sol` · `testWrongVaultAndInvalidSP1ProofFailBeforeMutation` exercises the verifier on another route |
| F7 | `src/ExitExecutorV1.sol` · `execute`, `_digest`, `_run` | `test/ExitExecutorV1.t.sol` · `test_sponsored_unwrap_and_deposit_from_zero_gas_eoa`, `test_signature_bound_to_implementation`, `test_failed_call_reverts_whole_batch_with_reason` |

F4 privacy thresholds and the F8 destination decision are wallet policy. The component tests establish no calibration or live venue access.

## Appendix: Academic Literature & Standards

1. [Penumbra Protocol Specification: Shielded Pool & Batch Swaps](https://protocol.penumbra.zone/) — Penumbra Labs (2024).
2. [Hyperliquid HIP-3: Builder-Deployed Perpetuals](https://hyperliquid.gitbook.io/hyperliquid-docs/hyperliquid-improvement-proposals-hips/hip-3-builder-deployed-perpetuals) — Hyperliquid Labs (2025). See `haltTrading` and [Asset IDs, HIP-3](https://hyperliquid.gitbook.io/hyperliquid-docs/for-developers/api/asset-ids).
3. [Privacy Pools Core Protocol (Association-Set ZK Compliance)](https://github.com/0xbow-io/privacy-pools-core) — 0xbow implementation of association sets. See [Withdraw, lines 51–73](https://github.com/0xbow-io/privacy-pools-core/blob/main/packages/circuits/circuits/withdraw.circom#L51-L73).

| Reference concept | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] A shielded pool and batch swap protect different information | Bind a note to a specific exit and evaluate timing separately | `AssetOrchardPrivateEgressAction` and `private_egress_mock_prover_binds_note_to_public_exit_instance` | No venue batch clearing or private change output here |
| [2] Market controls and asset numbering | Signed height-specific venue admission before burn | `crates/execution/src/shielded_funding.rs` · `check_burn` | No margin or eventual credit guarantee |
| [3] Membership without revealing the deposit | Two proofs bound to the same nullifier and exit | `crates/node/src/orchard_state_application.rs` · `apply_asset_orchard_private_egress_action_to_state` | Approval policy and root availability depend on the publisher |
