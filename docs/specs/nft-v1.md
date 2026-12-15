# Post Fiat native NFTs, escrows and offers v1

**Source revision** `13a1affac19915333bf46854d352a5d45d9dff2f`. The keyed profile (Wave C2) supports native-PFT settlement through the NFT transaction family. For a sale, use the fees in §4, transitions in §5 and signing procedure in §9. Section 11 records a migration proposal with separate activation constraints.

## Terminology & Activation Glossary

| Term | Meaning in this specification |
|---|---|
| Option D | A 32-byte root account written as `pf<64-hex>` in lowercase. Legacy accounts use `pf<40-hex>` derived from an ML-DSA-65 public key. |
| Root and everyday keys | The SLH-DSA-SHA2-256s root key determines the address. An appointed everyday key (initially ML-DSA-87) signs ordinary transactions. Its epoch identifies the appointment. Rotating this key preserves the address. |
| `creation_intent` | An optional `AccountIntent` containing the chain hash choice and intent ID. Validators use it to reconstruct the ID of a root-authorized escrow or offer. |
| `nft_scaling_v1` | Activates storage keyed by NFT ID, reserves serial bit 63, requires issuer ownership at mint and enables issuer burn. |
| `asset_gate_v1` | Checks issued-asset eligibility and changes how the ledger refunds locked funds and prunes ineligible offers. |
| `dex_fill_budget_v1` | Counts only fills against the exchange crossing budget. Skipping an eligible maker because no whole lot fits costs no budget. |
| `escrow_security_v2` | New conditional escrows commit to a secret with SHA3-384. The finish deadline also applies to escrows already open at activation. |
| ZOZ | Legacy profile NFTs from `postfiatd`. The migration plan assigns them serials with bit 63 set. See [§11](#11-zoz-and-legacy-profile-nfts-on-option-d) before any source burn. |

**Wave C2** names the keyed NFT sale implementation. An **authority phase** groups operations for execution ordering. A **control edit** changes account authority or spending policy. The **lane suffix** is the transaction-family extension to the signing context, empty for the families in this specification.

### What settles together

Use `nft_transfer` for an unpriced transfer and `nft_offer` for an atomic native-PFT sale. Separate payment and transfer transactions can settle independently. Fungible escrow and offer operations continue to exclude NFTs.

The three families share ledger accounting. `nft_escrow_asset_execution.rs` applies NFT and escrow operations and handles issued-asset changes that can reach both escrow and offer balances, such as clawback. Offer matching runs in `fees_offer_planning.rs`. Each family has its own operations and state transitions.

**Activation.** The keyed profile below replaces the Testnet-1 trading rules at `nft_scaling_v1`. NFT escrow, operator approvals, receiver callbacks, mutable metadata and legacy burn verification remain outside this profile. Chains that have already activated scaling need a coordinated cutover and replay review before adopting these rules.

## 1. Interpretation and activation

**MUST** and **MUST NOT** apply to the named layer. A wallet check constrains that wallet. A relay requirement governs migration only.
Inline references identify the primary rule. The [source index](#appendix-source-traceability-index) groups supporting evidence by section.

Use the schedule of the chain being replayed. Let `h` be the executing block height and `a` the effective activation height. A rule with no activation remains disabled. These predicates do not establish live activation.

| Rule | Effective boundary |
|---|--- |
| `nft_scaling_v1` | Use the earliest governed height. Require `a > 0` and `h >= a`. |
| `asset_gate_v1` | Use its own earliest governed height. Require `a > 0` and `h >= a`. |
| `dex_fill_budget_v1` | Take the minimum of the available genesis and compatibility heights. Require `a > 0` and `h >= a`. |
| `escrow_security_v2` | Use the explicit genesis height if present, otherwise the earliest governance amendment. Require `h >= a`. |
| Recipient format and rejected fees | Each has its own inclusive height. Root-profile execution also checks destinations directly. |

Escrow security v2 preserves historical replay. `Genesis::for_new_chain` sets activation to height 1. A legacy chain with no genesis setting can schedule activation without changing its genesis hash. The amendment MUST specify a future height or fail with `invalid_escrow_security_v2_activation_height`.

### Byte conventions

`H(d,b)` returns lowercase hex for SHA3-384 over the UTF-8 domain `d`, one zero byte and the raw bytes `b`, in that order. Write numbers in decimal and measure text in UTF-8 bytes. Terminate every line in a signing or ID template, including the last, with `LF` (byte `0a`).

Required text must be nonblank and at most 256 bytes unless a tighter bound applies. Optional text may be empty and has a field-specific bound. Both forms reject surrounding whitespace and control characters.

NFT, escrow and offer IDs contain 96 lowercase hex digits. Escrows and fungible offers accept the literal `PFT` for native funds. For any other asset, the ledger resolves a 96-digit issued-asset ID against asset state.

## 2. State and identity

| Ledger storage | Authoritative fields and meaning |
|---|--- |
| `nfts` or `nfts_by_id` | `NftDefinition` holds `nft_id`, `issuer`, `collection_id`, `serial:u64`, `owner`, `metadata_hash`, `metadata_uri`, `flags:u32`, `collection_flags:u32`, `issuer_transfer_fee:u64`, `burned:bool` and `offers: Vec<NftOffer>`. |
| `nft_collection_policies` | `NftCollectionPolicyV1` fixes issuer, collection ID, collection flags and first minted height. |
| `used_nft_serials` | Maps **NFT ID** to mint height or a backfilled zero. Burning retains the entry. |
| `escrows` | `Escrow` records `escrow_id`, owner, owner sequence, recipient, asset ID, amount, creation fee, condition, finish/cancel heights, state, creation height and optional creation intent. |
| `offers` | `Offer` records `offer_id`, owner, owner sequence, two asset IDs, original and remaining quantities on each side, creation/expiration heights, reserve paid, state and optional creation intent. |

The ledger represents a token as `NftDefinition`. Each embedded order records `id`, `maker`, `sell`, `price` and `expires`. This vector defaults to empty and is independent of the ledger’s fungible `offers`. The node commits every offer field in insertion order and omits the empty vector from the commitment (`crates/node/src/state_commitment.rs` · `append_nft`).

### Derive an NFT ID

Substitute the values below and compute `H("postfiat.nft_id.v1", bytes)`. The issuer and collection identify the series. Transfer and burn preserve the ID. To derive the collection policy key, hash only the middle three lines under `postfiat.nft_collection_policy_key.v1`.

```text
chain_id={chain_id}
issuer={issuer}
collection_id_bytes={length}
collection_id={collection_id}
serial={serial}
```

The type fixture uses `postfiat-local`, `pfissuer000000000000000000000000000000000`, `ART-2026` (8 bytes) and serial `42`. Its expected ID is
`1eab659bd92b86f52685ef5159fcceb9e54ed3e1ccde671c95c1dc21bc55360d61db50a3b666c001f710a018d0c0df31`. This synthetic issuer exercises hashing only. It
is not an Option D address.

### Derive an escrow or fungible offer ID

For an NFT order use the creating NFT transaction ID (§9). The following two formulas apply only to fungible instruments.

**Legacy and everyday signing.** Hash `chain_id={chain}\nowner={owner}\nowner_sequence={sequence}\n` with `H` under `postfiat.escrow_id.v1` or `postfiat.offer_id.v1`. Use the positive sequence of the creation transaction.

**Root authorization.** Hash `0x0e || domain || decoded_intent_id` with the selected chain hash and encode the result in lowercase hex. The domain is `postfiat.escrow.v2` or `postfiat.offer.v2`. The decoded intent ID is 48 bytes. Preserve `creation_intent` for validation. NFT IDs always use the formula above, regardless of signer.

### Storage transition and validation

At scaling activation the node moves live vector entries into the keyed map, drops burned records and backfills missing policies and used-ID entries (tombstones) with height zero. This local storage migration also runs during active NFT execution. It returns immediately when scaling is inactive or the vector is empty.

Lookup checks the map first, then the vector. Validation traverses both and recomputes IDs. It rejects duplicate IDs or `(issuer, collection_id, serial)` tuples, map key mismatches, inconsistent collection flags and malformed policy or tombstone keys. Legacy records can lack tombstones. Canonical ledger encoding sorts the legacy tokens and includes nonempty keyed maps.

## 3. Authorization, replay and atomic execution

### Signer matrix

The signed `source` MUST match the field below. Signer checks precede the operation's comparison against current ledger ownership.

| Transaction kind | Required source | Operation binding |
|---|---|---|
| `nft_offer` | Signed maker, counterparty or broker per §5 | `crates/execution/src/nft_offers.rs` · `apply_nft_offer` |
| `nft_mint` | `issuer` | `crates/types/src/transactions_mempool_receipts.rs` |
| `nft_transfer` | `from` | `crates/types/src/transactions_mempool_receipts.rs` |
| `nft_burn` | `owner` when issuer is empty, otherwise `issuer` | `crates/types/src/transactions_mempool_receipts.rs` |
| `escrow_create`, `escrow_cancel` | `owner` | `crates/types/src/transactions_mempool_receipts.rs` |
| `escrow_finish` | `recipient` | `crates/types/src/transactions_mempool_receipts.rs` |
| `offer_create`, `offer_cancel` | `owner` | `crates/types/src/transactions_mempool_receipts.rs` |
| `offer_prune_ineligible` | `pruner` | `crates/types/src/transactions_mempool_receipts.rs` |

### Account authority

**Legacy.** When genesis omits the root account hash, the signer uses ML-DSA-65 with context `postfiat-l1-v2/tx/v1`. Derive the source by appending the first 40 hex digits of `H("postfiat.address.v1", public_key)` to `pf`.

**Option D.** With `new-devnet-accounts` and a root profile, hash `"postfiat.address.v2\0" || ROOT.algorithm_id || 0x00 || root_public_key` using the genesis choice of SHA3-384 or SHA-384. The SLH-DSA-SHA2-256s public key is 64 bytes. Encode the first 32 digest bytes as lowercase hex after `pf`. The checksum belongs to the display form.

**Everyday transactions** require the active scheme, bound key, matching chain hash and current nonzero appointment epoch. ML-DSA-87 applies until retirement. SLH-DSA-SHAKE-256s requires both retirement and an effective matching successor schedule. The signing context is `postfiat.account.everyday.v1/` followed by the epoch as eight big-endian bytes. These families use an empty lane suffix.

**Root business transactions** require the root address, bound root key, root signature and current epoch (zero if absent). The everyday key must co-approve outside recovery and must never co-approve during recovery. An incorrect epoch or mode yields `bad_key_epoch` or `bad_payment_mode`.

### Execution order

1. **Validate the request.** Check the envelope, operation, signer role and destination. The destination is the mint owner, transfer destination or escrow-create recipient. Admission checks format immediately. Legacy replay follows the recipient-format schedule. Root execution independently requires canonical root destinations.
2. **Authenticate the source.** Match chain ID, genesis hash, protocol version, namespace `postfiat.address.v1`, and transaction kind. Require the signed algorithm to match the envelope. Decode the key and signature, authenticate and require an existing source account.
3. **Select the counter.** Require exactly `counter + 1` using checked addition. Ordinary signing uses `account.sequence` and enforces any bound key. Root business uses the separate root sequence, defaulting to the epoch or zero without authority. Update only the selected counter and bind a first key where applicable.
4. **Apply atomically.** Check the minimum fee, funds and reserve. Stage the signer update and fee debit on a ledger clone, enforce spending policy, apply the operation and validate the affected family. Escrow and offer execution also validate asset state. On success, replace the live ledger and burn the full declared network fee.

### Spending guard and native debit meter

A guard requires additional authority for a discretionary debit. The meter accumulates native spending over a window. Disabling the guard does not disable metering for an Option D everyday debit. Section 4 separates the signer and buyer checks.

An active spending guard requires root authority for discretionary everyday operations (`guard_requires_root`), with exceptions for finish and prune. The signer’s everyday meter counts the network fee plus any direct NFT transfer charge, native escrow lock, native fungible offer sale amount and reserve for a posted residual. The gross limit applies per window `floor((h-1)/width)`, with default width 100.

Counter checks follow execution order. Transparent inputs place escrows first, then NFTs, then offers. The root profile applies a stable sort by authority phase, placing certain control edits before root business and root business before everyday transactions.

### Rejected transactions

Failure discards staged business effects. In a certified batch a second decision determines whether a rejected transaction consumes the signer’s fee and sequence. Apply this table in order. A sale rejection never credits seller, issuer or broker.

| First matching case | Fee and sequence |
| --- | --- |
| Before the governed `rejected_tx_fee_v2_activation_height` or no activation | Unchanged. |
| Already prefixed `tec_`, or code in `FEE_CLAIM_EXCLUDED_REJECTION_CODES` | No new claim. This includes buyer or signer `guard_requires_root`, `guard_limit_exceeded`, `guard_meter_overflow`, `bad_guard_height`, `everyday_scheme_retired` and `root_profile_inactive`. |
| Envelope, domain, destination, appointment, signature, next counter, fee floor, reserve or family recheck fails | Unchanged. A root claim needs a positive epoch. An everyday NFT signer with an enabled guard cannot pay a rejection claim. |
| Ordinary Option D fee debit fails its spending meter | Unchanged. |
| All checks pass | Burn the full declared network fee, consume the applicable counter, bind a first public key where applicable and return rejection with `tec_` prepended. |

For example, a broker facing an enabled buyer guard receives `guard_requires_root` without paying a rejection fee. Conversely `escrow_expired` and `nft_offer_missing` are eligible for a claim if the signer passes every check. A fee debit alone cannot establish ownership.

## 4. Fees and reserves

Native amounts are integer PFT atoms. The base fee is `max(1, ceil(W / 512)) + verification`. Measure `W` in bytes of the transaction ID preimage including signature text, even when an intent determines the actual ID. Fee addition and multiplication saturate.

| Charge | Rule |
|---|--- |
| Verification | Ordinary ML-DSA adds zero and the successor adds 128. Root verification adds 128 plus the cost of approval (0 if absent, 128 for successor length, 1 otherwise). |
| NFT expansion | A mint adds 10 when its ID can be derived and is absent from storage. Transfer and burn add zero. There is no per-token owner reserve or burn rebate. |
| NFT order creation | Add 10 for either side of `nft_offer Create`. No refundable order reserve. |
| NFT order cancellation or settlement | Add zero for `Cancel`, `Accept` and `Broker`. Apply the same base fee. |
| Escrow expansion | Add 10 for a new derivable escrow ID on create. Finishing and canceling add zero. |
| Fungible offer expansion and crossing | Add 1 per estimated fill and 10 if a residual is projected and its sequence-based ID is absent. Estimation ignores maker eligibility and assumes zero fills plus a residual on error. |
| Account floor | Keep at least 10 after fee and applicable native debits. The historic fee collector address has a zero floor. Equality passes. |
| Resting fungible offer | Lock another 10 only for an actual residual. Return the paid reserve on fill or cancellation. |

The minimum network fee includes expansion charges. A resting fungible offer also ties up a refundable reserve. When quoting available PFT, subtract the native escrow amount or the native sell amount and projected offer reserve as applicable. Issued locks draw on the issued balance.

### NFT sale debits

Apply these checks separately. The buyer can be a different account from the signer.

| Debit | Legacy | Option D everyday signer | Option D root signer |
| --- | --- | --- | --- |
| Network fee on every action | Charge signer | Charge signer through discretionary guard and meter | Charge signer without everyday guard and meter |
| Bid price at creation | Check available funds after fee | Same, no price lock or meter entry | Same |
| Gross price at settlement | Debit buyer | Check buyer guard and meter, then debit buyer | Same buyer check even when buyer signs with root |

In Option D an enabled buyer guard fails settlement with `guard_requires_root`. Otherwise meter gross against the buyer’s window. An everyday buyer accepting an ask incurs both the fee and gross debits. Commission and issuer payment come out of gross.

## 5. NFT transitions

### Mint fields and policy

| Field | Acceptance rule |
|---|--- |
| `issuer`, `owner` | Both are required text. The issuer signs and must name itself as owner under scaling. The owner account must exist. |
| `collection_id`, `serial` | The collection ID is required text up to 64 bytes. The issuer chooses a nonzero `u64` serial without a next-serial check. |
| `metadata_hash` | Supply even-length lowercase hex representing 1–64 bytes. The signed metadata profile requires exactly 48 bytes. |
| `metadata_uri` | Optional text up to 256 bytes. Consensus neither fetches the URI nor checks its scheme or the envelope. |
| `flags` | Bit `0x01` is `TRANSFERABLE`, `0x02` is `ISSUER_BURNABLE`. Both default off. |
| `collection_flags` | Bit `0x01` is `TRANSFER_LOCKED`, `0x02` is `BURN_LOCKED`. Default zero. Both flag words reject any other bits. |
| `issuer_transfer_fee` | An optional `u64` sets a fixed charge per token at mint and defaults to zero. There is no percentage or sale-price input. |

`nft_mint` validates the definition against the genesis chain, stores the signed metadata fields, flags and fee, and sets `burned=false`. Only the collection flags bind the entire collection. Token flags and fees can differ within a collection, and no operation updates them after mint.

- **Before scaling**, reject an existing ID, compare collection flags with the matching legacy collection and append to the vector.
- **At and after activation**, reject serial bit 63, a used ID, an existing keyed ID or any owner other than the issuer. Match or initialize the collection policy and reserve the serial. A recipient opts into a burn-locked token by accepting a sale or making a bid. Direct gifts of burn-locked tokens fail.
- **In the WASM wallet**, the mint builder enforces the permanent-lock restriction at every height, including through the NFT quote and fields helpers.

### Transfer and fixed issuer payment

Only the current owner (`from`) of a live token can transfer it. The destination `to` must be a different existing account. The token must be transferable and the collection must permit transfer, even when the issuer signs. Compute the issuer payment from the stored terms.

```text
due = 0 if from == nft.issuer else nft.issuer_transfer_fee
from_after = from_before - signed_network_fee - due
issuer_credit = due
```

The signed fee term MUST equal `due`. A supplied issuer MUST match the stored issuer. For nonzero `due`, the signer MUST supply the issuer and execution checks funds, reserve, issuer account existence and credit overflow. The receipt identifies the payment and its recipient. Under scaling a burn lock blocks direct delivery. A successful transfer assigns `owner = to` and clears every pending NFT order. Metadata, flags and issuer terms remain unchanged.

The charge depends on **who sends the token**. An issuer pays no issuer fee. Any other owner pays the stored amount, even on a gift or a return to the issuer. In the 7-atom fixture, the sender pays the network fee plus 7, the issuer receives exactly 7 and the recipient pays nothing.

### Burn

An empty `issuer` selects an owner burn. A nonempty `issuer` selects an issuer burn, which fails before scaling even if the issuer owns the token. Both paths require a live token, the named current owner and a clear collection burn lock. An issuer burn also requires the actual issuer and `ISSUER_BURNABLE`.

Before scaling the legacy vector preserves a burned record. Under scaling, a successful burn removes the entire keyed token, metadata and orders. Keep `used_nft_serials` and the collection policy to prevent serial reuse and policy reset. A lookup can return absent for a burned ID. See `crates/execution/src/nft_escrow_asset_execution.rs` · `apply_nft_operation`.

### Atomic sales in keyed state

Appendix [1], [NFTokenCreateOffer fields](https://xrpl.org/docs/references/protocol/transactions/types/nftokencreateoffer#nftokencreateoffer-fields), [NFTokenCancelOffer](https://xrpl.org/docs/references/protocol/transactions/types/nftokencanceloffer) and [NFTokenAcceptOffer, Brokered vs. Direct Mode](https://xrpl.org/docs/references/protocol/transactions/types/nftokenacceptoffer#brokered-vs-direct-mode) specify the reference lifecycle. Appendix [2], [Specification, ownerOf and transferFrom](https://eips.ethereum.org/EIPS/eip-721#specification), supplies the unique-owner comparison. Post Fiat uses the following signed `nft_offer` rules.

At height h every action requires active scaling and a live keyed NFT with `TRANSFERABLE` set and `TRANSFER_LOCKED` clear. A burn lock permits this consent path. Discard orders with `expires ≤ h` on the trial ledger before lookup. Expiry alone performs no write. Failed actions discard pruning too.

| Action | Authorization and effect |
| --- | --- |
| `Create` | The owner must ask (`sell=true`). Others must bid. Require `1 ≤ expires − h ≤ 100000`, price greater than the applicable issuer payment, one live order per maker and at most 64 bids per NFT. Check that a bidder could pay the price and retain reserve. Append under the creating transaction ID. |
| `Cancel` | Only the maker may remove the named live order. |
| `Accept` | Only the owner can accept a bid. A non-owner can accept the ask. The buyer is the bid maker or the ask acceptor respectively. Gross is the order price and commission is zero. |
| `Broker` | The signer must differ from the owner and bid maker. Look up a bid and ask on this token. Require bid ≥ ask and commission ≤ bid − ask. The buyer is the bid maker and gross is the full bid. |

**Settlement in PFT atoms.** Check the buyer’s guard, subtract gross and enforce reserve before crediting anyone. Set royalty to zero if the seller is the issuer, otherwise to the token’s fixed issuer fee. Credit the seller `gross − commission − royalty`, the issuer the royalty and the broker the commission. Skip zero credits. All arithmetic is checked. Change owner to the buyer and clear **all** orders on success. Failure preserves the old owner, orders and sale balances, subject to the separate rejected-fee rules in §3.

The ask is a **gross floor before royalty**. With bid 120, ask 100, commission 20 and royalty 7, the buyer pays 120. The seller gets 93, the issuer 7 and the broker 20. A commission of 21 fails. At commission 10 the seller receives 103. The broker pays the network fee separately.

#### NFT offer failures

| Code | Trigger |
| --- | --- |
| `bad_nft_transaction_envelope` | Structural validation fails at execution, including malformed IDs or zero creation price or expiry. RPC parsing can fail earlier. |
| `nft_offer_inactive`, `missing_nft`, `nft_not_transferable` | Scaling inactive, keyed token absent, or token burned, nontransferable or transfer-locked, respectively. |
| `invalid_nft_offer` | Wrong side, expiry outside the window, price at or below royalty, repeat maker or full bid book. |
| `nft_offer_missing`, `nft_offer_unauthorized` | Absent or expired reference, or wrong canceling maker or accepting side. |
| `invalid_nft_cross` | Wrong broker sides or identity, negative spread, excessive commission or deductions exceeding gross. |
| `missing_buyer`, `insufficient_funds`, `below_account_reserve` | Absent buyer, unaffordable bid or debit, or settlement below reserve. A reserve shortfall at bid creation gives `insufficient_funds`. |
| `guard_requires_root`, `missing_account_authority`, `bad_guard_height`, `guard_meter_overflow`, `guard_limit_exceeded` | Discretionary guard or native spending meter failure. |
| `missing_recipient`, `balance_overflow`, `invalid_nft_state` | Missing nonzero payee, credit overflow or failed final state validation. |

Bids can become unfunded and occupy slots until removal or expiry. A wallet should show maker and expiry and recheck the order before signing.

### NFT rejection codes

| Rejection | Meaning |
|---|--- |
| `missing_owner`, `bad_nft_definition`, `duplicate_nft` | Missing mint owner, invalid derived record or existing ID. |
| `nft_migrated_serial_reserved`, `nft_serial_already_used` | Reserved partition or permanent used-ID entry. |
| `nft_unsolicited_permanent_lock_forbidden` | Keyed third-party mint with burn lock and either transfer lock or no transferable bit. This narrower check runs first. |
| `nft_mint_requires_consent`, `nft_collection_policy_mismatch` | Any remaining keyed third-party mint, or inconsistent collection flags. |
| `nft_transfer_requires_consent` | Direct transfer of a burn-locked token under scaling. |
| `missing_recipient`, `missing_nft`, `nft_burned`, `nft_owner_mismatch` | Destination or token unavailable, or stale ownership. |
| `nft_not_transferable`, `nft_collection_transfer_locked` | Token permission absent or collection veto. |
| `nft_issuer_transfer_fee_mismatch`, `nft_issuer_mismatch`, `nft_issuer_missing` | Signed payment terms disagree with state. |
| `missing_issuer`, `nft_issuer_transfer_fee_overflow` | Nonzero fee cannot be credited. |
| `nft_issuer_burn_not_active`, `nft_collection_burn_locked`, `nft_not_issuer_burnable` | Burn gate, collection veto or missing issuer permission. |

## 6. Fungible escrow

### Creation and time bounds

`escrow_create` requires distinct owner and recipient addresses, a positive `amount:u64` and at least one of a nonempty condition, a nonzero `finish_after` or a nonzero `cancel_after`. Both heights are `u64` and need not be in the future. When both are set, `cancel_after` MUST exceed `finish_after`. Condition and fulfillment are optional text of at most 128 bytes each.

Validate the digest when required, derive the ID, reject duplicates and lock the amount. For PFT, debit the owner after the fee and enforce the account floor. The new `open` record stores the signed creation fee separately from principal. State validation recomputes IDs and rejects duplicates.

### Security v2 uses two heights

**Creation height fixes the condition format. Execution height decides expiry.** Let `c` be `created_height` and let `V(x)` mean the security activation height exists and is at most `x`. A finish must first identify an open escrow and match its owner and recipient.

| Decision | Predicate and outcome |
|---|--- |
| Create | When `V(c)` holds, a nonempty condition must contain exactly 96 lowercase hex digits or creation fails with `bad_escrow_condition`. |
| Earliest finish | For nonzero `finish_after`, reject `h < finish_after` with `escrow_finish_too_early`. |
| Latest finish | If `V(h)` and `cancel_after != 0`, reject `h >= cancel_after` with `escrow_expired`, even for old escrows. |
| Empty condition | Skip fulfillment comparison. The envelope still validates any supplied text. |
| Legacy condition | If `V(c)` is false, fulfillment must equal the stored condition literally, even after activation. |
| New condition | If `V(c)` holds, require nonempty fulfillment and `H("postfiat.escrow_condition_hash.v1", fulfillment_bytes) == condition`. A mismatch yields `escrow_condition_unsatisfied`. |
| Owner cancel | Require a nonzero `cancel_after` and `h >= cancel_after`. No fulfillment is required. |

Before activation, an open escrow can still finish after `cancel_after`. Once v2 applies, a nonzero `cancel_after` is exclusive for finish and inclusive for cancel. Only cancellation can succeed at equality. Expiry never refunds funds automatically. Without a cancellation height, losing the preimage can lock funds indefinitely.

**Test vector.** The UTF-8 string `secret` gives the v2 condition
`f9f2c6b61478cad5e18d7b347c174fc14e79a363ac345d5b481aec26585eead9b255379948e0b2c51818bb7f00e693a7`.
Submit `secret` as fulfillment. Submitting the digest fails, as does an empty fulfillment even for the digest of empty text.

**Checking an RPC response.** The index and RPC compute `condition_hash` by hashing the stored condition string. For v2, hash the preimage once to obtain the condition, then hash the ASCII digest again to compare with the projection.

### Settlement

The recipient signs finish and receives the principal before the escrow becomes `finished`. The owner signs cancel and receives the refund before it becomes `canceled`. Native credits use checked addition. Finish checks the resulting recipient reserve. Although the credit helper can ensure an account exists, the signer must already have an account and be able to pay the fee.

A missing ID yields `missing_escrow` and a terminal state yields `escrow_not_open`. Incorrect finish parties or cancel owner yield `escrow_party_mismatch` or `escrow_owner_mismatch` respectively. Cancel fails with `escrow_cancel_unavailable` when no height is set and `escrow_cancel_too_early` before that height.

## 7. Issued assets, trustlines and reserves

A trustline needs room for both the current balance and reserved capacity. For holder `a` and asset `x`, use checked addition to sum open escrow amounts involving `a` on **either** side and the matching remaining quantity of each open offer owned by `a`. Exclude the closing object when computing the post-close total. Escrow principal and the sell side of an offer count as locked supply. The buy side reserves capacity only.

| Path | Required checks and effect |
|---|--- |
| Escrow create | Require a defined asset and lines for two non-issuer holders. Check owner funds and `recipient balance + reserved + amount ≤ limit` before debiting the owner. |
| Escrow finish | Require a recipient line and `credited balance + other reservations ≤ limit`. Move any applicable facility inventory and credit the recipient. |
| Legacy escrow cancel | The owner line must allow movement and have room for the refund alongside other reservations. |
| Offer participation | Check each issued side, reject issuer participation and require movable lines. Check full requested receive capacity before crossing. |
| Offer fills | Use checked addition for native credits. Issued credits require a movable non-issuer line with room for the credit and reservations. |
| Legacy offer refund | Require the existing issued line and sufficient limit after other reservations. This helper does not call the movement check. |

### Who can change a trustline

A holder using `trust_set` cannot set authorization or freeze. A new explicit line requires `reserve_paid >= 10` and starts authorized only if the asset requires no authorization. Edits must preserve reserve and cover balance plus reservations. The issuer may change authorization and freeze on an existing line while preserving its limit and reserve. The asset must support freezing.

### Movement and refunds

The movement check reports missing required authorization before freeze (`missing_issuer_authorization`, `frozen_trustline`). Legacy escrow checks both lines at creation and only the credited line on finish or cancel.

With `asset_gate_v1` active, escrow create and finish check both participants. Offer create checks seller and buyer roles separately, in addition to the offer line checks. The gate rejects frozen holder lines (`trustline_frozen`) and respects refusal of unsolicited assets on missing lines. Restricted assets require authorized non-issuer holders (`asset_gate_sender_ineligible` or `asset_gate_recipient_ineligible`). Neither trade nor escrow settlement qualifies as a return-only exit.

The gate allows cancellation to return funds to their owner even after freeze or loss of authorization. A refund can restore a missing line for an existing non-issuer account without granting authorization and raise the limit to cover balance and remaining reservations. Arithmetic checks still apply. Automatic cleanup retains lines with funds, freeze, authorization, paid reserve, reservations or a relevant pending redemption.

### Issuer clawback

For assets that support clawback, `asset_clawback` can reach listed locks when the gate is active or supported owned inputs are supplied. The 64-target limit covers offers, escrows, owned inputs and the optional bridge hold together. Validate owner, open state and asset before taking funds.

Consume free balance first, then the selected hold, listed offers, listed escrows and finally owned inputs as needed. Cancel each affected offer or escrow, return unused value to the owner and refund any offer reserve. The operation fails if reachable value is insufficient. Voluntary escrow cancellation heights do not constrain clawback.

## 8. Fungible offers and automatic crossing

Read `offer_create` from the perspective of a future taker. The owner sells `taker_gets_amount` of `taker_gets_asset_id` and buys `taker_pays_amount` of `taker_pays_asset_id`. The assets must differ and both quantities must be positive `u64` values. The owner may set `expiration_height`. There is no destination, NFT ID, broker fee or `offer_accept`.

### Matching an incoming offer

The incoming offer acts as taker against resting makers. A residual is the unfilled portion that becomes a new resting offer.

1. **Fund the order.** Reject an invalid or duplicate ID and any nonzero expiration at or before `h` (`offer_expired`). Check participation and lock the full sell amount, preserving the native floor or debiting a funded issued line.
2. **Rank makers.** Consider open, unexpired offers on the opposite side, including those from the same owner. Let `G,P` be the maker’s remaining gets and pays and `g,p` the incoming original gets and pays. Prices cross exactly when `P × p ≤ g × G`. Sort by ascending `P/G` using `u128` cross products. Break ties by creation height, owner sequence, offer ID and ledger index, in that order.
3. **Apply the limits.** Retain up to 128 candidates in price order. Stop when either incoming side runs out or the 64-cross budget is spent. Before `dex_fill_budget_v1`, each eligible candidate counts even if no integer lot fits. After activation only fills count. The asset gate allows up to 64 ineligible makers to be scheduled for cancellation and refund before fills.
4. **Compute whole lots.** Divide `(G,P)` by their greatest common divisor to get `(u,v)`. Let `r` and `s` be the taker’s remaining receive and send quantities. Set `lots = min(G / u, P / v, floor(r / u), floor(s / v))`. Skip zero lots. The maker sends `lots × u` and the taker sends `lots × v`. Use checked subtraction on both sides.
5. **Settle fills.** Move applicable facility inventory, credit both parties and emit indexed `OfferFillReceipt` entries with parties, maker ID, assets, amounts, remainders and optional terminal state. When either maker side runs out, zero both, mark the offer `filled` and refund its reserve.
6. **Resolve the remainder.** If both incoming remainders are positive, retain the original quantities, store the remainders and lock the reserve. Otherwise refund unused sale value. The result is `accepted` without fills, `partially_filled` with fills and a residual, or `filled` with fills and no residual.

| Operation or invariant | Rule |
|---|--- |
| `offer_cancel` | Require the named open offer and its owner or return `missing_offer`, `offer_owner_mismatch` or `offer_not_open`. Refund the remaining sale amount and reserve, mark `canceled` and clear the reserve. Only gated cancellation explicitly zeros both quantities. |
| `offer_prune_ineligible` | With the asset gate active, any signing pruner may list 1–64 distinct IDs. Before refunding, check that every offer exists, is open and is expired or gate-ineligible. One eligible member rejects the entire operation with `offer_still_eligible`. The receipt names the first ID. |
| Stored state | Creation height must be positive and remainders cannot exceed original quantities. An open offer has two positive sides and a positive reserve. A filled offer has two zero sides. The recognized state `unfunded` implies no new transition. |
| Expiration | Zero disables it. Expired open offers cannot cross. `book_offers` filters by state and pair only, so a returned row can already be expired. |

## 9. Transaction wire format and signing

**Sign canonical bytes.** JSON transports the unsigned object, which flattens operation fields under a string `operation` tag. The signed wrapper carries `unsigned`, `algorithm_id`, `public_key_hex` and `signature_hex`. Do not sign the transport JSON. The NFT order branch embeds a freshly serialized JSON value inside the signing bytes.

Start with `postfiat.{family}_transaction.v1` and LF, substituting `nft`, `escrow` or `offer`. Write one `name=value` line per key in the order below, followed by the operation-specific lines. The `operation` value repeats the transaction kind. Omit bracketed keys when empty or zero. Lengths count text bytes except `metadata_hash_bytes`, which counts decoded bytes.

```text
chain_id genesis_hash protocol_version address_namespace transaction_kind
signature_algorithm_id source fee sequence operation
```

| Operation | Ordered keys following `operation` |
|---|--- |
| Mint | `issuer collection_id_bytes collection_id serial owner metadata_hash_bytes metadata_hash metadata_uri_bytes metadata_uri flags [collection_flags] [issuer_transfer_fee]` |
| Transfer | `nft_id from to [issuer] [issuer_transfer_fee]` |
| Burn | `nft_id owner [issuer]` |
| NFT order | One compact JSON line as defined below. |
| Escrow create | `owner recipient asset_id amount condition_bytes condition finish_after cancel_after` |
| Finish / cancel | `escrow_id owner recipient fulfillment_bytes fulfillment` / `escrow_id owner` |
| Offer create | `owner taker_gets_asset_id taker_gets_amount taker_pays_asset_id taker_pays_amount expiration_height` |
| Cancel / prune | `offer_id owner` / `pruner offer_ids` with IDs comma-joined in supplied order |

### NFT order signing bytes

The quote operation object has `operation: "nft_offer"`, `nft_id` and `action`. Flatten those three fields into the unsigned transaction and set `transaction_kind` to `nft_offer`. The source is the actor. Use exactly one externally tagged action, with case as shown. Replace N with the NFT ID and I, B, A with order IDs, each 96 lowercase hex characters. Prices, heights and commission are unsigned 64-bit integers. Creation price and expiry must be nonzero.

After the common header through `sequence`, write `operation=nft_offer` and LF. Append **one** of these UTF-8 lines and a final LF. The signing code uses `serde_json::to_vec` on the typed operation body in declaration order, without the operation tag, spaces or an extra key prefix.

```json
{"nft_id":"N","action":{"Create":{"sell":false,"price":120,"expires":900}}}
{"nft_id":"N","action":{"Cancel":{"id":"I"}}}
{"nft_id":"N","action":{"Accept":{"id":"I"}}}
{"nft_id":"N","action":{"Broker":{"bid":"B","ask":"A","fee":20}}}
```

The broker’s nested `fee` is independent of the header fee. An ask uses literal `true`. After this LF append any signed everyday intent to the business bytes, then any root witness to the signing bytes under the applicable profile.

### Transaction IDs and signature inputs

Define `I(b)` as the chain hash of `0x09 || "postfiat.tx-intent.v2" || BE32(len(b)) || b`. `BE32` and `BE64` encode unsigned integers in big-endian order.

**Everyday.** Set `D = "postfiat.everyday.intent.v2\0" || hash_tag || BE64(epoch)`. Tags 0 and 1 select SHA3-384 and SHA-384 respectively. Append `D` to the business bytes only for a nondefault intent (default SHA3-384, epoch 1). The transaction ID always includes the leading `D`, even at the default. Encode `I(D || algorithm_id || 0x00 || signing_bytes)` as hex.

**Root business.** Starting with `business_signing_bytes`, append `"postfiat.account.business.root.v1\0" || mode || BE64(epoch)`, then the optional approval hex text. Mode byte 2 requires approval and 3 denotes recovery. For the root ID, apply `I` to the business bytes and mode framing alone. Approval signs the business bytes followed by `"postfiat.account.business.approval.v1\0" || 0x02 || BE64(epoch)`. Its context uses the approval domain without the zero terminator.

**Legacy.** Append `algorithm`, `public_key` and `signature` lines to the signing bytes using the outer algorithm and hex fields. This preimage determines the transaction weight and the legacy ID `H("postfiat.{family}_transaction.tx_id.v1", preimage)`.

### Reproduce a broker transaction ID

This synthetic Option D example exercises `UnsignedNftTransaction::business_signing_bytes`, `EverydayIntent::id` and `SignedNftTransaction::tx_id_preimage_bytes`. It uses SHA3-384 and epoch 1. Zero bytes stand in for key and signature **lengths only**. The example computes bytes and a fee without authorizing a transaction.

```python
import hashlib, json

order = dict(nft_id="aa"*48, action=dict(Broker=dict(
    bid="bb"*48, ask="cc"*48, fee=20)))
fields = dict(chain_id="fixture", genesis_hash="01"*48, protocol_version=1,
              address_namespace="postfiat.address.v1", transaction_kind="nft_offer",
              signature_algorithm_id="ML-DSA-87", source="pf"+"11"*32,
              fee=32, sequence=7, operation="nft_offer")
compact = lambda obj: json.dumps(obj, separators=(",", ":"))
print(compact({**fields, **order}))  # unsigned transport, default intent omitted
header = "".join(f"{k}={v}\n" for k, v in fields.items())
signing = ("postfiat.nft_transaction.v1\n"+header+compact(order)+"\n").encode()
D = b"postfiat.everyday.intent.v2\0" + bytes([0]) + (1).to_bytes(8, "big")
body = D + b"ML-DSA-87\0" + signing
preimage = b"\x09postfiat.tx-intent.v2" + len(body).to_bytes(4, "big") + body
weight = len(signing + b"algorithm=ML-DSA-87\npublic_key=" + b"00"*2592
             + b"\nsignature=" + b"00"*4627 + b"\n")
print(signing.hex(), preimage.hex(), sep="\n")
assert weight == 15216 and (weight + 511)//512 == 30
assert hashlib.sha3_384(preimage).hexdigest() == (
    "a3ffcb080d90686f303daad12d7453607b42f572a100ae2bc78d9e97ff93e93bc8a182662c5f53c46988961745bfad57")
```

Both verification and expansion add zero. The signed network fee of 32 covers the minimum of 30. Assume distinct parties with 1,000 atoms each, valid live orders and authority, disabled guards and sufficient window capacity. With royalty 7, the §5 example leaves buyer 880, seller 1,093, issuer 1,007 and broker 988. The broker pays 32 and receives 20. Enabling the buyer guard prevents this settlement even with an unguarded broker.

### Quote, sign, submit, confirm

1. **Quote.** Send source, operation JSON and optionally a positive sequence to `nft_fee_quote`. If omitted, the node selects the next sequence accounting for pending transactions. It normalizes transfer terms, clears the issuer when `due` is zero and iterates until the fee is sufficient. The quote reports headroom after both fees but cannot establish transferability.
2. **Select the signer.** Use the account profile below. Check issuer terms separately from the default network fee cap of 100,000 atoms.
3. **Check the signed size.** The quote uses the genesis ordinary scheme and a placeholder without root business or everyday intent. A larger witness can raise the minimum fee.
4. **Submit.** Send signed NFT transaction JSON to `mempool_submit_signed_nft_transaction`. Admission checks domain, limits, pending ID and signer sequence conflicts, prechecks the fee and simulates execution at the next height before appending.
5. **Confirm.** Inspect `receipts` and `account_tx` and reconcile accepted changes with `nft_info`. For escrow use `escrow_fee_quote` and `mempool_submit_signed_escrow_transaction`. For fungible offers only use `offer_fee_quote` and `mempool_submit_signed_offer_transaction`.

| Signing path | Inputs and checks |
|---|--- |
| Legacy WASM and SDK | `wallet_sign_nft_transaction` or `wallet_sign_nft_transaction_fields` accepts a backup and quote or explicit fields. The legacy SDK checks backup chain ID, source, positive fee and sequence. The appointed variant checks genesis and version and requires a positive epoch. Both sign and self-verify. |
| Option D | `root_wallet_sign_everyday_tx` takes backup, key epoch, family `nft` and unsigned JSON. This binding selects SHA3-384. The SDK accepts an explicit chain hash, validates the prepared intent and canonical destinations, and also supports `escrow` and `offer`. The CLI exposes `postfiat-root-account sign nft`. |

**For all four NFT actions**, use `nft_fee_quote` with `source`, `operation_json` and optional `sequence`, then `mempool_submit_signed_nft_transaction` with `signed_nft_transaction_json`. Quote normalization passes the order through with zero direct transfer charge. It does not price the royalty, check the order book or promise settlement. Verify the returned action and original order IDs before signing.

### Ownership and history projections

`nft_info` returns `found` and an optional record with `burned` and decoded flags. For live ownership require `found && !burned`. List tokens by owner with `account_nfts` or by issuer and optional collection with `issuer_nfts`. Both exclude burns unless `include_burned` is set.

Pages sort by ascending NFT ID and include only IDs strictly greater than the 96-lowercase-hex cursor. The limit defaults to 100, caps at 500 and rejects zero. `total_count` precedes cursor filtering and `nft_count` gives page length. Follow `next_cursor` when truncated and reconcile at a consistent ledger state.

NFT history rows carry block height, transaction index, ID, kind, fee, sequence, NFT ID and optional acceptance/code. Mint projects issuer → owner, transfer `from` → `to` and burn owner → owner, even for issuer burn. For every `nft_offer` action both addresses are the signed source. The row has no fungible offer ID, issuer, transfer fee or collection flags. All four kinds show zero amount. The NFT query projection `NftReport` omits the order vector. Retain accepted create IDs and resolve signed actions in block order, accounting for expiry and clearing. Check ownership and balances independently. A broker row alone cannot identify buyer, seller or proceeds. Inspect the signed operation for burn authority. Pending and rejected rows cannot establish title.

Escrow finish also projects zero amount, with the recipient as signer. Read principal from `escrow_info` and fills from offer receipts.

## 10. NFT protobuf and signed metadata

`postfiat.nft.v1` defines content and provenance. The signed operation in §9 remains the transaction payload. The Python package carries the same proto3 schema.

### Field register

Read each entry as `tag field:type`. An omitted type means string. `B` denotes bytes, `U` uint32, `L` uint64, `C` the imported `IpfsCidRef` and `[]` a repeated field. Other names refer to declared messages or enums. The register describes protobuf fields independently of the wallet’s JSON hex encoding.

| Message | Fields in tag order | Declaration |
|---|---|---|
| `IpfsCidRef` | `1 cid_bin:B` `2 byte_length:L` `3 multibase_cid` | `proto/postfiat/message/v1/message.proto` |
| `ContentHash` | `1 uri` `2 algorithm:HashAlgorithm` `3 digest:B` `4 byte_length:L` | `proto/postfiat/nft/v1/metadata.proto` |
| `MediaAttachment` | `1 uri` `2 cid:C` `3 mime_type` `4 role:MediaRole` `5 width:U` `6 height:U` `7 byte_length:L` `8 sha3_384_digest:B` `9 encrypted:bool` | `proto/postfiat/nft/v1/metadata.proto` |
| `Attribute` | `1 trait_type` `2 value` `3 display_type` | `proto/postfiat/nft/v1/metadata.proto` |
| `CollectionRef` | `1 collection_id` `2 issuer_account` `3 name` `4 description` `5 external_url` | `proto/postfiat/nft/v1/metadata.proto` |
| `OriginProvenance` | `1 source_chain` `2 nftoken_id` `3 original_issuer` `4 original_owner` `5 original_uri` `6 mint_tx` `7 mint_ledger_index:L` `8 retirement_mode:RetirementMode` `9 burn_tx` `10 burn_ledger_index:L` `11 claim_cid:C` `12 claim_hash:B` `13 burn_proof_bundle_cid:C` `14 migrated_serial:L` | `proto/postfiat/nft/v1/metadata.proto` |
| `NftMetadata` | `1 schema_version:U` `2 name` `3 description` `4 image` `5 image_cid:C` `6 media:MediaAttachment[]` `7 attributes:Attribute[]` `8 collection:CollectionRef` `9 content_hashes:ContentHash[]` `10 prompt_digest:B` `11 license` `12 external_url` `13 origin:OriginProvenance` `14 extensions:map<string,string>` | `proto/postfiat/nft/v1/metadata.proto` |
| `MigrationClaim` | `1 schema_version:U` `2 target_chain_id` `3 source_chain` `4 nftoken_id` `5 old_owner` `6 new_owner_account` `7 target_collection_id` `8 migration_issuer_account` `9 migrated_serial:L` `10 retirement_mode:RetirementMode` `11 cutoff_ledger_index:L` `12 claimed_at_unix_ms:L` `13 allowlist_cid:C` | `proto/postfiat/nft/v1/metadata.proto` |
| `PinOnlyProvenance` | `1 schema_version:U` `2 target_chain_id` `3 claimant_account` `4 origin:OriginProvenance` `5 old_wallet_signature_hex` `6 recorded_at_unix_ms:L` | `proto/postfiat/nft/v1/metadata.proto` |
| `MessageHeader` | `1 protocol_version:U` `2 chain_id` `3 schema_name` `4 schema_id:U` `5 kind:ContentKind` `6 visibility:Visibility` `7 body_encoding:BodyEncoding` `8 cipher_suite:CipherSuite` `9 sender_account` `10 created_at_unix_ms:L` `11 task_id` `12 thread_id` `13 context_id` `14 reply_to_cid:C` `15 payment_ref:FastPayPaymentRef` `16 x402_receipt:X402PaymentResponse` `17 sender_key_epoch:L` | `proto/postfiat/message/v1/message.proto` |
| `Envelope` | `1 version:U` `2 header_bytes:B` `3 encryption_header_bytes:B` `4 body_bytes:B` `5 signature_algorithm:SignatureAlgorithm` `6 sender_pubkey:B` `7 signature:B` | `proto/postfiat/message/v1/message.proto` |

Each NFT enum reserves `UNSPECIFIED=0`. `RetirementMode` assigns 1 to burn-first and 2 to pin-only. `HashAlgorithm` assigns 1 to SHA3-384 and 2 to SHA2-256. `MediaRole` assigns 1–6 to primary image, thumbnail, animation, audio, document and encrypted prompt, in order.

### WASM encoding rules

The encoder omits zero varints, false and empty byte or string values. It preserves repeated order and writes extension entries in UTF-8 key order (key 1, value 2). Metadata requires version 1 and a nonblank name.

Binary CIDs must be 36 bytes, supplied media and prompt digests 48 bytes and an origin claim hash 32 bytes. The `ContentHash` encoder decodes hex without enforcing an algorithm-specific length. Claim encoding requires nonempty fields 2–8, computes or checks the migrated serial and accepts only retirement modes 1 and 2.

### Raw envelope binding

The legacy helpers emit public `pf.nft.metadata.v1` (400) or `pf.nft.claim.v1` (401). They encode header tags 1–10 with kind 13, protocol/version 1, public visibility 1, protobuf 1 and cipher suite NONE (1). To construct the signature preimage, use an empty public encryption header and define `frame(x) = BE32(len(x)) || x`.

```text
"postfiat-l1-v2/message-envelope/v1" || 0x00 || BE32(1)
|| frame(header_bytes) || frame(encryption_header_bytes) || frame(body_bytes)
```

**Legacy signatures.** The helpers sign and self-verify with ML-DSA-65 (algorithm 1) using the envelope domain as context. Check the supplied collection issuer or the claim’s target chain and new owner against the backup. Limit signed envelopes to 1 MiB.

**Option D signatures.** `root_wallet_sign_envelope_mldsa87` uses algorithm 2, the same preimage and an **empty** signature context. The helper requires a positive signing epoch, a canonical sender and a matching header epoch if nonzero. Although the helper tolerates zero, the Option D schema requires tag 17 ≥ 1. The verifier must bind the signer to the appointed key. Self-verification alone cannot establish appointment.

**Content identifiers and hashes.** Compute CID bytes as `01 55 12 20 || SHA-256(raw_envelope)`. Append their unpadded lowercase base32 encoding to `ipfs://b`. Set `metadata_hash` to lowercase hex SHA3-384 of the entire signed metadata envelope. The burn memo uses SHA-256 of the signed claim envelope. Neither digest uses `H`.

**Verification.** Use the original bytes. The legacy verifier checks size, optional expected digest, version, empty encryption header, algorithm 1, derived sender, signature, schema name, public visibility and header sender. Callers must compare the returned CID to the expected CID and inspect chain, body, collection and media. This verifier cannot validate algorithm 2.

## 11. ZOZ and legacy profile NFTs on Option D

**Stop before any source burn unless the target mint is demonstrably admissible at its execution height.** The proposed serial has bit 63 set and the proposed owner is the mapped holder. The schedule at signing time cannot guarantee either condition at execution.

| Target at execution | Ordinary mint outcome | Relay decision |
| --- | --- | --- |
| Before scaling | High bit and nonissuer owner are permitted subject to §§2–5, including ID uniqueness, valid destination, issuer signature, fee and reserve. | Require proof of destination control and a usable pre-activation delivery window. Stop if activation could intervene. |
| Scaling active, proposed serial | `nft_migrated_serial_reserved` precedes the owner check. | Stop. No import operation exists. |
| Scaling active, replacement low serial and different mapped owner | Even a fresh serial with the planned transferable flags fails `nft_mint_requires_consent`. | Stop. Changing the serial alone cannot repair delivery. |

The migration plan would need explicit approval for a new ID mapping with issuer self-mint and a subsequent permitted transfer, or a protocol change admitting imported IDs and owners. Neither alternative is authorized here. Signed claims and owner maps cannot waive either check. The historical procedures below remain conditional on this gate.

### Inventory at the 2026-12-09 audit

The migration plan and handoff report Task Node #513, a 195-item dry run and outstanding owner signatures. The counts and relay procedures below describe that audit. They establish neither current relay behavior nor live completion.

| Legacy owner prefix | Minted on devnet-2 | Pending burned claim | Live on `postfiatd` |
|---|---:|---:|---:|
| `rsS2Y6` | 111 | 1 | 2 |
| `rBTYXw` | 75 | 0 | 2 |
| `rPo8Gk` | 7 | 0 | 14 |
| `rKF7zT` | 1 | 0 | 182 |
| **Total** | **194** | **1** | **200** |

At ledger 8,738,930 the four accounts had 400 historical mints and 200 burns. Five burns fell outside the relay, leaving **195 owed**. All 195 have claim references, but only 194 have complete prior mint and validated burn fields. The historical burns at ledgers 8,479,845–8,508,113 predate the cited node’s retention floor. A missing historical transaction cannot prove retirement.

### Carry-over of retired tokens

1. **Bind the four destinations.** For `postfiat-testnet-1`, the relay’s `pf.nft.owner_map.v1` maps each XRPL-derived `postfiatd` account `oldOwner` (`r…`) to `devnet2Owner` (`pf<40-hex>`) and `testnet1Owner` (`pf<64-hex>`). The NFT protobuf schema has no such message. Require `oldOwnerProof` (secp256k1/Ed25519 or the documented devnet-2 ML-DSA-65 alternative) and `testnet1EverydayProof` against the appointed ML-DSA-87 key at epoch ≥ 1. Address padding cannot establish control.
2. **Carry each retired item once.** Use the prior relay ledger and pinned claims and metadata. Never burn again. For the pending `claim_signed_and_pinned` item `000900001AC6A764943186E674E435913720328C4F621CF56731347600085FDB`, verify the pinned claim, confirm absence from the old inventory and recover the profile metadata. Keep this evidence separate from the 194 validated burn records.
3. **Derive the serial.** Hash the concatenation of `"postfiat.nft.migrated_serial.v1\0"`, `"postfiat-legacy-xrpl"`, one zero byte and the ASCII-uppercase NFTokenID text using SHA3-384. Read the first eight bytes as a big-endian integer and set bit 63. The pending ID yields `10324154210382092850`.
4. **Recompute the NFT ID** using §2 with the target chain, new Option D issuer and `TASKNODE-PROFILE-V1`. Preserve origin, claim, burn evidence and image digest. Include available `prior_chain_id`, `prior_nft_id`, `prior_mint_tx_hash` and `prior_owner_devnet2` in extensions.
5. **Settle only if the target rules permit the serial and owner.** The plan calls for re-signed pinned metadata, `flags=1`, `collection_flags=0`, `issuer_transfer_fee=0` and a separate `relay-ledger-testnet-1.json`. The issuer’s appointed key signs the quoted mint. After submission, reconcile receipts and `nft_info` across validators.

### Opt-in migration of live tokens

The plan allows a bounded opt-in window (`NFT_MIGRATION_OPEN=true`) for the **200 live tokens** and calls for permanent closure afterward. Its exit criterion is confirmation of owed and elected migrations across six validators. The handoff leaves execution pending.

- **Burn-first proposal, blocked under scaling.** Check that the mint ledger precedes the signed allowlist cutoff. Persist and pin an ML-DSA-87 claim before the source burn, bind its hash in the burn memo and verify that the burn account is the old owner. Require validated retirement before target mint.
- **Pin-only.** Record provenance with `pf.nft.provenance.v1` without creating a live migrated token.

## 12. Standards comparison and design trade-offs

Post Fiat represents NFTs as protocol-native ledger objects. The account profile determines post-quantum signing authority. Legacy accounts use ML-DSA-65 and Option D initially uses appointed ML-DSA-87 keys (§3). The comparisons below describe how to interpret those objects across systems.

### XRPL XLS-20

[XRPL native NFTs](https://xrpl.org/docs/concepts/tokens/nfts) and Post Fiat both record ownership on the ledger. Translate each permission individually. Copying the integer flag word changes its meaning.

| XRPL behavior | Post Fiat v1 boundary and consequence |
|---|---|
| [NFTokenMint](https://xrpl.org/docs/references/protocol/transactions/types/nftokenmint), authorized minter, 32-bit `NFTokenTaxon` and issuer sequence | Only the issuer signs mint. An issuer-scoped text collection and explicit serial permit deterministic ID calculation. No `AuthorizedMinter` grant. `crates/types/src/transactions_mempool_receipts.rs` |
| [NFToken flags](https://xrpl.org/docs/references/protocol/data-types/nftoken) and [NFTokenBurn](https://xrpl.org/docs/references/protocol/transactions/types/nftokenburn) | XRPL calls the ledger bits `flagBurnable` (1), `flagOnlyXRP` (2), `flagTransferable` (8), `flagMutable` (16). The labels `lsfBurnable`, `lsfOnlyXRP`, `lsfTransferable` and `lsfMutable` are not Post Fiat constants. Post Fiat bit 1 enables transfer, 2 permits gated issuer burn. A collection can veto even owner burn. There is no issuer transfer exception, XRP-only sale mode or mutable URI. `crates/types/src/core_chain.rs` |
| URI and `TransferFee` | Both cap URI at 256 bytes. XRPL supports mutable tokens and secondary-sale fees in 1/100,000 units up to 50%. Post Fiat stores a fixed URI and digest plus an absolute fee. This needs no price oracle and charges gifts too. `crates/execution/src/nft_escrow_asset_execution.rs` |
| [NFTokenPage](https://xrpl.org/docs/references/protocol/ledger-data/ledger-entry-types/nftokenpage) packs up to 32 tokens and affects owner reserve per page | Keyed tokens and used IDs avoid page splits. Mint expansion is charged once, with no page reserve release on burn. `crates/execution/src/fees_offer_planning.rs` |
| [NFTokenCreateOffer](https://xrpl.org/docs/references/protocol/transactions/types/nftokencreateoffer) supports bids, asks, restricted destination, Ripple-epoch expiration and a zero-XRP gift ask | Native offers use positive PFT atom prices and block expiry. There is no restricted buyer field. |
| [NFTokenCancelOffer](https://xrpl.org/docs/references/protocol/transactions/types/nftokencanceloffer) and [NFTokenAcceptOffer](https://xrpl.org/docs/references/protocol/transactions/types/nftokenacceptoffer), direct acceptance or broker matching bid and ask for a spread | Maker cancellation, direct acceptance and broker matching use the signed action in §5. |
| [XRPL EscrowCreate](https://xrpl.org/docs/references/protocol/transactions/types/escrowcreate) uses ledger time and PREIMAGE-SHA-256 Crypto-Conditions, a separate payment facility | Post Fiat v2 uses a domain-separated SHA3-384 text commitment and block heights. A height gives deterministic replay but no fixed elapsed-time guarantee. Neither object is an NFT sale instruction. `crates/execution/src/nft_escrow_asset_execution.rs` |

### EIP-721

[ERC-721](https://eips.ethereum.org/EIPS/eip-721) specifies an Ethereum contract interface including ERC-165. Post Fiat offers some equivalent ownership properties but does **not** implement ERC-721. Native transfers have no receiver callback for reentrancy and no standing NFT approval that a phishing transaction could obtain to drain a collection.

| ERC-721 surface | Native mapping and limitation |
|---|---|
| Unique `uint256 tokenId` per contract, `ownerOf` | A 384-bit chain-bound ID has one owner field. Require `found && !burned` before returning ownership. Do not truncate IDs or treat the retained burn owner as current. `crates/node/src/lifecycle_queries.rs` |
| Zero address and `balanceOf` | Mint and transfer require existing accounts. No Ethereum zero-address sentinel or explicit all-zero root digest exclusion exists in the canonical syntax. Use live `account_nfts.total_count`. This query validates text and does not reproduce Ethereum reverts. `crates/node/src/lifecycle_queries.rs` |
| `transferFrom`, `approve`, `getApproved`, `setApprovalForAll`, `isApprovedForAll` | Only the current owner authorizes transfer. There is no token delegate or standing NFT operator permission to phish. Account-level key compromise and deceptive individual signatures remain risks. `crates/execution/src/nft_escrow_asset_execution.rs` |
| `safeTransferFrom` and `onERC721Received` | The protocol invokes no EVM contract, so a receiver cannot reenter the transfer path. The trade-off is no receiver acknowledgment or check that the holder can later move the asset. `crates/execution/src/nft_escrow_asset_execution.rs` |
| Optional metadata and enumeration | `metadata_uri` and digest support a `tokenURI`-like read. Neither JSON metadata nor `name`/`symbol` methods are mandatory. Clients can enumerate by owner or issuer using cursors. No contract `totalSupply`, `tokenByIndex` or `tokenOfOwnerByIndex` interface. `crates/node/src/lifecycle_queries.rs` |
| `Transfer`, `Approval`, `ApprovalForAll` | Accepted receipts and indexed transaction rows trace mint, transfer and burn. No EVM logs, zero-address event convention or approval lifecycle. A fixed issuer payment and hash-locked fungible escrow are Post Fiat features outside the ERC-721 core. `crates/node/src/block_finality.rs` |

## 13. Security and threat model

| Threat | Required interpretation or client action |
|---|--- |
| Replay or stale quote | Recheck domain, current appointment and counter. Handle `wrong_chain`, `wrong_genesis`, `bad_signature`, `bad_sequence`, `fee_too_low` and `below_account_reserve` before relying on a receipt. |
| Counterfeit collection or substituted media | Display issuer with collection ID. Compare the signed raw envelope, CID and each asset digest. A valid mint alone cannot authenticate downloaded media or ensure availability. |
| Lost or exposed fulfillment | Use unpredictable text and a cancellation height. Legacy conditions disclose the match value. V2 finish reveals the preimage in signed fields and still requires the recipient's signature. |
| Stale book or revoked asset rights | Recheck expiry, eligibility and receipt fills. An open row does not guarantee execution. A permitted clawback can terminate a lock. |
| Double migration or wrong destination | Check both owner proofs and prior evidence, preserve the old ledger and reconcile target IDs. A deterministic serial alone proves neither title nor retirement. |

### Test coverage at the pinned revision

These fixtures describe expected behavior at the pinned revision. Deployment and live migration require separate evidence.

| Fixture | Assertions to reproduce |
|---|--- |
| Direct and brokered sales | In `nft_offer_signed_atomic_direct_and_brokered_delivery` inspect settlement and order clearing. Use `nft_offer_commitment_binds_price_and_removal` for commitment changes. |
| Mint and transfer | Check owner and issuer queries, rejection of a non-owner at admission, fee normalization, the exact 7-atom credit and updated owner lists. |
| Burn and collection locks | Check legacy burned filtering and replay, plus keyed deletion and serial retention. A transfer lock blocks both quote and admission. |
| Issued escrow | Open with 35. Finish leaves balances of 55 and 35 on a supply of 90. Check four-block replay and finality. |
| Two-leg template | Both fungible escrows reach `finished`, each with its own finish receipt. |
| Offer cancel and cross | Cancellation clears the reserve on a resting 60/30 offer. The crossing fixture checks one estimated cross, no taker reserve, a filled maker and 60/40 conservation. |
| Mixed admission | A transfer that would run before its required asset sequence fails `bad_sequence` and leaves the pool unchanged. |
| NFT rejection paths | Replay, post-burn transfer, fee mismatch, policy conflict, duplicate and nontransferable token. |
| Scaling | Backfill, issuer burn, tombstone, lock guard, reserved bit and error ordering. |
| Escrow security | Digest shape, wrong/empty fulfillment, expiry equality, legacy replay and activation across open locks. |
| DEX and custody | Integer skips, fill cap, residual, capacity and reserve rejection, prune and bounded clawback. |
| Native reserve boundaries | For both native locks, a balance at the floor succeeds and one atom below fails. |
| Escrow cancellation | Replay, early finish, bad fulfillment, closed state and early cancellation. |
| Signing | Canonical mint bytes, legacy tamper checks, wallet lock guard, ordinary lifecycle and generic Option D envelope checks. |

## 14. Ownership and settlement decisions

Read a token as a tuple of identity, live status, current authority and cost
of disposal. A listing alone proves none of these at settlement height.

| Decision | Execution check | Consequence |
| --- | --- | --- |
| Can a third party mint to this holder? | Keyed mint checks issuer equality. | Reject third-party minting. |
| Who pays to move it? | `nft_transfer_issuer_fee_terms` waives the fee for a transfer **from** the issuer. The transfer branch checks flags, declared terms, available balance and reserve before assigning ownership. | Returning it **to** the issuer has no corresponding waiver. The fee is an absolute amount, even on a gift. |
| Who owns a burned ID? | Keyed burn deletes the record. | No live owner. The serial remains unavailable. |
| Can a buyer condition payment on receipt? | `apply_nft_offer` settles on the same trial ledger. | Acceptance and broker settlement transfer ownership and pay atomically. |

`crates/node/src/tests/asset_nft_offer_tests.rs` exercises the fee path in
`nft_fee_quote_mempool_batch_replay_and_account_tx_flow` and flags in
`nft_collection_policy_flags_flow_through_rpc_account_tx_and_mempool`.
Use an accepted ask or bid for buyer consent on a burn-locked token. Neither a listing nor a separate payment transfers title.

An evolving deed also needs a separately authenticated revision history.
Changing a URI target cannot update the committed digest.

## Appendix: Source Traceability Index

Paths below start at `crates/` at the source revision above. The symbols identify the entry points, including branches compiled only for the root account profile.

| Section | Source | Symbols to inspect |
| --- | --- | --- |
| §§1–2 | `execution/src/nft_escrow_asset_execution.rs` | `nft_scaling_v1_active`, `asset_gate_v1_active`, `dex_fill_budget_v1_activation_height`, `migrate_nfts_to_keyed_state_if_needed` |
| §2 | `types/src/market_nav_asset_types.rs` and `node/src/state_commitment.rs` | `nft_id`, `NftDefinition`, `NftOffer`, `validate_nft_state` and `append_nft` |
| §§3–4 | `execution/src/entrypoints.rs` and `execution/src/fees_offer_planning.rs` | `execute_nft_transaction_inner`, `check_guarded_debit`, `meter_native_debit`, `minimum_nft_transaction_fee_for_ledger`, `nft_transaction_state_expansion_fee` |
| §3 rejection | `execution/src/rejected_fee_claim.rs` | `rejection_code_is_fee_claimable`, `claim_rejected_nft_transaction_fee`, `claim_rejected_escrow_transaction_fee`, `claim_family_fee` |
| §5 | `execution/src/nft_escrow_asset_execution.rs` and `execution/src/nft_offers.rs` | `apply_nft_operation`, `nft_transfer_issuer_fee_terms`, `apply_nft_offer` |
| §§6–8 | `execution/src/nft_escrow_asset_execution.rs` and `execution/src/fees_offer_planning.rs` | `apply_escrow_operation`, `lock_issued_asset_for_escrow`, `refund_issued_asset_escrow_to_owner`, `plan_offer_matches`, `apply_offer_fills` |
| §9 bytes | `types/src/transactions_mempool_receipts.rs` | `NftOfferAction`, `NftOfferOperation`, `NftTransactionOperation::signing_bytes`, `UnsignedNftTransaction::business_signing_bytes`, `SignedNftTransaction::tx_id_preimage_bytes` |
| §9 RPC | `node/src/lifecycle_queries.rs`, `node/src/rpc_dispatch.rs`, `node/src/block_finality.rs` | `normalize_nft_fee_quote_operation`, `nft_fee_quote`, `submit_signed_nft_transaction_json_to_mempool`, `nft_report`, `account_tx_rows_for_transparent_batch` |
| §§10–11 | `wallet_wasm/src/nft_signing.rs` | `build_nft_mint_operation`, `encode_nft_metadata_proto`, `verify_signed_public_nft_envelope`, `compute_nft_migrated_serial` |
| §§12–14 | `execution/src/train_a_regression_tests.rs` and `node/src/state_commitment.rs` | `nft_offer_signed_atomic_direct_and_brokered_delivery` and `nft_offer_commitment_binds_price_and_removal` |

## Appendix: Academic Literature & Standards

1. [XRPL XLS-20 Non-Fungible Token Architecture](https://xrpl.org/docs/concepts/tokens/nfts) — XRPL Foundation (2024). See [NFTokenAcceptOffer, Brokered vs. Direct Mode and Execution Details](https://xrpl.org/docs/references/protocol/transactions/types/nftokenacceptoffer#brokered-vs-direct-mode).
2. [EIP-721: Non-Fungible Token Standard](https://eips.ethereum.org/EIPS/eip-721#specification) — William Entriken, Dieter Shirley, Jacob Evans, Nastassia Sachs (2018).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Match signed NFT prices | Direct and brokered settlement with maker cancellation | `apply_nft_offer` | Flat issuer fee, native PFT only |
| [2] Unique owner and transfer authorization | Issuer-only keyed mint, burn cleanup and serial tombstone | `crates/execution/src/nft_escrow_asset_execution.rs` · `apply_nft_operation` | No ERC-721 ABI or contract receiver callback |
