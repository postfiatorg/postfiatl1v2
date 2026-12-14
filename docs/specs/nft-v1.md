# Post Fiat native NFTs, escrows and offers v1

**Status** — The Wave C2 keyed-state and offer rules in §5 supersede the historical rules. Historical line references use `db159c4e1ab2c84f4ade3bad07a0671ba6effac1`. Section 11 describes the separate Task Node migration plan.

## Terminology & Activation Glossary

| Term | Meaning in this specification |
|---|---|
| Option D | A 32-byte root account written as `pf<64-hex>` in lowercase. Legacy accounts use `pf<40-hex>` derived from an ML-DSA-65 public key. |
| Root and everyday keys | The SLH-DSA-SHA2-256s root key determines the address. An appointed everyday key (initially ML-DSA-87) signs ordinary transactions. Its epoch identifies the appointment. Rotating this key preserves the address. |
| `creation_intent` | An optional `AccountIntent` containing the chain hash choice and intent ID. Validators use it to reconstruct the ID of a root-authorized escrow or offer. |
| `nft_scaling_v1` | Activates storage keyed by NFT ID, reserves serial bit 63, restricts permanently locked mints and enables issuer burn. |
| `asset_gate_v1` | Checks issued-asset eligibility and changes how the ledger refunds locked funds and prunes ineligible offers. |
| `dex_fill_budget_v1` | Counts only fills against the exchange crossing budget. Skipping an eligible maker because no whole lot fits costs no budget. |
| `escrow_security_v2` (PR #655) | New conditional escrows commit to a secret with SHA3-384. The finish deadline also applies to escrows already open at activation. |
| ZOZ | Legacy profile NFTs from `postfiatd`. The migration plan assigns them serials with bit 63 set. See [§11](#11-zoz-and-legacy-profile-nfts-on-option-d) before any source burn. |

### What settles together

Use `nft_transfer` for an unpriced transfer and `nft_offer` for an atomic native-PFT sale. Separate payment and transfer transactions can settle independently. Fungible escrow and offer operations continue to exclude NFTs.

The three families share ledger accounting. `nft_escrow_asset_execution.rs` applies NFT and escrow operations and handles issued-asset changes that can reach both escrow and offer balances, such as clawback. Offer matching runs in `fees_offer_planning.rs`. Each family has its own operations and state transitions. `crates/execution/src/nft_escrow_asset_execution.rs:2407-2478` `crates/execution/src/fees_offer_planning.rs:946-981`

**Activation.** The keyed profile below replaces the Testnet-1 trading rules at `nft_scaling_v1`. NFT escrow, operator approvals, receiver callbacks, mutable metadata and legacy burn verification remain outside this profile. Chains that have already activated scaling need a coordinated cutover and replay review before adopting these rules.

## 1. Interpretation and activation

**MUST** and **MUST NOT** apply to the named layer. A wallet check constrains that wallet. A relay requirement governs migration only.
Inline references identify the primary rule. The [source index](#appendix-source-traceability-index) groups supporting evidence by section.

Use the schedule of the chain being replayed. Let `h` be the executing block height and `a` the effective activation height. A rule with no activation remains disabled. These predicates do not establish live activation. `crates/execution/src/nft_escrow_asset_execution.rs:1078-1103`

| Rule | Effective boundary | Source |
|---|---|---|
| `nft_scaling_v1` | Use the earliest governed height. Require `a > 0` and `h >= a`. | `crates/execution/src/nft_escrow_asset_execution.rs:1511-1522` |
| `asset_gate_v1` | Use its own earliest governed height. Require `a > 0` and `h >= a`. | `crates/execution/src/nft_escrow_asset_execution.rs:1524-1535` |
| `dex_fill_budget_v1` | Take the minimum of the available genesis and compatibility heights. Require `a > 0` and `h >= a`. | `crates/execution/src/nft_escrow_asset_execution.rs:1576-1584` |
| `escrow_security_v2` | Use the explicit genesis height if present, otherwise the earliest governance amendment. Require `h >= a`. | `crates/execution/src/nft_escrow_asset_execution.rs:349-354` |
| Recipient format and rejected fees | Each has its own inclusive height. Root-profile execution also checks destinations directly. | `crates/execution/src/nft_escrow_asset_execution.rs:1452-1468` |

PR #655 (`497cdc981`) preserves historical escrow replay. `Genesis::for_new_chain` sets activation to height 1. A legacy chain with no genesis setting can schedule activation without changing its genesis hash. The amendment MUST specify a future height or fail with `invalid_escrow_security_v2_activation_height`. `crates/types/src/core_chain.rs:703-714` `crates/node/src/execution_actions.rs:4083-4121`

### Byte conventions

`H(d,b)` returns lowercase hex for SHA3-384 over the UTF-8 domain `d`, one zero byte and the raw bytes `b`, in that order. Write numbers in decimal and measure text in UTF-8 bytes. Terminate every line in a signing or ID template, including the last, with `LF` (byte `0a`). `crates/types/src/transactions_validation_helpers.rs:496-512`

Required text must be nonblank and at most 256 bytes unless a tighter bound applies. Optional text may be empty and has a field-specific bound. Both forms reject surrounding whitespace and control characters. `crates/types/src/transactions_validation_helpers.rs:12-48`

NFT, escrow and offer IDs contain 96 lowercase hex digits. Escrows and offers accept the literal `PFT` for native funds. For any other asset, the ledger resolves a 96-digit issued-asset ID against asset state. `crates/execution/src/nft_escrow_asset_execution.rs:572-586` `crates/execution/src/issued_asset_ledger_helpers.rs:1334-1367`

## 2. State and identity

| Ledger storage | Authoritative fields and meaning | Source |
|---|---|---|
| `nfts` or `nfts_by_id` | `NftDefinition` holds `nft_id`, `issuer`, `collection_id`, `serial:u64`, `owner`, `metadata_hash`, `metadata_uri`, `flags:u32`, `collection_flags:u32`, `issuer_transfer_fee:u64` and `burned:bool`. | `crates/types/src/market_nav_asset_types.rs:1805-1823` |
| `nft_collection_policies` | `NftCollectionPolicyV1` fixes issuer, collection ID, collection flags and first minted height. | `crates/types/src/account_owned_asset_types.rs:772-786` |
| `used_nft_serials` | Maps **NFT ID** to mint height or a backfilled zero. Burning retains the entry. | `crates/execution/src/nft_escrow_asset_execution.rs:131-134` |
| `escrows` | `Escrow` records `escrow_id`, owner, owner sequence, recipient, asset ID, amount, creation fee, condition, finish/cancel heights, state, creation height and optional creation intent. | `crates/types/src/market_nav_asset_types.rs:1912-1931` |
| `offers` | `Offer` records `offer_id`, owner, owner sequence, two asset IDs, original and remaining quantities on each side, creation/expiration heights, reserve paid, state and optional creation intent. | `crates/types/src/market_nav_asset_types.rs:2037-2057` |

The ledger represents a token as `NftDefinition`. Its optional `offers` vector contains pending signed prices. The node commits every offer field in insertion order and omits the empty vector from the commitment (`crates/node/src/state_commitment.rs` · `append_nft`).

### Derive an NFT ID

Substitute the values below and compute `H("postfiat.nft_id.v1", bytes)`. The issuer and collection identify the series. Transfer and burn preserve the ID. To derive the collection policy key, hash only the middle three lines under `postfiat.nft_collection_policy_key.v1`. `crates/types/src/market_nav_asset_types.rs:1881-1910` `crates/types/src/account_owned_asset_types.rs:772-778`

```text
chain_id={chain_id}
issuer={issuer}
collection_id_bytes={length}
collection_id={collection_id}
serial={serial}
```

The type fixture uses `postfiat-local`, `pfissuer000000000000000000000000000000000`, `ART-2026` (8 bytes) and serial `42`. Its expected ID is
`1eab659bd92b86f52685ef5159fcceb9e54ed3e1ccde671c95c1dc21bc55360d61db50a3b666c001f710a018d0c0df31`. This synthetic issuer exercises hashing only. It
is not an Option D address. `crates/types/src/tests.rs:370-400`

### Derive an escrow or offer ID

**Legacy and everyday signing.** Hash `chain_id={chain}\nowner={owner}\nowner_sequence={sequence}\n` with `H` under `postfiat.escrow_id.v1` or `postfiat.offer_id.v1`. Use the positive sequence of the creation transaction. `crates/types/src/market_nav_asset_types.rs:2015-2023` `crates/types/src/market_nav_asset_types.rs:2165-2173`

**Root authorization.** Hash `0x0e || domain || decoded_intent_id` with the selected chain hash and encode the result in lowercase hex. The domain is `postfiat.escrow.v2` or `postfiat.offer.v2`. The decoded intent ID is 48 bytes. Preserve `creation_intent` for validation. NFT IDs always use the formula above, regardless of signer. `crates/types/src/root_accounts/address.rs:108-147`

### Storage transition and validation

At scaling activation the node moves live vector entries into the keyed map, drops burned records and backfills missing policies and used-ID entries (tombstones) with height zero. This local storage migration also runs during active NFT execution. It returns immediately when scaling is inactive or the vector is empty. `crates/execution/src/nft_escrow_asset_execution.rs:1828-1861`

Lookup checks the map first, then the vector. Validation traverses both and recomputes IDs. It rejects duplicate IDs or `(issuer, collection_id, serial)` tuples, map key mismatches, inconsistent collection flags and malformed policy or tombstone keys. Legacy records can lack tombstones. Canonical ledger encoding sorts the legacy tokens and includes nonempty keyed maps. `crates/types/src/market_nav_asset_types.rs:4756-4814` `crates/node/src/state_commitment.rs:2484-2531`

## 3. Authorization, replay and atomic execution

### Signer matrix

The signed `source` MUST match the field below. Signer checks precede the operation's comparison against current ledger ownership.

| Transaction kind | Required source | Operation binding |
|---|---|---|
| `nft_offer` | Signed maker, counterparty or broker per §5 | `crates/execution/src/nft_offers.rs` · `apply_nft_offer` |
| `nft_mint` | `issuer` | `crates/types/src/transactions_mempool_receipts.rs:6052-6055` |
| `nft_transfer` | `from` | `crates/types/src/transactions_mempool_receipts.rs:6052-6055` |
| `nft_burn` | `owner` when issuer is empty, otherwise `issuer` | `crates/types/src/transactions_mempool_receipts.rs:6056-6063` |
| `escrow_create`, `escrow_cancel` | `owner` | `crates/types/src/transactions_mempool_receipts.rs:5723-5729` |
| `escrow_finish` | `recipient` | `crates/types/src/transactions_mempool_receipts.rs:5723-5729` |
| `offer_create`, `offer_cancel` | `owner` | `crates/types/src/transactions_mempool_receipts.rs:6348-6354` |
| `offer_prune_ineligible` | `pruner` | `crates/types/src/transactions_mempool_receipts.rs:6348-6354` |

### Account authority

**Legacy.** When genesis omits the root account hash, the signer uses ML-DSA-65 with context `postfiat-l1-v2/tx/v1`. Derive the source by appending the first 40 hex digits of `H("postfiat.address.v1", public_key)` to `pf`. `crates/crypto_provider/src/address.rs:27-34` `crates/execution/src/entrypoints.rs:306-318`

**Option D.** With `new-devnet-accounts` and a root profile, hash `"postfiat.address.v2\0" || ROOT.algorithm_id || 0x00 || root_public_key` using the genesis choice of SHA3-384 or SHA-384. The SLH-DSA-SHA2-256s public key is 64 bytes. Encode the first 32 digest bytes as lowercase hex after `pf`. The checksum belongs to the display form. `crates/types/src/root_accounts/address.rs:23-64`

**Everyday transactions** require the active scheme, bound key, matching chain hash and current nonzero appointment epoch. ML-DSA-87 applies until retirement. SLH-DSA-SHAKE-256s requires both retirement and an effective matching successor schedule. The signing context is `postfiat.account.everyday.v1/` followed by the epoch as eight big-endian bytes. These families use an empty lane suffix. `crates/execution/src/entrypoints.rs:253-292`

**Root business transactions** require the root address, bound root key, root signature and current epoch (zero if absent). The everyday key must co-approve outside recovery and must never co-approve during recovery. An incorrect epoch or mode yields `bad_key_epoch` or `bad_payment_mode`. `crates/execution/src/root_accounts.rs:406-449`

### Execution order

1. **Validate the request.** Check the envelope, operation, signer role and destination. The destination is the mint owner, transfer destination or escrow-create recipient. Admission checks format immediately. Legacy replay follows the recipient-format schedule. Root execution independently requires canonical root destinations. `crates/execution/src/recipient_format.rs:159-195`
2. **Authenticate the source.** Match chain ID, genesis hash, protocol version, namespace `postfiat.address.v1`, and transaction kind. Require the signed algorithm to match the envelope. Decode the key and signature, authenticate and require an existing source account. `crates/execution/src/entrypoints.rs:2487-2561`
3. **Select the counter.** Require exactly `counter + 1` using checked addition. Ordinary signing uses `account.sequence` and enforces any bound key. Root business uses the separate root sequence, defaulting to the epoch or zero without authority. Update only the selected counter and bind a first key where applicable. `crates/execution/src/entrypoints.rs:2144-2185`
4. **Apply atomically.** Check the minimum fee, funds and reserve. Stage the signer update and fee debit on a ledger clone, enforce spending policy, apply the operation and validate the affected family. Escrow and offer execution also validate asset state. On success, replace the live ledger and burn the full declared network fee. `crates/execution/src/entrypoints.rs:2586-2691`

An active spending guard requires root authority for discretionary everyday operations (`guard_requires_root`), with exceptions for finish and prune. The everyday meter counts the network fee plus any NFT issuer fee, native escrow lock, native offer sale amount and reserve for a posted residual. The gross limit applies per window `floor((h-1)/width)`, with default width 100. `crates/execution/src/entrypoints.rs:338-364`

Counter checks follow execution order. Transparent inputs place escrows first, then NFTs, then offers. The root profile applies a stable sort by authority phase, placing certain control edits before root business and root business before everyday transactions. `crates/node/src/execution_actions.rs:437-458` `crates/node/src/execution_actions.rs:463-488`

### Rejected transactions

**A fee debit does not establish ownership.** Failure discards staged business effects. In a certified batch, the node separately evaluates fee claims from the latest governed `rejected_tx_fee_v2_activation_height`. A successful claim burns the declared fee and consumes the sequence. The receipt still records rejection and prefixes the code with `tec_`. `crates/node/src/execution_actions.rs:1262-1312` `crates/execution/src/rejected_fee_claim.rs:180-205`

The node rechecks domain, signature, next counter, minimum fee, reserve, appointment and family restrictions. Root claims require a positive epoch. Exclusions include guard failures, retired everyday schemes, inactive root profiles and already prefixed codes. The list omits `escrow_expired`. `crates/execution/src/rejected_fee_claim.rs:26-50` `crates/execution/src/rejected_fee_claim.rs:122-166`

## 4. Fees and reserves

Native amounts are integer PFT atoms. The base fee is `max(1, ceil(W / 512)) + verification`. Measure `W` in bytes of the transaction ID preimage including signature text, even when an intent determines the actual ID. Fee addition and multiplication saturate. `crates/execution/src/fees_offer_planning.rs:336-348`

| Charge | Rule | Source |
|---|---|---|
| Verification | Ordinary ML-DSA adds zero and the successor adds 128. Root verification adds 128 plus the cost of approval (0 if absent, 128 for successor length, 1 otherwise). | `crates/types/src/root_accounts.rs:54-78` |
| NFT expansion | A mint adds 10 when its ID can be derived and is absent from storage. Transfer and burn add zero. There is no per-token owner reserve or burn rebate. | `crates/execution/src/fees_offer_planning.rs:350-381` |
| Escrow expansion | Add 10 for a new derivable escrow ID on create. Finishing and canceling add zero. | `crates/execution/src/fees_offer_planning.rs:307-334` |
| Offer expansion and crossing | Add 1 per estimated fill and 10 if a residual is projected and its sequence-based ID is absent. Estimation ignores maker eligibility and assumes zero fills plus a residual on error. | `crates/execution/src/fees_offer_planning.rs:405-460` |
| Account floor | Keep at least 10 after fee and applicable native debits. The historic fee collector address has a zero floor. Equality passes. | `crates/execution/src/issued_asset_ledger_helpers.rs:1958-1967` |
| Resting offer | Lock another 10 only for an actual residual. Return the paid reserve on fill or cancellation. | `crates/execution/src/fees_offer_planning.rs:776-796` |

The minimum network fee includes expansion charges. A resting offer also ties up a refundable reserve. When quoting available PFT, subtract the native escrow amount or the native sell amount and projected offer reserve as applicable. Issued locks draw on the issued balance. `crates/node/src/lifecycle_queries.rs:3716-3733` `crates/node/src/lifecycle_queries.rs:4031-4057`

## 5. NFT transitions

### Mint fields and policy

| Field | Acceptance rule | Source |
|---|---|---|
| `issuer`, `owner` | Both are required text. The issuer signs and must name itself as owner under scaling. The owner account must exist. | `crates/execution/src/nft_escrow_asset_execution.rs:46-66` |
| `collection_id`, `serial` | The collection ID is required text up to 64 bytes. The issuer chooses a nonzero `u64` serial without a next-serial check. | `crates/types/src/transactions_validation_helpers.rs:60-68` |
| `metadata_hash` | Supply even-length lowercase hex representing 1–64 bytes. The signed metadata profile requires exactly 48 bytes. | `crates/types/src/transactions_validation_helpers.rs:449-466` |
| `metadata_uri` | Optional text up to 256 bytes. Consensus neither fetches the URI nor checks its scheme or the envelope. | `crates/types/src/transactions_mempool_receipts.rs:5903-5919` |
| `flags` | Bit `0x01` is `TRANSFERABLE`, `0x02` is `ISSUER_BURNABLE`. Both default off. | `crates/types/src/core_chain.rs:347-349` |
| `collection_flags` | Bit `0x01` is `TRANSFER_LOCKED`, `0x02` is `BURN_LOCKED`. Default zero. Both flag words reject any other bits. | `crates/types/src/core_chain.rs:350-353` |
| `issuer_transfer_fee` | An optional `u64` sets a fixed charge per token at mint and defaults to zero. There is no percentage or sale-price input. | `crates/types/src/transactions_mempool_receipts.rs:5879-5893` |

`nft_mint` validates the definition against the genesis chain, stores the signed metadata fields, flags and fee, and sets `burned=false`. Only the collection flags bind the entire collection. Token flags and fees can differ within a collection, and no operation updates them after mint. `crates/execution/src/nft_escrow_asset_execution.rs:59-73`

- **Before scaling**, reject an existing ID, compare collection flags with the matching legacy collection and append to the vector. `crates/execution/src/nft_escrow_asset_execution.rs:136-156`
- **At and after activation**, reject serial bit 63, a used ID, an existing keyed ID or any owner other than the issuer. Match or initialize the collection policy and reserve the serial. A recipient opts into a burn-locked token by accepting a sale or making a bid. Direct gifts of burn-locked tokens fail.
- **In the WASM wallet**, the mint builder enforces the permanent-lock restriction at every height, including through the NFT quote and fields helpers. `crates/wallet_wasm/src/nft_signing.rs:948-961`

### Transfer and fixed issuer payment

Only the current owner (`from`) of a live token can transfer it. The destination `to` must be a different existing account. The token must be transferable and the collection must permit transfer, even when the issuer signs. Compute the issuer payment from the stored terms. `crates/execution/src/nft_escrow_asset_execution.rs:158-198`

```text
due = 0 if from == nft.issuer else nft.issuer_transfer_fee
from_after = from_before - signed_network_fee - due
issuer_credit = due
```

The signed fee term MUST equal `due`. A supplied issuer MUST match the stored issuer. For nonzero `due`, the signer MUST supply the issuer and execution checks funds, reserve, issuer account existence and credit overflow. The receipt identifies the payment and its recipient. The only token field that changes is `owner`, which becomes `to`. `crates/execution/src/nft_escrow_asset_execution.rs:198-273` `crates/execution/src/entrypoints.rs:2670-2685`

The charge depends on **who sends the token**. An issuer pays no issuer fee. Any other owner pays the stored amount, even on a gift or a return to the issuer. In the 7-atom fixture, the sender pays the network fee plus 7, the issuer receives exactly 7 and the recipient pays nothing. `crates/node/src/tests/asset_nft_offer_tests.rs:1964-1986`

### Burn

An empty `issuer` selects an owner burn. A nonempty `issuer` selects an issuer burn, which fails before scaling even if the issuer owns the token. Both paths require a live token, the named current owner and a clear collection burn lock. An issuer burn also requires the actual issuer and `ISSUER_BURNABLE`. `crates/execution/src/nft_escrow_asset_execution.rs:275-334`

Before scaling the legacy vector preserves a burned record. Under scaling, a successful burn removes the entire keyed token, metadata and orders. Keep `used_nft_serials` and the collection policy to prevent serial reuse and policy reset. A lookup can return absent for a burned ID. See `crates/execution/src/nft_escrow_asset_execution.rs` · `apply_nft_operation`.

### Atomic sales in keyed state

Appendix [1], [NFTokenCreateOffer fields](https://xrpl.org/docs/references/protocol/transactions/types/nftokencreateoffer#nftokencreateoffer-fields), [NFTokenCancelOffer](https://xrpl.org/docs/references/protocol/transactions/types/nftokencanceloffer) and [NFTokenAcceptOffer, Brokered vs. Direct Mode](https://xrpl.org/docs/references/protocol/transactions/types/nftokenacceptoffer#brokered-vs-direct-mode) specify the reference lifecycle. Appendix [2], [Specification, ownerOf and transferFrom](https://eips.ethereum.org/EIPS/eip-721#specification), supplies the unique-owner comparison. Post Fiat uses the following signed `nft_offer` rules.

| Action on one `nft_id` | Authorization and result |
| --- | --- |
| `Create {sell,price,expires}` | Owner asks, others bid. Require a transferable token, price above the applicable royalty and expiry 1–100,000 blocks ahead. Charge the NFT expansion fee. Use the transaction ID as order ID. Allow one order per maker and at most 64 bids. |
| `Cancel {id}` | Only the maker can remove that order. Prune expired orders at the next successful offer operation. |
| `Accept {id}` | The owner accepts a bid or another account accepts the owner's ask. Settle at the signed price. |
| `Broker {bid,ask,fee}` | A third party matches opposite sides. Require bid ≥ ask + fee. Debit the bid, credit the broker fee, pay the flat issuer fee unless the seller is issuer, and pay the remainder to the seller. |

Bids reserve no funds. Recheck spend controls, balance, account reserve and payee arithmetic at execution. A failed trade leaves ownership, orders and sale balances intact. Successful delivery clears all orders, as does a direct transfer. For an ask of 90, bid of 100, broker fee of 3 and issuer fee of 7, the seller receives 90. Network fees are separate.

See `crates/types/src/transactions_mempool_receipts.rs` · `NftOfferAction`, `crates/execution/src/nft_offers.rs` · `apply_nft_offer` and `crates/execution/src/train_a_regression_tests.rs` · `nft_offer_signed_atomic_direct_and_brokered_delivery`.

### NFT rejection codes

| Rejection | Meaning | Source |
|---|---|---|
| `missing_owner`, `bad_nft_definition`, `duplicate_nft` | Missing mint owner, invalid derived record or existing ID. | `crates/execution/src/nft_escrow_asset_execution.rs:53-93` |
| `nft_migrated_serial_reserved`, `nft_serial_already_used` | Reserved partition or permanent used-ID entry. | `crates/execution/src/nft_escrow_asset_execution.rs:74-87` |
| `nft_unsolicited_permanent_lock_forbidden`, `nft_collection_policy_mismatch` | Third-party permanent lock or changed collection flags. | `crates/execution/src/nft_escrow_asset_execution.rs:94-120` |
| `missing_recipient`, `missing_nft`, `nft_burned`, `nft_owner_mismatch` | Destination or token unavailable, or stale ownership. | `crates/execution/src/nft_escrow_asset_execution.rs:165-185` |
| `nft_not_transferable`, `nft_collection_transfer_locked` | Token permission absent or collection veto. | `crates/execution/src/nft_escrow_asset_execution.rs:186-197` |
| `nft_issuer_transfer_fee_mismatch`, `nft_issuer_mismatch`, `nft_issuer_missing` | Signed payment terms disagree with state. | `crates/execution/src/nft_escrow_asset_execution.rs:198-216` |
| `missing_issuer`, `nft_issuer_transfer_fee_overflow` | Nonzero fee cannot be credited. | `crates/execution/src/nft_escrow_asset_execution.rs:236-264` |
| `nft_issuer_burn_not_active`, `nft_collection_burn_locked`, `nft_not_issuer_burnable` | Burn gate, collection veto or missing issuer permission. | `crates/execution/src/nft_escrow_asset_execution.rs:282-334` |

## 6. Fungible escrow

### Creation and time bounds

`escrow_create` requires distinct owner and recipient addresses, a positive `amount:u64` and at least one of a nonempty condition, a nonzero `finish_after` or a nonzero `cancel_after`. Both heights are `u64` and need not be in the future. When both are set, `cancel_after` MUST exceed `finish_after`. Condition and fulfillment are optional text of at most 128 bytes each. `crates/types/src/transactions_mempool_receipts.rs:5572-5613`

Validate the digest when required, derive the ID, reject duplicates and lock the amount. For PFT, debit the owner after the fee and enforce the account floor. The new `open` record stores the signed creation fee separately from principal. State validation recomputes IDs and rejects duplicates. `crates/execution/src/nft_escrow_asset_execution.rs:356-421`

### Security v2 uses two heights

**Creation height fixes the condition format. Execution height decides expiry.** Let `c` be `created_height` and let `V(x)` mean the security activation height exists and is at most `x`. A finish must first identify an open escrow and match its owner and recipient. `crates/execution/src/nft_escrow_asset_execution.rs:423-448`

| Decision | Predicate and outcome | Source |
|---|---|---|
| Create | When `V(c)` holds, a nonempty condition must contain exactly 96 lowercase hex digits or creation fails with `bad_escrow_condition`. | `crates/execution/src/nft_escrow_asset_execution.rs:363-366` |
| Earliest finish | For nonzero `finish_after`, reject `h < finish_after` with `escrow_finish_too_early`. | `crates/execution/src/nft_escrow_asset_execution.rs:449-454` |
| Latest finish | If `V(h)` and `cancel_after != 0`, reject `h >= cancel_after` with `escrow_expired`, even for old escrows. | `crates/execution/src/nft_escrow_asset_execution.rs:455-463` |
| Empty condition | Skip fulfillment comparison. The envelope still validates any supplied text. | `crates/execution/src/nft_escrow_asset_execution.rs:464-479` |
| Legacy condition | If `V(c)` is false, fulfillment must equal the stored condition literally, even after activation. | `crates/execution/src/nft_escrow_asset_execution.rs:464-478` |
| New condition | If `V(c)` holds, require nonempty fulfillment and `H("postfiat.escrow_condition_hash.v1", fulfillment_bytes) == condition`. A mismatch yields `escrow_condition_unsatisfied`. | `crates/execution/src/nft_escrow_asset_execution.rs:464-478` |
| Owner cancel | Require a nonzero `cancel_after` and `h >= cancel_after`. No fulfillment is required. | `crates/execution/src/nft_escrow_asset_execution.rs:505-542` |

Before activation, an open escrow can still finish after `cancel_after`. Once v2 applies, a nonzero `cancel_after` is exclusive for finish and inclusive for cancel. Only cancellation can succeed at equality. Expiry never refunds funds automatically. Without a cancellation height, losing the preimage can lock funds indefinitely. `crates/execution/src/nft_escrow_asset_execution.rs:443-479` `crates/execution/src/nft_escrow_asset_execution.rs:525-561`

**Test vector.** The UTF-8 string `secret` gives the v2 condition
`f9f2c6b61478cad5e18d7b347c174fc14e79a363ac345d5b481aec26585eead9b255379948e0b2c51818bb7f00e693a7`.
Submit `secret` as fulfillment. Submitting the digest fails, as does an empty fulfillment even for the digest of empty text. `crates/execution/src/escrow_security_tests.rs:85-117`

**Checking an RPC response.** The index and RPC compute `condition_hash` by hashing the stored condition string. For v2, hash the preimage once to obtain the condition, then hash the ASCII digest again to compare with the projection. `crates/node/src/lifecycle_queries.rs:6267-6289`

### Settlement

The recipient signs finish and receives the principal before the escrow becomes `finished`. The owner signs cancel and receives the refund before it becomes `canceled`. Native credits use checked addition. Finish checks the resulting recipient reserve. Although the credit helper can ensure an account exists, the signer must already have an account and be able to pay the fee. `crates/execution/src/nft_escrow_asset_execution.rs:480-504` `crates/execution/src/nft_escrow_asset_execution.rs:543-561`

A missing ID yields `missing_escrow` and a terminal state yields `escrow_not_open`. Incorrect finish parties or cancel owner yield `escrow_party_mismatch` or `escrow_owner_mismatch` respectively. Cancel fails with `escrow_cancel_unavailable` when no height is set and `escrow_cancel_too_early` before that height. `crates/execution/src/nft_escrow_asset_execution.rs:430-448` `crates/execution/src/nft_escrow_asset_execution.rs:512-542`

## 7. Issued assets, trustlines and reserves

A trustline needs room for both the current balance and reserved capacity. For holder `a` and asset `x`, use checked addition to sum open escrow amounts involving `a` on **either** side and the matching remaining quantity of each open offer owned by `a`. Exclude the closing object when computing the post-close total. Escrow principal and the sell side of an offer count as locked supply. The buy side reserves capacity only. `crates/execution/src/issued_asset_ledger_helpers.rs:1837-1956`

| Path | Required checks and effect | Source |
|---|---|---|
| Escrow create | Require a defined asset and lines for two non-issuer holders. Check owner funds and `recipient balance + reserved + amount ≤ limit` before debiting the owner. | `crates/execution/src/nft_escrow_asset_execution.rs:566-667` |
| Escrow finish | Require a recipient line and `credited balance + other reservations ≤ limit`. Move any applicable facility inventory and credit the recipient. | `crates/execution/src/nft_escrow_asset_execution.rs:669-754` |
| Legacy escrow cancel | The owner line must allow movement and have room for the refund alongside other reservations. | `crates/execution/src/nft_escrow_asset_execution.rs:815-857` |
| Offer participation | Check each issued side, reject issuer participation and require movable lines. Check full requested receive capacity before crossing. | `crates/execution/src/fees_offer_planning.rs:735-756` |
| Offer fills | Use checked addition for native credits. Issued credits require a movable non-issuer line with room for the credit and reservations. | `crates/execution/src/issued_asset_ledger_helpers.rs:1268-1332` |
| Legacy offer refund | Require the existing issued line and sufficient limit after other reservations. This helper does not call the movement check. | `crates/execution/src/issued_asset_ledger_helpers.rs:1207-1266` |

### Who can change a trustline

A holder using `trust_set` cannot set authorization or freeze. A new explicit line requires `reserve_paid >= 10` and starts authorized only if the asset requires no authorization. Edits must preserve reserve and cover balance plus reservations. The issuer may change authorization and freeze on an existing line while preserving its limit and reserve. The asset must support freezing. `crates/execution/src/nft_escrow_asset_execution.rs:1996-2081`

### Movement and refunds

The movement check reports missing required authorization before freeze (`missing_issuer_authorization`, `frozen_trustline`). Legacy escrow checks both lines at creation and only the credited line on finish or cancel. `crates/execution/src/issued_asset_ledger_helpers.rs:1404-1418`

With `asset_gate_v1` active, escrow create and finish check both participants. Offer create checks seller and buyer roles separately, in addition to the offer line checks. The gate rejects frozen holder lines (`trustline_frozen`) and respects refusal of unsolicited assets on missing lines. Restricted assets require authorized non-issuer holders (`asset_gate_sender_ineligible` or `asset_gate_recipient_ineligible`). Neither trade nor escrow settlement qualifies as a return-only exit. `crates/execution/src/issued_asset_ledger_helpers.rs:347-475`

The gate allows cancellation to return funds to their owner even after freeze or loss of authorization. A refund can restore a missing line for an existing non-issuer account without granting authorization and raise the limit to cover balance and remaining reservations. Arithmetic checks still apply. Automatic cleanup retains lines with funds, freeze, authorization, paid reserve, reservations or a relevant pending redemption. `crates/execution/src/nft_escrow_asset_execution.rs:771-814` `crates/execution/src/issued_asset_ledger_helpers.rs:547-583`

### Issuer clawback

For assets that support clawback, `asset_clawback` can reach listed locks when the gate is active or supported owned inputs are supplied. The 64-target limit covers offers, escrows, owned inputs and the optional bridge hold together. Validate owner, open state and asset before taking funds. `crates/execution/src/nft_escrow_asset_execution.rs:2289-2352` `crates/execution/src/nft_escrow_asset_execution.rs:2353-2406`

Consume free balance first, then the selected hold, listed offers, listed escrows and finally owned inputs as needed. Cancel each affected offer or escrow, return unused value to the owner and refund any offer reserve. The operation fails if reachable value is insufficient. Voluntary escrow cancellation heights do not constrain clawback. `crates/execution/src/nft_escrow_asset_execution.rs:2407-2478` `crates/execution/src/nft_escrow_asset_execution.rs:2479-2554`

## 8. Fungible offers and automatic crossing

Read `offer_create` from the perspective of a future taker. The owner sells `taker_gets_amount` of `taker_gets_asset_id` and buys `taker_pays_amount` of `taker_pays_asset_id`. The assets must differ and both quantities must be positive `u64` values. The owner may set `expiration_height`. There is no destination, NFT ID, broker fee or `offer_accept`. `crates/types/src/transactions_mempool_receipts.rs:6214-6259`

### Matching an incoming offer

The incoming offer acts as taker against resting makers. A residual is the unfilled portion that becomes a new resting offer.

1. **Fund the order.** Reject an invalid or duplicate ID and any nonzero expiration at or before `h` (`offer_expired`). Check participation and lock the full sell amount, preserving the native floor or debiting a funded issued line. `crates/execution/src/fees_offer_planning.rs:647-665` `crates/execution/src/fees_offer_planning.rs:735-763`
2. **Rank makers.** Consider open, unexpired offers on the opposite side, including those from the same owner. Let `G,P` be the maker’s remaining gets and pays and `g,p` the incoming original gets and pays. Prices cross exactly when `P × p ≤ g × G`. Sort by ascending `P/G` using `u128` cross products. Break ties by creation height, owner sequence, offer ID and ledger index, in that order. `crates/execution/src/fees_offer_planning.rs:955-981` `crates/execution/src/fees_offer_planning.rs:1182-1200`
3. **Apply the limits.** Retain up to 128 candidates in price order. Stop when either incoming side runs out or the 64-cross budget is spent. Before `dex_fill_budget_v1`, each eligible candidate counts even if no integer lot fits. After activation only fills count. The asset gate allows up to 64 ineligible makers to be scheduled for cancellation and refund before fills. `crates/execution/src/fees_offer_planning.rs:988-1018`
4. **Compute whole lots.** Divide `(G,P)` by their greatest common divisor to get `(u,v)`. Let `r` and `s` be the taker’s remaining receive and send quantities. Set `lots = min(G / u, P / v, floor(r / u), floor(s / v))`. Skip zero lots. The maker sends `lots × u` and the taker sends `lots × v`. Use checked subtraction on both sides. `crates/execution/src/fees_offer_planning.rs:1202-1228`
5. **Settle fills.** Move applicable facility inventory, credit both parties and emit indexed `OfferFillReceipt` entries with parties, maker ID, assets, amounts, remainders and optional terminal state. When either maker side runs out, zero both, mark the offer `filled` and refund its reserve. `crates/execution/src/fees_offer_planning.rs:1107-1179`
6. **Resolve the remainder.** If both incoming remainders are positive, retain the original quantities, store the remainders and lock the reserve. Otherwise refund unused sale value. The result is `accepted` without fills, `partially_filled` with fills and a residual, or `filled` with fills and no residual. `crates/execution/src/fees_offer_planning.rs:777-838`

| Operation or invariant | Rule | Source |
|---|---|---|
| `offer_cancel` | Require the named open offer and its owner or return `missing_offer`, `offer_owner_mismatch` or `offer_not_open`. Refund the remaining sale amount and reserve, mark `canceled` and clear the reserve. Only gated cancellation explicitly zeros both quantities. | `crates/execution/src/fees_offer_planning.rs:839-882` |
| `offer_prune_ineligible` | With the asset gate active, any signing pruner may list 1–64 distinct IDs. Before refunding, check that every offer exists, is open and is expired or gate-ineligible. One eligible member rejects the entire operation with `offer_still_eligible`. The receipt names the first ID. | `crates/execution/src/fees_offer_planning.rs:883-943` |
| Stored state | Creation height must be positive and remainders cannot exceed original quantities. An open offer has two positive sides and a positive reserve. A filled offer has two zero sides. The recognized state `unfunded` implies no new transition. | `crates/types/src/market_nav_asset_types.rs:2094-2146` |
| Expiration | Zero disables it. Expired open offers cannot cross. `book_offers` filters by state and pair only, so a returned row can already be expired. | `crates/node/src/lifecycle_queries.rs:5903-5923` |

## 9. Transaction wire format and signing

**Sign canonical bytes.** JSON transports the unsigned object, which flattens operation fields under a string `operation` tag. The signed wrapper carries `unsigned`, `algorithm_id`, `public_key_hex` and `signature_hex`. JSON serialization is never the signing input. `crates/types/src/transactions_mempool_receipts.rs:6077-6096` `crates/types/src/transactions_mempool_receipts.rs:6156-6162`

Start with `postfiat.{family}_transaction.v1` and LF, substituting `nft`, `escrow` or `offer`. Write one `name=value` line per key in the order below, followed by the operation-specific lines. The `operation` value repeats the transaction kind. Omit bracketed keys when empty or zero. Lengths count text bytes except `metadata_hash_bytes`, which counts decoded bytes. `crates/types/src/transactions_mempool_receipts.rs:6136-6153`

```text
chain_id genesis_hash protocol_version address_namespace transaction_kind
signature_algorithm_id source fee sequence operation
```

| Operation | Ordered keys following `operation` | Source |
|---|---|---|
| Mint | `issuer collection_id_bytes collection_id serial owner metadata_hash_bytes metadata_hash metadata_uri_bytes metadata_uri flags [collection_flags] [issuer_transfer_fee]` | `crates/types/src/transactions_mempool_receipts.rs:5922-5948` |
| Transfer | `nft_id from to [issuer] [issuer_transfer_fee]` | `crates/types/src/transactions_mempool_receipts.rs:5976-5991` |
| Burn | `nft_id owner [issuer]` | `crates/types/src/transactions_mempool_receipts.rs:6015-6022` |
| Escrow create | `owner recipient asset_id amount condition_bytes condition finish_after cancel_after` | `crates/types/src/transactions_mempool_receipts.rs:5615-5629` |
| Finish / cancel | `escrow_id owner recipient fulfillment_bytes fulfillment` / `escrow_id owner` | `crates/types/src/transactions_mempool_receipts.rs:5660-5693` |
| Offer create | `owner taker_gets_asset_id taker_gets_amount taker_pays_asset_id taker_pays_amount expiration_height` | `crates/types/src/transactions_mempool_receipts.rs:6247-6259` |
| Cancel / prune | `offer_id owner` / `pruner offer_ids` with IDs comma-joined in supplied order | `crates/types/src/transactions_mempool_receipts.rs:6274-6277` |

### Transaction IDs and signature inputs

Define `I(b)` as the chain hash of `0x09 || "postfiat.tx-intent.v2" || BE32(len(b)) || b`. `BE32` and `BE64` encode unsigned integers in big-endian order. `crates/types/src/root_accounts/address.rs:13-21`

**Everyday.** Set `D = "postfiat.everyday.intent.v2\0" || hash_tag || BE64(epoch)`. Tags 0 and 1 select SHA3-384 and SHA-384 respectively. Append `D` to the business bytes only for a nondefault intent (default SHA3-384, epoch 1). The transaction ID always includes the leading `D`, even at the default. Encode `I(D || algorithm_id || 0x00 || signing_bytes)` as hex. `crates/types/src/root_accounts/address.rs:173-218`

**Root business.** Append `"postfiat.account.business.root.v1\0" || mode || BE64(epoch)`, then the optional approval hex text. Mode byte 2 requires approval and 3 denotes recovery. For the root ID, apply `I` to the business bytes and mode framing alone. Approval signs the business bytes followed by `"postfiat.account.business.approval.v1\0" || 0x02 || BE64(epoch)`. Its context uses the approval domain without the zero terminator. `crates/types/src/transactions_mempool_receipts.rs:5055-5082` `crates/execution/src/root_accounts.rs:406-449`

**Legacy.** Append `algorithm`, `public_key` and `signature` lines to the signing bytes using the outer algorithm and hex fields. This preimage determines the transaction weight and the legacy ID `H("postfiat.{family}_transaction.tx_id.v1", preimage)`. `crates/types/src/transactions_mempool_receipts.rs:6200-6210`

### Quote, sign, submit, confirm

1. **Quote.** Send source, operation JSON and optionally a positive sequence to `nft_fee_quote`. If omitted, the node selects the next sequence accounting for pending transactions. It normalizes transfer terms, clears the issuer when `due` is zero and iterates until the fee is sufficient. The quote reports headroom after both fees but cannot establish transferability. `crates/node/src/lifecycle_queries.rs:3829-3922`
2. **Select the signer.** Use the account profile below. Check issuer terms separately from the default network fee cap of 100,000 atoms. `crates/rpc_sdk/src/wallet_sdk.rs:6-28`
3. **Check the signed size.** The quote uses the genesis ordinary scheme and a placeholder without root business or everyday intent. A larger witness can raise the minimum fee. `crates/node/src/lifecycle_queries.rs:3868-3895`
4. **Submit.** Send signed NFT transaction JSON to `mempool_submit_signed_nft_transaction`. Admission checks domain, limits, pending ID and signer sequence conflicts, prechecks the fee and simulates execution at the next height before appending. `crates/node/src/mempool_proposals.rs:1318-1410`
5. **Confirm.** Inspect `receipts` and `account_tx` and reconcile accepted changes with `nft_info`. For escrow use `escrow_fee_quote` and `mempool_submit_signed_escrow_transaction`. For offers use `offer_fee_quote` and `mempool_submit_signed_offer_transaction`. `crates/node/src/rpc_dispatch.rs:3465-3481`

| Signing path | Inputs and checks | Source |
|---|---|---|
| Legacy WASM and SDK | `wallet_sign_nft_transaction` or `wallet_sign_nft_transaction_fields` accepts a backup and quote or explicit fields. The legacy SDK checks backup chain ID, source, positive fee and sequence. The appointed variant checks genesis and version and requires a positive epoch. Both sign and self-verify. | `crates/rpc_sdk/src/wallet_sdk.rs:47-116` `crates/rpc_sdk/src/wallet_sdk.rs:735-852` |
| Option D | `root_wallet_sign_everyday_tx` takes backup, key epoch, family `nft` and unsigned JSON. This binding selects SHA3-384. The SDK accepts an explicit chain hash, validates the prepared intent and canonical destinations, and also supports `escrow` and `offer`. The CLI exposes `postfiat-root-account sign nft`. | `crates/rpc_sdk/src/root_accounts.rs:500-580` |

### Ownership and history projections

`nft_info` returns `found` and an optional record with `burned` and decoded flags. For live ownership require `found && !burned`. List tokens by owner with `account_nfts` or by issuer and optional collection with `issuer_nfts`. Both exclude burns unless `include_burned` is set. `crates/node/src/lifecycle_queries.rs:5529-5662`

Pages sort by ascending NFT ID and include only IDs strictly greater than the 96-lowercase-hex cursor. The limit defaults to 100, caps at 500 and rejects zero. `total_count` precedes cursor filtering and `nft_count` gives page length. Follow `next_cursor` when truncated and reconcile at a consistent ledger state. `crates/node/src/lifecycle_queries.rs:5529-5662`

NFT history rows carry block height, transaction index, ID, kind, fee, sequence, NFT ID and optional acceptance/code. Mint projects issuer → owner, transfer `from` → `to` and burn owner → owner, even for issuer burn. All three show zero amount. Inspect the signed operation for burn authority. Pending and rejected rows cannot establish title. `crates/node/src/block_finality.rs:2512-2594`

Escrow finish also projects zero amount, with the recipient as signer. Read principal from `escrow_info` and fills from offer receipts. `crates/node/src/block_finality.rs:2423-2444` `crates/types/src/transactions_mempool_receipts.rs:6989-7002`

## 10. NFT protobuf and signed metadata

`postfiat.nft.v1` defines content and provenance. The signed operation in §9 remains the transaction payload. The Python package carries the same proto3 schema. `proto/postfiat/nft/v1/metadata.proto:1-16`

### Field register

Read each entry as `tag field:type`. An omitted type means string. `B` denotes bytes, `U` uint32, `L` uint64, `C` the imported `IpfsCidRef` and `[]` a repeated field. Other names refer to declared messages or enums. The register describes protobuf fields independently of the wallet’s JSON hex encoding.

| Message | Fields in tag order | Declaration |
|---|---|---|
| `IpfsCidRef` | `1 cid_bin:B` `2 byte_length:L` `3 multibase_cid` | `proto/postfiat/message/v1/message.proto:130-137` |
| `ContentHash` | `1 uri` `2 algorithm:HashAlgorithm` `3 digest:B` `4 byte_length:L` | `proto/postfiat/nft/v1/metadata.proto:48-54` |
| `MediaAttachment` | `1 uri` `2 cid:C` `3 mime_type` `4 role:MediaRole` `5 width:U` `6 height:U` `7 byte_length:L` `8 sha3_384_digest:B` `9 encrypted:bool` | `proto/postfiat/nft/v1/metadata.proto:56-70` |
| `Attribute` | `1 trait_type` `2 value` `3 display_type` | `proto/postfiat/nft/v1/metadata.proto:72-77` |
| `CollectionRef` | `1 collection_id` `2 issuer_account` `3 name` `4 description` `5 external_url` | `proto/postfiat/nft/v1/metadata.proto:79-89` |
| `OriginProvenance` | `1 source_chain` `2 nftoken_id` `3 original_issuer` `4 original_owner` `5 original_uri` `6 mint_tx` `7 mint_ledger_index:L` `8 retirement_mode:RetirementMode` `9 burn_tx` `10 burn_ledger_index:L` `11 claim_cid:C` `12 claim_hash:B` `13 burn_proof_bundle_cid:C` `14 migrated_serial:L` | `proto/postfiat/nft/v1/metadata.proto:91-121` |
| `NftMetadata` | `1 schema_version:U` `2 name` `3 description` `4 image` `5 image_cid:C` `6 media:MediaAttachment[]` `7 attributes:Attribute[]` `8 collection:CollectionRef` `9 content_hashes:ContentHash[]` `10 prompt_digest:B` `11 license` `12 external_url` `13 origin:OriginProvenance` `14 extensions:map<string,string>` | `proto/postfiat/nft/v1/metadata.proto:132-153` |
| `MigrationClaim` | `1 schema_version:U` `2 target_chain_id` `3 source_chain` `4 nftoken_id` `5 old_owner` `6 new_owner_account` `7 target_collection_id` `8 migration_issuer_account` `9 migrated_serial:L` `10 retirement_mode:RetirementMode` `11 cutoff_ledger_index:L` `12 claimed_at_unix_ms:L` `13 allowlist_cid:C` | `proto/postfiat/nft/v1/metadata.proto:155-178` |
| `PinOnlyProvenance` | `1 schema_version:U` `2 target_chain_id` `3 claimant_account` `4 origin:OriginProvenance` `5 old_wallet_signature_hex` `6 recorded_at_unix_ms:L` | `proto/postfiat/nft/v1/metadata.proto:180-190` |
| `MessageHeader` | `1 protocol_version:U` `2 chain_id` `3 schema_name` `4 schema_id:U` `5 kind:ContentKind` `6 visibility:Visibility` `7 body_encoding:BodyEncoding` `8 cipher_suite:CipherSuite` `9 sender_account` `10 created_at_unix_ms:L` `11 task_id` `12 thread_id` `13 context_id` `14 reply_to_cid:C` `15 payment_ref:FastPayPaymentRef` `16 x402_receipt:X402PaymentResponse` `17 sender_key_epoch:L` | `proto/postfiat/message/v1/message.proto:311-335` |
| `Envelope` | `1 version:U` `2 header_bytes:B` `3 encryption_header_bytes:B` `4 body_bytes:B` `5 signature_algorithm:SignatureAlgorithm` `6 sender_pubkey:B` `7 signature:B` | `proto/postfiat/message/v1/message.proto:337-358` |

Each NFT enum reserves `UNSPECIFIED=0`. `RetirementMode` assigns 1 to burn-first and 2 to pin-only. `HashAlgorithm` assigns 1 to SHA3-384 and 2 to SHA2-256. `MediaRole` assigns 1–6 to primary image, thumbnail, animation, audio, document and encrypted prompt, in order. `proto/postfiat/nft/v1/metadata.proto:18-46`

### WASM encoding rules

The encoder omits zero varints, false and empty byte or string values. It preserves repeated order and writes extension entries in UTF-8 key order (key 1, value 2). Metadata requires version 1 and a nonblank name. `crates/wallet_wasm/src/nft_signing.rs:78-114` `crates/wallet_wasm/src/nft_signing.rs:538-580`

Binary CIDs must be 36 bytes, supplied media and prompt digests 48 bytes and an origin claim hash 32 bytes. The `ContentHash` encoder decodes hex without enforcing an algorithm-specific length. Claim encoding requires nonempty fields 2–8, computes or checks the migrated serial and accepts only retirement modes 1 and 2. `crates/wallet_wasm/src/nft_signing.rs:603-652`

### Raw envelope binding

The legacy helpers emit public `pf.nft.metadata.v1` (400) or `pf.nft.claim.v1` (401). They encode header tags 1–10 with kind 13, protocol/version 1, public visibility 1, protobuf 1 and cipher suite NONE (1). To construct the signature preimage, use an empty public encryption header and define `frame(x) = BE32(len(x)) || x`. `crates/wallet_wasm/src/nft_signing.rs:229-301`

```text
"postfiat-l1-v2/message-envelope/v1" || 0x00 || BE32(1)
|| frame(header_bytes) || frame(encryption_header_bytes) || frame(body_bytes)
```

**Legacy signatures.** The helpers sign and self-verify with ML-DSA-65 (algorithm 1) using the envelope domain as context. Check the supplied collection issuer or the claim’s target chain and new owner against the backup. Limit signed envelopes to 1 MiB. `crates/wallet_wasm/src/nft_signing.rs:703-750` `crates/wallet_wasm/src/nft_signing.rs:768-816`

**Option D signatures.** `root_wallet_sign_envelope_mldsa87` uses algorithm 2, the same preimage and an **empty** signature context. The helper requires a positive signing epoch, a canonical sender and a matching header epoch if nonzero. Although the helper tolerates zero, the Option D schema requires tag 17 ≥ 1. The verifier must bind the signer to the appointed key. Self-verification alone cannot establish appointment. `crates/wallet_wasm/src/root_account_signing.rs:1004-1108` `proto/postfiat/message/v1/message.proto:332-358`

**Content identifiers and hashes.** Compute CID bytes as `01 55 12 20 || SHA-256(raw_envelope)`. Append their unpadded lowercase base32 encoding to `ipfs://b`. Set `metadata_hash` to lowercase hex SHA3-384 of the entire signed metadata envelope. The burn memo uses SHA-256 of the signed claim envelope. Neither digest uses `H`. `crates/wallet_wasm/src/nft_signing.rs:169-210` `proto/postfiat/nft/v1/metadata.proto:125-131`

**Verification.** Use the original bytes. The legacy verifier checks size, optional expected digest, version, empty encryption header, algorithm 1, derived sender, signature, schema name, public visibility and header sender. Callers must compare the returned CID to the expected CID and inspect chain, body, collection and media. This verifier cannot validate algorithm 2. `crates/wallet_wasm/src/nft_signing.rs:836-942`

## 11. ZOZ and legacy profile NFTs on Option D

> **Check the target activation schedule before any irreversible burn.** ZOZ serials set bit 63. At and after `nft_scaling_v1` activation, ordinary `nft_mint` rejects them with `nft_migrated_serial_reserved`. If scaling will apply at mint, stop before burning. Neither a signed claim nor an owner map overrides this check, and the NFT enum has no import operation. `crates/execution/src/nft_escrow_asset_execution.rs:74-81` `crates/types/src/transactions_mempool_receipts.rs:6024-6033`

The regression fixture accepts a high-bit serial before activation and rejects it at the activation height. A successful pre-activation test therefore gives no assurance that the target mint can settle. `crates/execution/src/train_a_regression_tests.rs:2074-2123`

### Inventory at the 2026-12-09 audit

The migration plan and handoff report Task Node #513, a 195-item dry run and outstanding owner signatures. The counts and relay procedures below describe that audit. They establish neither current relay behavior nor live completion. `docs/specs/devnet-tasknode-and-zoz-migration-plan.md:3-5`

| Legacy owner prefix | Minted on devnet-2 | Pending burned claim | Live on `postfiatd` |
|---|---:|---:|---:|
| `rsS2Y6` | 111 | 1 | 2 |
| `rBTYXw` | 75 | 0 | 2 |
| `rPo8Gk` | 7 | 0 | 14 |
| `rKF7zT` | 1 | 0 | 182 |
| **Total** | **194** | **1** | **200** |

At ledger 8,738,930 the four accounts had 400 historical mints and 200 burns. Five burns fell outside the relay, leaving **195 owed**. All 195 have claim references, but only 194 have complete prior mint and validated burn fields. The historical burns at ledgers 8,479,845–8,508,113 predate the cited node’s retention floor. A missing historical transaction cannot prove retirement. `docs/specs/devnet-tasknode-and-zoz-migration-plan.md:29-49`

### Carry-over of retired tokens

1. **Bind the four destinations.** For `postfiat-testnet-1`, the relay’s `pf.nft.owner_map.v1` maps each XRPL-derived `postfiatd` account `oldOwner` (`r…`) to `devnet2Owner` (`pf<40-hex>`) and `testnet1Owner` (`pf<64-hex>`). The NFT protobuf schema has no such message. Require `oldOwnerProof` (secp256k1/Ed25519 or the documented devnet-2 ML-DSA-65 alternative) and `testnet1EverydayProof` against the appointed ML-DSA-87 key at epoch ≥ 1. Address padding cannot establish control. `docs/specs/devnet-tasknode-and-zoz-migration-plan.md:55-79`
2. **Carry each retired item once.** Use the prior relay ledger and pinned claims and metadata. Never burn again. For the pending `claim_signed_and_pinned` item `000900001AC6A764943186E674E435913720328C4F621CF56731347600085FDB`, verify the pinned claim, confirm absence from the old inventory and recover the profile metadata. Keep this evidence separate from the 194 validated burn records. `docs/specs/devnet-tasknode-and-zoz-migration-plan.md:81-86`
3. **Derive the serial.** Hash the concatenation of `"postfiat.nft.migrated_serial.v1\0"`, `"postfiat-legacy-xrpl"`, one zero byte and the ASCII-uppercase NFTokenID text using SHA3-384. Read the first eight bytes as a big-endian integer and set bit 63. The pending ID yields `10324154210382092850`. `crates/wallet_wasm/src/nft_signing.rs:212-225`
4. **Recompute the NFT ID** using §2 with the target chain, new Option D issuer and `TASKNODE-PROFILE-V1`. Preserve origin, claim, burn evidence and image digest. Include available `prior_chain_id`, `prior_nft_id`, `prior_mint_tx_hash` and `prior_owner_devnet2` in extensions. `docs/specs/devnet-tasknode-and-zoz-migration-plan.md:80-86`
5. **Settle only if the target rules permit the serial.** The plan calls for re-signed pinned metadata, `flags=1`, `collection_flags=0`, `issuer_transfer_fee=0` and a separate `relay-ledger-testnet-1.json`. The issuer’s appointed key signs the quoted mint. After submission, reconcile receipts and `nft_info` across validators. `docs/specs/devnet-tasknode-and-zoz-migration-plan.md:81-86` `docs/specs/devnet-tasknode-and-zoz-migration-plan.md:98-99`

### Opt-in migration of live tokens

The plan allows a bounded opt-in window (`NFT_MIGRATION_OPEN=true`) for the **200 live tokens** and calls for permanent closure afterward. Its exit criterion is confirmation of owed and elected migrations across six validators. The handoff leaves execution pending. `docs/specs/devnet-tasknode-and-zoz-migration-plan.md:245-248`

- **Burn-first.** Check that the mint ledger precedes the signed allowlist cutoff. Persist and pin an ML-DSA-87 claim before the source burn, bind its hash in the burn memo and verify that the burn account is the old owner. Require validated retirement before target mint. `proto/postfiat/nft/v1/metadata.proto:99-118` `proto/postfiat/nft/v1/metadata.proto:155-187`
- **Pin-only.** Record provenance with `pf.nft.provenance.v1` without creating a live migrated token. `proto/postfiat/nft/v1/metadata.proto:155-187`

## 12. Standards comparison and design trade-offs

Post Fiat represents NFTs as protocol-native ledger objects. The account profile determines post-quantum signing authority. Legacy accounts use ML-DSA-65 and Option D initially uses appointed ML-DSA-87 keys (§3). The comparisons below describe how to interpret those objects across systems.

### XRPL XLS-20

[XRPL native NFTs](https://xrpl.org/docs/concepts/tokens/nfts) and Post Fiat both record ownership on the ledger. Translate each permission individually. Copying the integer flag word changes its meaning.

| XRPL behavior | Post Fiat v1 boundary and consequence |
|---|---|
| [NFTokenMint](https://xrpl.org/docs/references/protocol/transactions/types/nftokenmint), authorized minter, 32-bit `NFTokenTaxon` and issuer sequence | Only the issuer signs mint. An issuer-scoped text collection and explicit serial permit deterministic ID calculation. No `AuthorizedMinter` grant. `crates/types/src/transactions_mempool_receipts.rs:6052-6064` |
| [NFToken flags](https://xrpl.org/docs/references/protocol/data-types/nftoken) and [NFTokenBurn](https://xrpl.org/docs/references/protocol/transactions/types/nftokenburn) | XRPL calls the ledger bits `flagBurnable` (1), `flagOnlyXRP` (2), `flagTransferable` (8), `flagMutable` (16). The labels `lsfBurnable`, `lsfOnlyXRP`, `lsfTransferable` and `lsfMutable` are not Post Fiat constants. Post Fiat bit 1 enables transfer, 2 permits gated issuer burn. A collection can veto even owner burn. There is no issuer transfer exception, XRP-only sale mode or mutable URI. `crates/types/src/core_chain.rs:347-353` |
| URI and `TransferFee` | Both cap URI at 256 bytes. XRPL supports mutable tokens and secondary-sale fees in 1/100,000 units up to 50%. Post Fiat stores a fixed URI and digest plus an absolute fee. This needs no price oracle and charges gifts too. `crates/execution/src/nft_escrow_asset_execution.rs:198-273` |
| [NFTokenPage](https://xrpl.org/docs/references/protocol/ledger-data/ledger-entry-types/nftokenpage) packs up to 32 tokens and affects owner reserve per page | Keyed tokens and used IDs avoid page splits. Mint expansion is charged once, with no page reserve release on burn. `crates/execution/src/fees_offer_planning.rs:350-381` |
| [NFTokenCreateOffer](https://xrpl.org/docs/references/protocol/transactions/types/nftokencreateoffer) supports bids, asks, restricted destination, Ripple-epoch expiration and a zero-XRP gift ask | Native offers use positive PFT atom prices and block expiry. There is no restricted buyer field. |
| [NFTokenCancelOffer](https://xrpl.org/docs/references/protocol/transactions/types/nftokencanceloffer) and [NFTokenAcceptOffer](https://xrpl.org/docs/references/protocol/transactions/types/nftokenacceptoffer), direct acceptance or broker matching bid and ask for a spread | Maker cancellation, direct acceptance and broker matching use the signed action in §5. |
| [XRPL EscrowCreate](https://xrpl.org/docs/references/protocol/transactions/types/escrowcreate) uses ledger time and PREIMAGE-SHA-256 Crypto-Conditions, a separate payment facility | Post Fiat v2 uses a domain-separated SHA3-384 text commitment and block heights. A height gives deterministic replay but no fixed elapsed-time guarantee. Neither object is an NFT sale instruction. `crates/execution/src/nft_escrow_asset_execution.rs:449-479` |

### EIP-721

[ERC-721](https://eips.ethereum.org/EIPS/eip-721) specifies an Ethereum contract interface including ERC-165. Post Fiat offers some equivalent ownership properties but does **not** implement ERC-721. Native transfers have no receiver callback for reentrancy and no standing NFT approval that a phishing transaction could obtain to drain a collection.

| ERC-721 surface | Native mapping and limitation |
|---|---|
| Unique `uint256 tokenId` per contract, `ownerOf` | A 384-bit chain-bound ID has one owner field. Require `found && !burned` before returning ownership. Do not truncate IDs or treat the retained burn owner as current. `crates/node/src/lifecycle_queries.rs:5529-5544` |
| Zero address and `balanceOf` | Mint and transfer require existing accounts. No Ethereum zero-address sentinel or explicit all-zero root digest exclusion exists in the canonical syntax. Use live `account_nfts.total_count`. This query validates text and does not reproduce Ethereum reverts. `crates/node/src/lifecycle_queries.rs:5571-5609` |
| `transferFrom`, `approve`, `getApproved`, `setApprovalForAll`, `isApprovedForAll` | Only the current owner authorizes transfer. There is no token delegate or standing NFT operator permission to phish. Account-level key compromise and deceptive individual signatures remain risks. `crates/execution/src/nft_escrow_asset_execution.rs:171-197` |
| `safeTransferFrom` and `onERC721Received` | The protocol invokes no EVM contract, so a receiver cannot reenter the transfer path. The trade-off is no receiver acknowledgment or check that the holder can later move the asset. `crates/execution/src/nft_escrow_asset_execution.rs:158-273` |
| Optional metadata and enumeration | `metadata_uri` and digest support a `tokenURI`-like read. Neither JSON metadata nor `name`/`symbol` methods are mandatory. Clients can enumerate by owner or issuer using cursors. No contract `totalSupply`, `tokenByIndex` or `tokenOfOwnerByIndex` interface. `crates/node/src/lifecycle_queries.rs:5571-5662` |
| `Transfer`, `Approval`, `ApprovalForAll` | Accepted receipts and indexed transaction rows trace mint, transfer and burn. No EVM logs, zero-address event convention or approval lifecycle. A fixed issuer payment and hash-locked fungible escrow are Post Fiat features outside the ERC-721 core. `crates/node/src/block_finality.rs:2512-2594` |

## 13. Security and threat model

| Threat | Required interpretation or client action | Evidence |
|---|---|---|
| Replay or stale quote | Recheck domain, current appointment and counter. Handle `wrong_chain`, `wrong_genesis`, `bad_signature`, `bad_sequence`, `fee_too_low` and `below_account_reserve` before relying on a receipt. | `crates/execution/src/entrypoints.rs:2465-2621` |
| Counterfeit collection or substituted media | Display issuer with collection ID. Compare the signed raw envelope, CID and each asset digest. A valid mint alone cannot authenticate downloaded media or ensure availability. | `crates/wallet_wasm/src/nft_signing.rs:842-895` |
| Lost or exposed fulfillment | Use unpredictable text and a cancellation height. Legacy conditions disclose the match value. V2 finish reveals the preimage in signed fields and still requires the recipient's signature. | `crates/execution/src/nft_escrow_asset_execution.rs:455-479` |
| Stale book or revoked asset rights | Recheck expiry, eligibility and receipt fills. An open row does not guarantee execution. A permitted clawback can terminate a lock. | `crates/execution/src/fees_offer_planning.rs:508-553` |
| Double migration or wrong destination | Check both owner proofs and prior evidence, preserve the old ledger and reconcile target IDs. A deterministic serial alone proves neither title nor retirement. | `docs/specs/devnet-tasknode-and-zoz-migration-plan.md:77-86` |

### Test coverage at the pinned revision

These fixtures describe expected behavior at the pinned revision. Deployment and live migration require separate evidence.

| Fixture | Assertions to reproduce | Source |
|---|---|---|
| Mint and transfer | Check owner and issuer queries, rejection of a non-owner at admission, fee normalization, the exact 7-atom credit and updated owner lists. | `crates/node/src/tests/asset_nft_offer_tests.rs:1964-2004` |
| Burn and collection locks | Check legacy burned filtering and replay, plus keyed deletion and serial retention. A transfer lock blocks both quote and admission. | `crates/node/src/tests/asset_nft_offer_tests.rs:2088-2165` |
| Issued escrow | Open with 35. Finish leaves balances of 55 and 35 on a supply of 90. Check four-block replay and finality. | `crates/node/src/tests/asset_nft_offer_tests.rs:691-729` |
| Two-leg template | Both fungible escrows reach `finished`, each with its own finish receipt. | `crates/node/src/tests/asset_nft_offer_tests.rs:1089-1139` |
| Offer cancel and cross | Cancellation clears the reserve on a resting 60/30 offer. The crossing fixture checks one estimated cross, no taker reserve, a filled maker and 60/40 conservation. | `crates/node/src/tests/asset_nft_offer_tests.rs:3091-3129` |
| Mixed admission | A transfer that would run before its required asset sequence fails `bad_sequence` and leaves the pool unchanged. | `crates/node/src/tests/asset_nft_offer_tests.rs:3232-3260` |
| NFT rejection paths | Replay, post-burn transfer, fee mismatch, policy conflict, duplicate and nontransferable token. | `crates/execution/src/core_asset_execution_tests.rs:2265-2304` |
| Scaling | Backfill, issuer burn, tombstone, lock guard, reserved bit and error ordering. | `crates/execution/src/train_a_regression_tests.rs:2074-2184` |
| Escrow security | Digest shape, wrong/empty fulfillment, expiry equality, legacy replay and activation across open locks. | `crates/execution/src/escrow_security_tests.rs:85-174` |
| DEX and custody | Integer skips, fill cap, residual, capacity and reserve rejection, prune and bounded clawback. | `crates/execution/src/fee_replay_execution_tests.rs:541-569` |
| Native reserve boundaries | For both native locks, a balance at the floor succeeds and one atom below fails. | `crates/node/src/tests/escrow_offer_quote_native_lock.rs:197-259` |
| Escrow cancellation | Replay, early finish, bad fulfillment, closed state and early cancellation. | `crates/execution/src/bridge_governance_execution_tests.rs:1731-1884` |
| Signing | Canonical mint bytes, legacy tamper checks, wallet lock guard, ordinary lifecycle and generic Option D envelope checks. | `crates/wallet_wasm/src/w3_signing_tests.rs:489-678` |

## 14. Ownership and settlement decisions at `db159c4e1`

Read a token as a tuple of identity, live status, current authority and cost
of disposal. A listing alone proves none of these at settlement height.

| Decision | Code path in `crates/execution/src/nft_escrow_asset_execution.rs` | Consequence |
| --- | --- | --- |
| Can a third party mint to this holder? | Keyed mint checks issuer equality. | Reject third-party minting. |
| Who pays to move it? | `nft_transfer_issuer_fee_terms` (1–31) waives the fee for a transfer **from** the issuer. The transfer branch (158–272) checks flags, declared terms, available balance and reserve before assigning ownership. | Returning it **to** the issuer has no corresponding waiver. The fee is an absolute amount, even on a gift. |
| Who owns a burned ID? | Keyed burn deletes the record. | No live owner. The serial remains unavailable. |
| Can a buyer condition payment on receipt? | `apply_nft_offer` settles on the same trial ledger. | Acceptance and broker settlement transfer ownership and pay atomically. |

`crates/node/src/tests/asset_nft_offer_tests.rs` exercises the fee path in
`nft_fee_quote_mempool_batch_replay_and_account_tx_flow` and flags in
`nft_collection_policy_flags_flow_through_rpc_account_tx_and_mempool`.
Recipient consent, an affordable refusal path, state rent and a jointly
authorized price-and-token exchange remain separate design decisions.
An evolving deed also needs a separately authenticated revision history.
Changing a URI target cannot update the committed digest.

## Appendix: Source Traceability Index

All paths are relative to the repository root at `db159c4e1`. Read each file with the inclusive line ranges beside it. The index supplements the inline citations and lists repeated ranges once per section.

| Section | Source file | Additional lines |
|---|---|---|
| [Overview](#terminology-activation-glossary) | `crates/crypto_provider/src/address.rs` | 27-34 |
| Overview | `crates/execution/src/fees_offer_planning.rs` | 631-647 |
| Overview | `crates/execution/src/nft_escrow_asset_execution.rs` | 34-44, 342-354, 2479-2488 |
| Overview | `crates/execution/src/nft_escrow_asset_state.rs` | 1-4 |
| Overview | `crates/types/src/root_accounts.rs` | 10-18 |
| Overview | `crates/types/src/root_accounts/address.rs` | 44-64, 108-147 |
| Overview | `crates/types/src/transactions_mempool_receipts.rs` | 5572-5613, 6214-6245, 6320-6329 |
| Overview | `crates/wallet_wasm/src/nft_signing.rs` | 212-225 |
| Overview | `docs/specs/devnet-tasknode-and-zoz-migration-plan.md` | 3-5 |
| [§1 Activation](#1-interpretation-and-activation) | `crates/execution/src/entrypoints.rs` | 2228-2234, 2479-2485 |
| §1 | `crates/execution/src/fees_offer_planning.rs` | 988-1001 |
| §1 | `crates/execution/src/nft_escrow_asset_state.rs` | 1-4 |
| §1 | `crates/node/src/execution_actions.rs` | 946-951, 977-979 |
| §1 | `crates/node/src/tests/governance_bft_quorum.rs` | 166-213 |
| §1 | `crates/types/src/core_chain.rs` | 128-131, 175-182, 287, 331-333, 551-558 |
| §1 | `crates/types/src/market_nav_asset_types.rs` | 1893-1910 |
| §1 | `crates/types/src/shielded_bridge_governance.rs` | 2054-2057, 2059-2062, 2125-2127 |
| §1 | `crates/types/src/transactions_mempool_receipts.rs` | 5922-5948 |
| §1 | `crates/types/src/transactions_validation_helpers.rs` | 60-84, 422-431 |
| [§2 Identity](#2-state-and-identity) | `crates/execution/src/fees_offer_planning.rs` | 653-663 |
| §2 | `crates/execution/src/nft_escrow_asset_execution.rs` | 41-44, 59-73, 106-130, 266-273, 335-337, 367-377, 401-417, 1855-1859 |
| §2 | `crates/node/src/execution_actions.rs` | 333-336, 1159-1164 |
| §2 | `crates/node/src/state_commitment.rs` | 1917-1922 |
| §2 | `crates/types/src/core_chain.rs` | 99-102, 328-329 |
| §2 | `crates/types/src/market_nav_asset_types.rs` | 2002-2012, 2072-2091, 2148-2158, 3823-3827, 3930-3938, 4240-4255 |
| §2 | `crates/types/src/root_accounts/address.rs` | 13-41, 44-54 |
| §2 | `crates/types/src/transactions_mempool_receipts.rs` | 5836-5843, 6320-6329, 6463-6470 |
| [§3 Authorization](#3-authorization-replay-and-atomic-execution) | `crates/crypto_provider/src/lib.rs` | 28, 241-256 |
| §3 | `crates/execution/src/entrypoints.rs` | 177-183, 206-225, 293-305, 2221-2234, 2236-2310, 2312-2333, 2335-2436, 2383-2390, 2472-2485, 2563-2584, 2634-2643, 2752-2826, 2828-2849, 2851-2975, 2902-2912, 2932-2940 |
| §3 | `crates/execution/src/recipient_format.rs` | 1-10, 72-137 |
| §3 | `crates/execution/src/rejected_fee_claim.rs` | 101-109, 220-251, 448-479, 509-540, 569-598 |
| §3 | `crates/execution/src/root_accounts.rs` | 9-31 |
| §3 | `crates/node/src/execution_actions.rs` | 187-222, 901-907 |
| §3 | `crates/types/src/account_owned_asset_types.rs` | 41-44, 473-476 |
| §3 | `crates/types/src/core_chain.rs` | 13, 780-788, 780-796 |
| §3 | `crates/types/src/market_nav_asset_types.rs` | 3966-3987, 3983-3987 |
| §3 | `crates/types/src/root_accounts.rs` | 10-18, 10-33, 113-131 |
| §3 | `crates/types/src/root_accounts/address.rs` | 6-12, 83-105 |
| §3 | `crates/types/src/shielded_bridge_governance.rs` | 2039-2042 |
| §3 | `crates/types/src/transactions_mempool_receipts.rs` | 5055-5093, 5879-5893, 5952-5974, 5995-6013, 6280-6308, 6940 |
| [§4 Fees](#4-fees-and-reserves) | `crates/execution/src/entrypoints.rs` | 138-154, 142-154, 146-151 |
| §4 | `crates/execution/src/fees_offer_planning.rs` | 1-3, 5-11, 293-305, 340-347, 383-395, 862-876, 1143-1155 |
| §4 | `crates/execution/src/issued_asset_ledger_helpers.rs` | 1108-1149, 1151-1204 |
| §4 | `crates/execution/src/nft_escrow_asset_execution.rs` | 131-156, 335-337, 379-400 |
| §4 | `crates/types/src/core_chain.rs` | 283 |
| §4 | `crates/types/src/transactions_mempool_receipts.rs` | 6200-6210 |
| [§5 NFTs](#5-nft-transitions) | `crates/execution/src/entrypoints.rs` | 2623-2633 |
| §5 | `crates/execution/src/nft_escrow_asset_execution.rs` | 1-32, 26-31, 68-73, 74-155, 82-93, 106-155, 136-141, 142-154, 171-185, 290-320 |
| §5 | `crates/node/src/tests/asset_nft_offer_tests.rs` | 1916-1929 |
| §5 | `crates/types/src/core_chain.rs` | 344-346, 345, 346 |
| §5 | `crates/types/src/market_nav_asset_types.rs` | 1813-1822, 1834-1851, 1862-1866, 1872-1878, 1893-1909 |
| §5 | `crates/types/src/transactions_mempool_receipts.rs` | 5895-5903, 5952-5960, 5962-5974, 5995-6022, 6024-6033, 6052-6055, 6052-6064 |
| §5 | `crates/types/src/transactions_validation_helpers.rs` | 32-48 |
| §5 | `crates/wallet_wasm/src/nft_signing.rs` | 1020-1049 |
| §5 | `proto/postfiat/nft/v1/metadata.proto` | 125-131 |
| [§6 Escrow](#6-fungible-escrow) | `crates/execution/src/entrypoints.rs` | 2308-2315, 2352-2382 |
| §6 | `crates/execution/src/escrow_security_tests.rs` | 119-174 |
| §6 | `crates/execution/src/nft_escrow_asset_execution.rs` | 349-354 |
| §6 | `crates/node/src/block_finality.rs` | 2391-2420 |
| §6 | `crates/types/src/core_chain.rs` | 100, 128-129, 274-275 |
| §6 | `crates/types/src/market_nav_asset_types.rs` | 1948-2012, 2025-2027, 2029-2035, 4398-4428, 4745-4754 |
| §6 | `crates/types/src/transactions_mempool_receipts.rs` | 5632-5658, 5640-5658, 5674-5692 |
| §6 | `crates/types/src/transactions_validation_helpers.rs` | 496-512 |
| [§7 Trustlines](#7-issued-assets-trustlines-and-reserves) | `crates/execution/src/entrypoints.rs` | 144-146 |
| §7 | `crates/execution/src/fees_offer_planning.rs` | 555-628, 665-747 |
| §7 | `crates/execution/src/issued_asset_ledger_helpers.rs` | 285-302, 313-319, 337-345, 947-984, 1088-1098, 1334-1418 |
| §7 | `crates/execution/src/nft_escrow_asset_execution.rs` | 588-612, 629-632, 684-708, 716-718, 815-823 |
| §7 | `crates/types/src/core_chain.rs` | 282 |
| [§8 Offers](#8-fungible-offers-and-automatic-crossing) | `crates/execution/src/entrypoints.rs` | 2962-2975 |
| §8 | `crates/execution/src/fees_offer_planning.rs` | 508-553, 622-628, 757-777, 764-776, 966-972, 1013-1048, 1051-1053, 1089-1113, 1182-1184 |
| §8 | `crates/execution/src/issued_asset_ledger_helpers.rs` | 1151-1205 |
| §8 | `crates/types/src/core_chain.rs` | 179-182, 276-281 |
| §8 | `crates/types/src/transactions_mempool_receipts.rs` | 6280-6316, 6320-6329, 6989-7002 |
| §8 | `crates/types/src/transactions_validation_helpers.rs` | 94-102 |
| [§9 Signing and RPC](#9-transaction-wire-format-and-signing) | `crates/crypto_provider/src/lib.rs` | 246-256 |
| §9 | `crates/execution/src/entrypoints.rs` | 2962-2975 |
| §9 | `crates/execution/src/fees_offer_planning.rs` | 336-348 |
| §9 | `crates/execution/src/nft_escrow_asset_execution.rs` | 1-32 |
| §9 | `crates/execution/src/tx_hashing.rs` | 48-76 |
| §9 | `crates/node/src/lifecycle_queries.rs` | 3765-3818, 6292-6309 |
| §9 | `crates/node/src/mempool_proposals.rs` | 1820-1837 |
| §9 | `crates/node/src/rpc_dispatch.rs` | 269-286, 1488-1504, 1532-1593, 1697-1712, 3417-3432, 3441-3454, 3617-3639, 3642-3661, 3666-3685 |
| §9 | `crates/node/src/storage_commit.rs` | 1183-1215 |
| §9 | `crates/rpc_sdk/src/bin/root_account.rs` | 19-23 |
| §9 | `crates/rpc_sdk/src/root_accounts.rs` | 663-683 |
| §9 | `crates/rpc_sdk/src/wallet_sdk.rs` | 127-166 |
| §9 | `crates/types/src/core_chain.rs` | 338-340 |
| §9 | `crates/types/src/root_accounts/address.rs` | 114-132 |
| §9 | `crates/types/src/transactions_mempool_receipts.rs` | 5695-5704, 5731-5739, 5742-5762, 5793-5820, 5865-5875, 6024-6033, 6066-6074, 6128-6134, 6150-6170, 6171-6178, 6310-6317, 6356-6367, 6369-6388, 6420-6447, 6449-6454, 6492-6502 |
| §9 | `crates/types/src/transactions_validation_helpers.rs` | 488-490 |
| §9 | `crates/wallet_wasm/src/lib.rs` | 43-57, 1415-1442 |
| §9 | `crates/wallet_wasm/src/nft_signing.rs` | 1020-1049 |
| §9 | `crates/wallet_wasm/src/root_account_signing.rs` | 439-459 |
| [§10 Metadata](#10-nft-protobuf-and-signed-metadata) | `crates/wallet_wasm/src/lib.rs` | 1365-1413 |
| §10 | `crates/wallet_wasm/src/nft_signing.rs` | 28-42, 317-328, 353-374, 429-438, 472-499, 717-741, 745-750, 787-811, 815-830 |
| §10 | `crates/wallet_wasm/src/root_account_signing.rs` | 32 |
| §10 | `proto/postfiat/nft/v1/metadata.proto` | 113-116 |
| §10 | `python/postfiat_rpc/proto/postfiat/nft/v1/metadata.proto` | 12-190 |
| [§11 ZOZ](#11-zoz-and-legacy-profile-nfts-on-option-d) | `crates/execution/src/entrypoints.rs` | 206-225 |
| §11 | `crates/types/src/root_accounts/address.rs` | 44-64 |
| §11 | `crates/wallet_wasm/src/nft_signing.rs` | 28-29 |
| §11 | `docs/handoffs/2026-12-09___postfiatchad__navcoins_b24_bmnrc_lean4_gates_zoz_and_devnet_tasknode.md` | 33, 83-86 |
| §11 | `docs/specs/devnet-tasknode-and-zoz-migration-plan.md` | 29-30, 43-49, 120-124, 122-124, 128-129, 284-286 |
| §11 | `proto/postfiat/nft/v1/metadata.proto` | 12-190, 18-25, 91-121 |
| [§12 Standards](#12-standards-comparison-and-design-trade-offs) | `crates/execution/src/entrypoints.rs` | 206-225, 2670-2691 |
| §12 | `crates/execution/src/fees_offer_planning.rs` | 647-652, 764-777, 839-943 |
| §12 | `crates/execution/src/nft_escrow_asset_execution.rs` | 26-31, 53-58, 131-134, 165-170, 186-197, 275-337, 335-337, 464-503 |
| §12 | `crates/node/src/lifecycle_queries.rs` | 6292-6309 |
| §12 | `crates/types/src/core_chain.rs` | 344-346 |
| §12 | `crates/types/src/market_nav_asset_types.rs` | 1806-1823, 1893-1910, 2025-2035, 4768-4779 |
| §12 | `crates/types/src/root_accounts/address.rs` | 47-54 |
| §12 | `crates/types/src/transactions_mempool_receipts.rs` | 5952-5974, 6024-6064 |
| §12 | `proto/postfiat/nft/v1/metadata.proto` | 132-153 |
| [§13 Security and tests](#13-security-and-threat-model) | `crates/execution/src/core_asset_execution_tests.rs` | 1999-2068, 2139-2142, 2356-2397 |
| §13 | `crates/execution/src/fee_replay_execution_tests.rs` | 395-474, 820-903 |
| §13 | `crates/execution/src/nft_escrow_asset_execution.rs` | 74-93, 2433-2446, 2479-2488 |
| §13 | `crates/execution/src/train_a_regression_tests.rs` | 1009-1059, 1105-1140, 1724-1803, 1858-1885 |
| §13 | `crates/node/src/lifecycle_queries.rs` | 5912-5923 |
| §13 | `crates/node/src/tests/asset_nft_offer_tests.rs` | 609-616, 1799-1853, 1874-1898, 1916-1929, 2312-2356, 2564-2586, 2691-2692, 3047-3055, 3171-3185 |
| §13 | `crates/node/src/tests/escrow_offer_quote_native_lock.rs` | 455-519 |
| §13 | `crates/node/src/tests/governance_bft_quorum.rs` | 166-213 |
| §13 | `crates/types/src/tests.rs` | 1617-1634 |
| §13 | `crates/types/src/transactions_mempool_receipts.rs` | 5632-5670, 5723-5729 |
| §13 | `crates/wallet_wasm/src/nft_signing.rs` | 213-225 |
| §13 | `crates/wallet_wasm/src/root_account_signing.rs` | 1490-1552 |
| §13 | `crates/wallet_wasm/src/w3_signing_tests.rs` | 353-483 |
| §13 | `proto/postfiat/nft/v1/metadata.proto` | 79-89, 125-146 |

## Appendix: Academic Literature & Standards

1. [XRPL XLS-20 Non-Fungible Token Architecture](https://xrpl.org/docs/concepts/tokens/nfts) — XRPL Foundation (2024). See [NFTokenAcceptOffer, Brokered vs. Direct Mode and Execution Details](https://xrpl.org/docs/references/protocol/transactions/types/nftokenacceptoffer#brokered-vs-direct-mode).
2. [EIP-721: Non-Fungible Token Standard](https://eips.ethereum.org/EIPS/eip-721#specification) — William Entriken, Dieter Shirley, Jacob Evans, Nastassia Sachs (2018).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Match signed NFT prices | Direct and brokered settlement with maker cancellation | `crates/execution/src/nft_offers.rs:3-143` | Flat issuer fee, native PFT only |
| [2] Unique owner and transfer authorization | Issuer-only keyed mint, burn cleanup and serial tombstone | `crates/execution/src/nft_escrow_asset_execution.rs` · `apply_nft_operation` | No ERC-721 ABI or contract receiver callback |
