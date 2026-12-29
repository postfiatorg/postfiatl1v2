# FastPay and FastSwap on Post Fiat

> **[FastPay v2](fastpay-v2.md) replaces this document.** It describes FastPay as it runs until version 2 starts.

**Version** v1.5 · **Date** 2026-12-13 · **Baseline** [public/main at db159c4e1](https://github.com/postfiatorg/postfiatl1v2/tree/db159c4e1ab2c84f4ade3bad07a0671ba6effac1)

## Decision brief

**FastPay** lets one owner pay from coins already set aside. One round trip to a quorum can certify the order before a block. A second trip can collect signed receipts for local application. On the root-key profile the recipient can spend the new coin only after a certified block records it. A merchant who needs spendable funds should check that block (§§1–2).

**FastSwap** lets two owners exchange prefunded assets. Its three committee rounds lock the inputs, decide the trade and attest to the effects. A successful trade changes lane balances. Redeeming an exit claim changes the primary ledger (§3).

**Read the chain settings first.** Option D is the root-key account profile. Its recovery **rules**, filing **format** and record **pruning** have separate switches. Check the activation heights for the chain you use (§6.1). Numbered source lines refer to the pinned baseline. Redemption v1 and FastSwap handoff references use function names in the updated tree. The timing records in §4 describe earlier runs.

| Decision from the December 6 brief | Implemented rule at this revision | Consequence |
|---|---|---|
| 1 · Change a key or guard | Check the current epoch for a vote and the epoch at the signed start for a certificate (§6.4). | Rotation cannot revoke a valid earlier certificate. After redemption v1 activates, missing close no longer forfeits the claim. |
| 2 · Guard spending | A guarded wrap needs the root. An ordinary FastPay spend uses the everyday key (§6.2). | Limit what you wrap to what you can risk under the online key. |
| 3 · Size the committee | With compact recovery active, the root profile permits **25 validators, quorum 17** (§6.3). | The same cap constrains validator admission. |
| 4 · Retain evidence | Keyed rows share a certificate body. Governed pruning can retire terminal records (§5). | Save the signed evidence you need for audit. A live lookup can disappear. |
| 5 · Retire ML-DSA-87 | Stop new lane signing. Preserve the terms of a timely finalized reveal (§6.5). | Cold recovery cannot take a reserved version. |
| 6 · Bound an order | Compact recovery allows **64 inputs**. File a verified quorum of signatures (§6.3). | All 25 replies need not fit even when 17 do. |

## 1. What a payment or a swap gets you

| Evidence | What it proves | What to do with it |
|---|---|---|
| FastPay certificate | Distinct committee members approved the same owner-signed order. Within one committee, two conflicting orders cannot both reach quorum under the fault and locking assumptions below. | Keep the order and votes. Check the committee, versions and deadlines before relying on recovery. |
| FastPay apply receipt | One signer recorded that certificate and its local result. A non-signing holder may report `Held`. | Count only signed, matching replies from distinct members. Check the domain, epoch, lock, order, certificate and terminal-state digest. |
| Certified FastPay settlement | The block includes the direct effect or accepts the recovery confirmation. | Check the resulting output or account credit. A reveal receipt leaves a decision outstanding. A confirmation receipt settles the payment. |
| FastSwap Confirm EffectsQC | A quorum attested to the effects of the agreed trade. | Match the intent, LockQC, Confirm DecisionQC and resulting effects. Use the exit process to return funds to the primary ledger. |

The FastPay checks are in `crates/execution/src/owned_transfer_recovery.rs:791-853`, `crates/node/src/fastpay_recovery_node.rs:2955-3005` and `crates/node/src/fastpay_recovery_node.rs:3388-3414`. Block settlement and swap evidence are traced in §§2–3.

**Quorum arithmetic.** For `n` validators, tolerate `f = floor((n−1)/3)` faults and require `q = n−f = floor(2n/3)+1`. This is `2f+1` when `n = 3f+1`. Six members need **five**, even though `f = 1`. Two quorums share at least `2q−n` members, more than `f`. With authentic keys and durable, exclusive votes, at least one honest member would have to sign both conflicting orders. The calculation assumes the same roster throughout. See `crates/types/src/fastpay_recovery_types.rs:361-363`, `crates/node/src/fastpay_committee_prepare.rs:18-35` and `crates/node/src/consensus_artifacts.rs:6285-6319`.

**Release before a block.** An apply quorum gives a merchant an additional safeguard while the effect remains eligible. A voter rejects a proposal omitting its own eligible effect. This protects the merchant only if every block quorum intersects the receipt signers in an honest voter. A node following an already certified block can roll back an omitted local effect. Check roster overlap and expiry, or wait for settlement. See `crates/node/src/account_block_budget.rs:209-255`, `crates/node/src/block_replay_wallet.rs:3752-3786` and the minority-omission case in `crates/node/src/tests/fastpay_payment_safety.rs:3475`.

## 2. FastPay rules on main

### 2.1 From deposit to certificate

1. **Wrap.** A signed deposit in a block debits the source and creates an owned object. Execution checks authorization, sequence, expiry, positive amount and fee, available funds and object capacity. The default path wraps PFT. With `new-devnet-accounts` and root accounts, an issued deposit debits the issued balance and pays the fee in PFT. Under committee rules v1, deposits stop if no present or future committee can admit orders. See `crates/execution/src/owned_transfer.rs:1503-1525`, `crates/execution/src/owned_transfer.rs:1610-1672` and `crates/execution/src/fastlane_primary.rs:223-243`.
2. **Choose inputs.** Each ID appears once at its exact version and must belong to the signer. For PFT, inputs equal outputs plus fee. An issued transfer balances one issued principal separately from native fee inputs and change. An unwrap credits an account and can mint change. See `crates/execution/src/owned_transfer.rs:925-1001` and `crates/execution/src/owned_transfer.rs:1100-1181`.
3. **Reserve and vote.** Send the same signed v3 order to committee members in parallel. Each checks the domain, derived lock ID, policy, heights, owner and resources. Before returning a vote the node records the reservation for each input version. When a registered signer is used, its guard also records the claim before signing. See `crates/execution/src/owned_transfer_recovery.rs:344-371`, `crates/node/src/fastpay_recovery_node.rs:2654-2738` and `crates/node/src/validator_signer_guard/fastpay.rs:1-4,616-659`.
4. **Verify the certificate.** Verify the owner and count valid votes against the order's committee. Unknown and duplicate identities invalidate the certificate. The committee uses one suite, ML-DSA-65 on the legacy path or ML-DSA-87 on the root path. See `crates/types/src/fastpay_recovery_types.rs:278-292`, `crates/execution/src/owned_transfer.rs:422-425`, `crates/types/src/validator_profile.rs:224` and `crates/execution/src/owned_transfer_recovery.rs:400-442`.

**What the signatures cover.** The transfer and unwrap use separate signing prefixes. Each binds the lock ID and the preimage used to derive it. That preimage includes chain, genesis, protocol, registry, committee epoch, all three heights, input versions, disposition, fee, nonce, memos and the owner epoch when present. See `crates/types/src/fastpay_recovery_types.rs:2040-2122` and `crates/execution/src/owned_transfer_recovery.rs:22-38`.

**Vote order.** Sorting by validator ID makes the digest independent of arrival order. Proposal comparison accepts a permutation of the same votes. Changing a signer or signature is a different witness. Replay preserves the block's actual order. See `crates/execution/src/owned_transfer_recovery.rs:1172-1219`, `crates/types/src/fastpay_recovery_types.rs:1865-1897` and `crates/node/src/tests/fastpay_vote_order.rs:333-382,802-840`.

### 2.2 Apply and anchor

A validator applies the certificate locally, retains the fence and the prior objects needed for rollback, then returns its response. A **fence** records the lock's outcome and the input versions it consumed. The direct fence's reference height is the signed start. The actual anchor is the certified block that first carries the effect. See `crates/node/src/fastpay_recovery_node.rs:3345-3385,3551-3608` and `crates/node/src/block_replay_wallet.rs:3789-3835`.

On the root profile, the parent must already contain the inputs. The parent height must lie in `[valid_from_height, expires_at_height]`. A payment expiring at 110 can therefore anchor directly in block 111. Consensus v2 commits to the payload, receipts and FastPay effects. The node refuses to sign a spend of a provisional output. See `crates/execution/src/owned_transfer_recovery.rs:284-341`, `crates/node/src/consensus_v2_finality.rs:772-802` and `crates/node/src/fastpay_recovery_node.rs:2571-2589`.

### 2.3 Recover a missed payment

**Redemption v1.** Governance schedules a positive future block with `fastpay_redemption_v1_activation_height`. The earliest ratified height wins. The switch applies at execution, including to older orders whose inputs remain live. It leaves signing, direct anchoring and the signed order format unchanged. Anyone holding the complete certificate can submit the existing recovery reveal to L1 without the original proposer or a fresh owner signature.

For expiry 110 and close 120, the web wallet can submit at tip 110 for block 111. Blocks 111–119 retain a verified reveal. Request confirmation at 120 or later with `submitted_at_height` equal to the executing block. **From block 120 onward**, an unfiled certificate presented under redemption v1 settles in the filing block, without allocating a reveal row. Check for `fastpay_recovery_confirmed`. A rejected filing leaves the ledger unchanged.

`redeem_fastpay_certificate` in `crates/execution/src/owned_transfer_recovery.rs` verifies the original committee, owner, signed window and quorum through the ordinary recovery settlement checks. The verification height is the signed expiry. The fee rule follows the signed start. Execution checks current ownership, exact versions, fences, applicable suite and asset restrictions, conservation and capacity. It records the real decision height and rejects repeat spends. No past consumption or cancellation is reversed.

**Historical replay.** With the switch absent or before activation, a reveal at or after close fails. Root accounts select recovery v2, other chains use their recovery-v2 height. Redemption v1 uses v2 reveal selection on both profiles. See `execute_fastlane_primary_transaction_with_policy` in `crates/execution/src/fastlane_primary.rs`.

**Recovery v2** records a reveal, then resolves the lock by confirmation or cancellation.

- **Reveal.** Verify the certificate. On the default node path a verified repeat of the same lock and order returns the retained reveal even at capacity. The explicit pricing policy rejects repeats (§10). If historical rows contain several signer subsets, the decision sorts by order and then certificate digest, keeps one per order and rejects conflicting orders for the lock. See `crates/execution/src/owned_transfer_recovery.rs:2372-2436,2507-2508`.
- **Confirm.** Authenticate the request, including retries. A matching reveal settles using the recorded certificate. An overlapping reveal for another lock blocks cancellation. See `crates/execution/src/owned_transfer_recovery.rs:2477-2500,2507-2545`.
- **Cancel.** Recheck the owner and order, then verify the cancellation evidence. Cancellation advances the inputs' versions while preserving owner and value. A cancel attestation itself locks the inputs. Neither an attestation nor expiry alone releases them. See `crates/execution/src/owned_transfer_recovery.rs:1384-1399,2546-2601` and `crates/node/src/fastpay_recovery_node.rs:2841-2847,2925-2953`.

**Cancellation under redemption v1.** A quorum must reserve the inputs exclusively for cancellation. The wire lock stays unchanged. Signers and verifiers derive the reservation by hashing the lowercase order lock text under `postfiat.fastpay.cancel-reservation.v1`. A prior vote for that payment conflicts with this reservation. The latest started committee witnesses cancellation only if all started rosters and thresholds match. A roster change without a lock handoff can stall cancellation. Empty evidence and historical same-lock attestations cannot defeat an unseen certificate.

**Historical cancellation.** Count committees whose admission has begun and whose last admission height plus both maximum spans has yet to pass. With two or more, wait. With one, supply its quorum. With none, a non-root ledger can accept empty evidence. A root ledger falls back to the most recently started committee and still requires a quorum. See `crates/execution/src/owned_transfer_recovery.rs:2177-2212,2243-2264`.

### 2.4 Fees and capacity

When fee v1 applies, the minimum in native atoms is

```text
25 + ceil(signing_bytes / 512) + 1,000 × max(outputs − inputs, 0) + inputs
```

For example, a one-input payment creating two outputs with 5,120 signing bytes costs at least 1,036 atoms. An unwrap counts only a change object. Direct fee-v1 capacity checks allow up to 10 million objects globally and apply a 4,096-object soft cap per account. The older growth check, also used for deposits, limits the total to 100,000. See `crates/types/src/core_chain.rs:315-325`, `crates/execution/src/owned_transfer.rs:57-175,905-923,1621` and `crates/execution/src/owned_transfer_recovery.rs:445-479`.

**Accounting.** Direct root effects settle in the payload phase. The keyed verifier checks parent inputs and measures supply before that phase, avoiding a second burn. A newly confirmed root-profile recovery reports the signed native fee as charged and burned for transfers and unwraps, including issued principal. Replaying an existing fence adds no burn. Legacy receipt bytes remain pinned before activation. Redemption v1 also reports native burns on legacy accounts. See `crates/node/src/keyed_ledger/certified.rs:287-317`, `crates/node/src/account_direct.rs:38-65`, `crates/execution/src/fastlane_primary.rs:489-531` and `crates/execution/src/fastpay_recovery_receipt_pin_tests.rs:74-84`.

**Admission.** The block cap is 64 pending direct effects. Root-profile signing budgets verification work and counts outstanding local locks against reveal space. For fence space it counts distinct obligations, including retained reveals, so a retry does not reserve twice. A signed deposit needs room for a fresh lock at admission. These checks provide no guaranteed block slot by a deadline. See `crates/types/src/fastpay_recovery_types.rs:48-55`, `crates/node/src/account_block_budget.rs:38-55`, `crates/node/src/fastpay_recovery_node.rs:2528-2569`, `crates/execution/src/owned_transfer_recovery.rs:1310-1354` and `crates/node/src/mempool_proposals.rs:9-34`.

## 3. FastSwap rules on main

A quorum certificate (QC) binds one phase of one swap. The committee domain admits 4–25 members and requires `floor(2n/3)+1` votes. A signed vote binds the phase, round, decision, justification, effects and receipt fields. The intent limit is 128 KiB, with at most 16 asset inputs and four fee inputs per party and eight outputs. See `crates/types/src/fastswap_types.rs:21-24,167-173,1510-1524`.

| Step | Rule | Source |
|---|---|---|
| Activate | Governance bootstraps the committee and policies. The service checks activation before voting. | `crates/execution/src/fastswap_control.rs:40-97` · `crates/node/src/fastswap_service.rs:1650,3048` |
| Admit | Verify both owners, reciprocal terms, policy, assets, input versions and conservation. On the account profile each leg has its own authority. An explicit everyday leg requires an unguarded epoch. Dual and recovery modes check the root witness. | `crates/execution/src/fastswap.rs:131-185,627-690,942` |
| Lock | Reserve the inputs together, including a native fee deposit of at least one atom per party. Confirmation burns the signed fee. Cancellation releases the deposit. Persist the reservation before returning the precommit vote. The store syncs its write-ahead log (WAL) before publishing the new state. A quorum yields the LockQC. | `crates/node/src/fastswap_service.rs:544-576` · `crates/storage/src/fastswap_store.rs:659-685,1000-1024` |
| Decide | Check the LockQC and persist the decision lock before voting Commit. A quorum yields the DecisionQC. | `crates/node/src/fastswap_service.rs:839-889` · `crates/execution/src/fastswap_decision.rs:342-399` |
| Apply | Require a matching Confirm decision, intent and lock. Verify the effects digest, persist the result and sign the effects and receipt digests. A Cancel follows its own apply path. | `crates/node/src/fastswap_service.rs:892-973,1326` · `crates/storage/src/fastswap_store.rs:740-789` |
| Recover | A higher round carries a new-round certificate and respects the highest justified lock. Primary height past expiry or a dual-owner abort can justify Cancel. Expiry cannot reverse a terminal decision. | `crates/execution/src/fastswap_decision.rs:242-335,372-407` · `crates/node/src/fastswap_service.rs:4144,4283` |

**Conflicting swaps.** An honest replica cannot prepare a trade after a competing swap consumes the input. Releasing a reservation cannot recreate the object. The four- and six-validator model searches stop at depth 18. A separate regression exercises the consumed-input case that the shorter searches missed. Production admission checks that the object exists. See `crates/fastswap_model/src/lib.rs:391-403,680-719,766-782`, `crates/execution/src/fastswap.rs:797-812` and `crates/node/src/fastswap_service.rs:4701`.

**Reserves and exits.** A finalized deposit funds the reserve and imports into the lane. An exit consumes lane value. Redemption verifies authority, the exit QC and the unused claim ID before debiting the reserve. At checkpoint, for each asset,

```text
reserve = live objects + outstanding exit claims + pending fee burns
```

The anchor checks the previous checkpoint, deposit and redemption roots, then debits the pending burns and records the certificate. These are FastSwap reserve rules. FastPay instead updates the owned objects and accounts in §2. See `crates/execution/src/fastswap_bridge.rs:240,347-379,475,785,1047,1226` and `crates/execution/src/fastswap_checkpoint.rs:230-310`.

**Wallet fee input.** For each party index `i` (0 or 1), supply `--fee-object-i-id`, `--fee-object-i-version` and `--fee-object-i-amount` to `fastswap_wallet_payload intent`, replacing `i` with the index. Use a separate native object. The helper reserves the full amount, burns one atom on confirmation and returns the remainder as change.

**Rotation.** Fence every outgoing policy before the handoff. The final fence also stops new exits and issuer operations that consume objects. Quorum can carry outstanding reservations across activation. A local timeout never releases an input. Once the carryover is finalized, the outgoing service stops processing swaps. The successor reconstructs objects, claims, terminal decisions, imported deposit IDs, reservations and pending swaps from the latest anchored checkpoint. It preserves the intent, effects and decision locks. Pending burns still require reconciliation. Unrelated objects can proceed under the new rules.

**Bounded transfer.** Encode each sorted section as pages of eight rows except its final page. Reject empty pages, more than 4,096 rows per section, a tagged page over 128 KiB or an aggregate over 2 MiB. A certificate carries one shared checkpoint plus ordered signers. In section order hash compact JSON triples of section number, zero-based page index and rows under `fastlane.page.v2`. Hash adjacent left and right digests under `fastlane.branch.v2`, duplicating an odd last child. Hash the BE32 leaf count and top digest (empty for zero leaves) under `fastlane.manifest.v2`. Sign this root with `PFFASTLANEHANDOFF2` alongside the four state roots. Validate every page, lock reference, asset total and previous handoff before activation. The pages travel together. Oversize transfers fail closed.

A retired exit needs its original ExitQC and an exact claim match in the latest handoff. The ledger spends the ID once across all epochs, including a redemption between anchor and activation. Later handoffs retain unpaid claims unchanged and omit spent IDs.

Historical root-only certificates keep their original encoding and require zero outstanding claims for rotation. The first anchored handoff enables the new rule for subsequent rotations. See `FastLaneHandoffV1` in `crates/types/src/fastswap_types.rs`, `validate_handoff` in `crates/execution/src/fastswap_checkpoint.rs` and `handoff_base` in `crates/node/src/fastswap_committee_migration.rs`.

## 4. Speed and the receipt being timed

A wallet can collect approval votes in parallel. Only after assembling the certificate can it ask for signed apply receipts. Those are two **committee** round trips in total. Neither timer measures a certified block. See `wallet-web/src/lib/tx-builder.js:308-344,1164-1195` and `crates/node/src/fastpay_recovery_node.rs:2718-2738,3551-3608`.

| Historical run | Timed endpoint | Median | p95 |
|---|---|---:|---:|
| [November 28, r8 WAN](../handoffs/2026-11-28___antigravity__fastpay_r8_zero_redb_hot_path_and_docs.md), six validators | FastPay certificate | 273.0 ms | 306.6 ms |
| Same run | FastPay quorum apply, including certification | 563.8 ms | 596.0 ms |
| Same run | HTTP 402 to 200 in certificate mode | 321.7 ms | 350.2 ms |
| [July FastSwap release run](fastswap-v1-implementation-status-20260714.md), six local processes | Warm three-wave terminal receipt | 125 ms | 133 ms |

The run reports supply the timings. The code distinguishes the two HTTP policies (`tools/x402-facilitator/chain-adapter.js:669-717`) and the local swap timing gate (`crates/node/src/fastswap_service.rs:5463-5477`). Do not extrapolate these results to a 25-member committee, a WAN swap or time to respending.

## 5. What each lane writes

### 5.1 Evidence and replay

**FastPay.** Before acknowledging apply, the node retains the speculative effect and rollback data. The keyed ledger separates reveal and fence metadata (tags 30 and 31) from the body (tag 55). It stores a canonical body under its digest and keeps the permutation needed to reconstruct each witness. Two references can share that row. This does not eliminate evidence carried in blocks. See `crates/node/src/fastpay_recovery_node.rs:3573-3589`, `crates/types/src/keyed_ledger/mod.rs:539-540`, `crates/types/src/keyed_ledger/certificates.rs:6,141-181,294` and `crates/node/src/keyed_ledger/certified.rs:618-635`.

**Storage boundary.** The node verifies certified evidence and replays the block against its parent. The state engine checks the evidence budget, recognizes an identical tip retry and rejects a height gap. Neither check promises indefinite lookup by certificate digest. See `crates/node/src/keyed_ledger/certified.rs:703-729` and `crates/state_engine/src/store.rs:1109-1129`.

**FastSwap.** Repeat apply reads effects from the WAL by swap ID. The handoff reconstructs the successor balances and claim records without the outgoing WAL. Keep original ExitQCs for redemption and archive the WAL for historical repeat apply. See `crates/node/src/fastswap_service.rs:935-950`, `crates/storage/src/fastswap_store.rs:855-889` and `crates/execution/src/fastswap_checkpoint.rs:33-126`.

### 5.2 Governed pruning

**65,536 fences and 4,096 reveals are occupancy limits.** The genesis pruning height takes precedence over a governed height. `Genesis::for_new_chain` sets height one. Redemption v1 also enables the mint floor and pruning if pruning v1 has not started. See `crates/types/src/core_chain.rs:526-533,703-710`, `crates/types/src/fastpay_recovery_types.rs:48-55` and `crates/node/src/execution_actions.rs:225-244`.

At an activated ordered block boundary, the following rules apply.

1. Enable the mint-version floor, initially one. Under redemption v1, collect before execution on every block, including blocks with direct effects. Protect the supplied direct lock IDs for phased execution and rollback. Pruning v1 alone skips this first pass on busy blocks. Both rules collect again after execution. The staged changes commit together.
2. Retire a terminal fence only when every input is absent or has a strictly newer live version. Eligible rows from height H leave by the start of H+1 under redemption v1. Preserve current-height ordered decisions, empty input lists and fences whose maximum input version cannot be incremented.
3. Remove reveals for decided locks and those that overlap a retired input version. Leave other unresolved reveals in place.
4. Raise the global mint floor to at least one above every retired input version. A surviving fence for a reused ID can raise its next version further. A stale certificate cannot spend the reminted coin.

See `crates/execution/src/owned_transfer_recovery.rs:1222-1308,2342-2344`, `crates/execution/src/owned_transfer.rs:865-880` and the committed floor at `crates/types/src/keyed_ledger/mod.rs:611`. The regression seeds both tables at their actual limits, prunes and runs successive recoveries. A separate test tries the old certificate against a reused ID (`crates/execution/src/fastpay_pruning_tests.rs:70,195-265`).

### 5.3 What to retain

Save the authenticated committee, signed order, certificate, receipts and certified inclusion evidence needed for an audit. `owned_certificate_v3` searches live fences, reveals and the speculative journal. Once those sources no longer carry a body, that lookup alone cannot reconstruct it. A fence-status response with no decision also cannot establish that a payment never settled. The status lookup starts with a live fence and reports an upper bound on anchor height when it finds certified evidence. See `crates/node/src/fastpay_recovery_node.rs:3767-3810,3887-3904,3997-4048` and `crates/types/src/keyed_ledger/certificates.rs:228-264`.

## 6. Option D and the root-key profile

### 6.1 Which rules apply

| Question | Selection rule | Source |
|---|---|---|
| How does recovery decide? | Check redemption v1 first (§2.3), then the root profile or recovery-v2 activation. | `crates/execution/src/fastlane_primary.rs:384-402,416-499` |
| Which filing can enter a block? | A positive `fastpay_compact_recovery_activation_height` requires the root profile. From that height only compact filings pass there. | `crates/types/src/core_chain.rs:631-642,888-892` · `crates/types/src/fastswap_types.rs:1081-1102` |
| Which limits apply when signing? | Check the next block's profile rules. The admission and proposal paths also check the filing form. | `crates/node/src/fastpay_recovery_node.rs:2689-2700,2789-2800` · `crates/node/src/mempool_proposals.rs:965-1015,5066-5093` |
| When can records leave the ledger? | Check the pruning v1 and redemption v1 heights (§5.2). | `crates/types/src/core_chain.rs:526-533` |

### 6.2 Everyday keys inside the lane (Decision 2)

The account root uses SLH-DSA-SHA2-256s. The everyday lane key uses ML-DSA-87. A guarded deposit requires the root's approval in addition to the everyday signature. An unguarded deposit updates the spending meter. An ordinary in-lane order checks the everyday key and its epoch. A dedicated object key has its own descriptor and signed message. See `crates/types/src/root_accounts.rs:10-12`, `crates/execution/src/owned_transfer.rs:459-491,1526-1588,1650-1656` and `crates/node/src/tests/fastpay_account_epoch.rs:960-969,1404`.

**Trade-off.** Keeping the cold root at the funding boundary lets a treasury set aside a working balance without bringing its recovery key online for every payment. A compromised everyday key can spend coins already wrapped under that authority. A tighter guard protects future funding and leaves previously certified orders payable.

### 6.3 Committee cap and order size (Decisions 3 and 6)

| FastPay profile | Member limit | Quorum at limit | Inputs | Reveal / decision tags |
|---|---:|---:|---:|---|
| Non-root, recovery type bounds | 128 | 86 | 2,048 | 6 / 7 |
| Root, activation absent or still ahead | 7 | 5 | 16 | 6 / 7 |
| Root, compact recovery active | **25** | **17** | **64** | **9 / 10** |

These are count bounds. Byte limits also apply. Each transfer allows eight outputs and four memos, each with up to 256 data bytes and together at most 512 bytes including types and formats. Each validity or recovery span is at most 10,000 blocks. See `crates/types/src/fastpay_recovery_types.rs:48-150,214-237` and `crates/types/src/core_chain.rs:308-314`.

**The validator set.** Genesis uses the rules at height one. Admission uses the first effective height. Committee installation enforces the profile cap. Preparation requires the active identities and registered keys. Under committee rules v1, verification checks at least four members, the canonical quorum, exact lane membership, algorithms and keys. For the normal validator profile those are the active ML-DSA-87 keys. The emergency registry can exclude members without lane keys. See `crates/types/src/validator_profile.rs:443-458`, `crates/types/src/validator_profile/changes.rs:434-443`, `crates/execution/src/owned_transfer_recovery.rs:2685-2703`, `crates/node/src/fastpay_committee_prepare.rs:240-266` and `crates/node/src/consensus_artifacts.rs:4203-4265,4635-4652,6652-6697`.

**What gets packed.** The compact primary filing packs lowercase even-length hex into bytes and preserves other spellings as tagged text. It carries recipient keys and validator IDs. Matching cancel attestations share the domain and epoch and reuse the order's lock and inputs. Expansion restores the signed values. The compact transaction ID differs from the legacy filing's ID. JSON carries the compact bytes in standard padded base64. See `crates/types/src/fastpay_compact_filing.rs:1-22,156-170,244-262,281-328,864-898` and `crates/execution/src/fastlane_primary.rs:155-168`.

**How to file.** Use `build_fastpay_recovery_filing_in_form` for a reveal or attested cancellation. The builder orders responses, skips invalid, unknown and duplicate signers and keeps exactly the first verified quorum. For confirmation of an already revealed order, use `build_fastpay_recovery_confirmation_in_form` with no cancel attestations. The order still carries the owner's signature. See `crates/rpc_sdk/src/fastpay_filing.rs:40-83,112-215,218-245`.

**Byte budget.** The long-ID transfer fixture uses 17 of 25 signers, 64 inputs with 48-byte IDs, eight ML-DSA-87 recipient keys, four memos sharing 512 bytes, a 128-byte chain ID, 255-byte validator IDs and 96-byte asset names. The first two sizes are exact for the Lean model's packed fields and matching attestation header (`formal/lean/fastpay-v3/FastPayV3/CompactRecovery.lean:219-263`). The last is the Rust test's recorded frame measurement.

| Item | Bytes | Spare under 131,072 B |
|---|---:|---:|
| Tag 9 reveal | 116,398 | 14,674 |
| Tag 10 cancellation | 116,425 | 14,647 |
| Full apply request, direct RPC v2 | 120,070 | 11,002 |

The cancellation adds eight bytes for submission height, two header flags and one flag per signer. The bound covers the modeled quorum shape. A different attesting domain or epoch adds fields. All 25 votes at 64 inputs can exceed the limit. The full apply frame fits but misses the fixture's 10% margin. See `crates/node/tests/fastpay_profile_limits.rs:267-275,617-662,717-786`, `crates/types/src/fastpay_recovery_types.rs:63-87`, `crates/types/src/fastpay_compact_filing.rs:292-328,431-440` and §6.6.

**Keep the limits separate.** The canonical filing limit is 128 KiB. The SDK's FastLane primary JSON parameter limit is 8 MiB. The existing direct TLS Protobuf RPC v2 frame limit is 65,536 B for the default suite and 131,072 B for the everyday suite. None of those sizes measures a block or the ledger body. See `crates/types/src/fastswap_types.rs:21`, `crates/rpc_sdk/src/protocol_requests.rs:222-228` and `crates/node/src/fastpay_rpc_v2.rs:1,31-40`.

### 6.4 Key and guard changes (Decision 1)

**Account epoch.** A key replacement or guard edit closes the previous epoch and opens a new one. The signed start must lie in the named epoch's half-open interval `[active_from_height, superseded_at_height)`. At a change in block 100, an old-epoch certificate starting at 99 can still settle. A new vote using that epoch after the change fails, even if backdated. For an uncertified cancellation the appointed key must be current. An already revealed order can use its original witness. See `crates/types/src/root_accounts.rs:83-97`, `crates/execution/src/root_accounts.rs:152-183,217-242` and `crates/execution/src/owned_transfer_recovery.rs:205-260,1980-2017`.

**Committee epoch.** The successor normally starts the block after the previous admission window. Rules v1 allow repair after a lapse. Verification finds the original committee by epoch and registry root. Installation refuses a successor once the ledger holds 64 committees. The node's on-disk lock key contains the registry, but conflict detection matches the object ID and version across registries. The signer guard independently binds that version to one order per key. A new epoch alone cannot discharge these locks. See `crates/types/src/fastpay_recovery_types.rs:53`, `crates/execution/src/owned_transfer_recovery.rs:2714-2729,2856-2895`, `crates/node/src/fastpay_recovery_node.rs:2229-2250`, `crates/node/src/consensus_artifacts.rs:6285-6319` and `crates/node/src/validator_signer_guard/fastpay.rs:644-659,758-775`.

### 6.5 If ML-DSA-87 is retired (Decision 5)

A policy change can add a future permanent cutoff. With a validator profile, the node checks the signing suite through at least the recovery close before voting or attesting. Direct anchoring checks the block height. A finalized reveal made in time retains its original suite height for settlement, even if the decision comes after retirement. See `crates/execution/src/owned_transfer_recovery.rs:338-341,991-1011,2812-2826`, `crates/node/src/fastpay_recovery_node.rs:2603-2629,2656-2662,2756-2762,2871-2878` and `crates/node/src/tests/fastpay_account_epoch.rs:1181-1219`.

After everyday-key retirement, the root can recover an eligible surviving object to its account. Recovery checks the exact version, owner, epoch, asset and amount. A reveal or fence reserving that version blocks the withdrawal. See `crates/execution/src/root_accounts.rs:451-520`, `crates/execution/src/owned_transfer.rs:688-691` and `crates/execution/src/nft_escrow_asset_execution.rs:2140-2168`.

### 6.6 What Lean proves

**Redemption (§2.3).** In `formal/lean/fastpay-v3/FastPayV3/Redemption.lean`, `before_activation_late_filing_rejected` and `permanent_redemption` cover the execution-height switch. At or after both activation and close, a funded transfer or unwrap with current, unfenced inputs, valid authority and quorum, a free fence slot and no conflicting reveal can settle without a prior filing. `redemption_effects` accounts for the exact fee and records the executing height. `redemption_no_double_spend` excludes a second redemption sharing any input version. These results assume inclusion and the applicable verification context.

**Pruning (§5.2).** In `Pruning.lean`, `busy_block_collects`, `busy_block_protects_direct` and `prune_keeps_current_decision` cover the pre-pass and its exceptions. `prune_preserves_live_reveal` and `prune_preserves_live_claim` protect unresolved live payments. `prune_no_double_spend` covers retained and retired fences. `prune_blocks_replay` also bounds the version of a reminted object.

**Execution check.** `crates/execution/tests/lean_fastpay_v3_conformance.rs` runs signed native transfers with activation at 120, 121 and 122. `Conformance.lean` independently computes each result and FastPay state, including a filing at height 1,000,000 and a replay against a reused ID. `Conformance.accepted_trace_exact` requires every row to match. This finite check abstracts signatures and hashes and does not establish equivalence for every Rust execution.

[FastPayV3/CompactRecovery.lean](https://github.com/postfiatorg/postfiatl1v2/blob/db159c4e1/formal/lean/fastpay-v3/FastPayV3/CompactRecovery.lean) models the filing, authority and fee rules. Its 27 public theorems are grouped below by declaration line. The model assumes the stated field bounds and successful encoding where required. It does not certify the Rust parser, transport, storage durability or timely block inclusion.

| Lines in `formal/lean/fastpay-v3/FastPayV3/CompactRecovery.lean` | Theorems |
|---|---|
| 135, 145, 162, 171 | `compactRecoveryActive_requires_root_profile`, `compactRecoveryActive_mono`, `activeProfileCaps_pre_activation`, `activeProfileCaps_post_activation` |
| 183, 186 | `expectedQuorum_7_eq_5`, `expectedQuorum_25_eq_17` |
| 237, 243, 249, 282 | `compact_reveal_exact_25v_64inputs`, `compact_cancel_exact_25v_64inputs`, `compact_size_bound_25v_64inputs_le_131072`, `compact_cancel_30v_exceeds_131072` |
| 553, 684, 777 | `compact_expand_roundtrip`, `compact_expand_injective_on_canonical`, `expand_compact_roundtrip` |
| 884, 958, 973 | `compact_expand_preserves_signed_preimage`, `compact_and_legacy_produce_identical_ledger_step`, `compact_rejected_below_activation_or_non_root_profile` |
| 1199, 1294 | `certified_fastpay_settles_across_everyday_key_rotation`, `uncertified_vote_rejected_after_epoch_supersede` |
| 1328, 1368, 1414 | `fastpay_guard_blocks_everyday_spend_above_limit`, `fastpay_guard_enabled_requires_root_approval`, `change_object_preserves_root_owner` |
| 1473, 1480, 1491 | `fastpayMinimumFeeAtoms_pos`, `fastpayMinimumFeeAtoms_mono_bytes`, `fastpayMinimumFeeAtoms_mono_outputs` |
| 1503, 1514, 1524 | `fastpayMinimumFeeAtoms_mono_bytes_outputs`, `fastpayMinimumFeeAtoms_net_new_object_surcharge`, `fastpayMinimumFeeAtoms_regression_vectors` |

The Rust counterparts exercise both filing forms and malformed inputs (`crates/node/tests/fastpay_profile_limits.rs:1026,1241`), key and guard changes (`crates/execution/src/fastpay_certificate_bound_tests.rs:1019-1052`) and the fee calculation (`crates/execution/src/owned_transfer.rs:57-82`).

## 7. Who can use the lanes

**Wallets.** Authenticate the roster before collecting votes. `fastPayValidatorContext` requires 4–128 distinct identities and keys, matching advertised size and the canonical quorum. The generic wallet range does not enlarge the root-profile cap. For recovery the wallet checks the next height against compact activation and waits if the committee and chain views straddle the switch. Check the accepted receipt code for each step. See `wallet-web/src/lib/tx-builder.js:37-51,249-298,460-490,526-562,617-656` and `crates/types/src/fastpay_recovery_types.rs:194-206`.

**Notifications.** After apply, the proxy matches `wallet_subscribe` sessions by owner key or address and triggers an immediate snapshot poll. It starts a fresh fetch generation so subscribers cannot join a stale pre-apply read. Interval polling continues. Treat the push as a prompt to refresh, never as a signed receipt. See `wallet-proxy/rpc-routing.js:2692-2736,2897-2920,3290-3303,3548-3569` and `wallet-proxy/server.js:2072-2125`.

**Paid HTTP and agent calls.** Bind the request, price and recipient to one order and retain its lock ID for retries. In authenticated x402 `applied_quorum` mode the adapter requires distinct verified acknowledgements numbering at least `max(configured quorum, committee threshold)`. A positive shortfall returns `accepted: false`. Certificate mode can return earlier and tracks outstanding delivery. These are separate policies. The native adapter's verification path shown here uses ML-DSA-65. See `tools/x402-facilitator/chain-adapter.js:552,669-716,719-765`, `tools/x402-facilitator/native-chain.js:411-430,485-490` and `crates/execution/src/owned_transfer_recovery.rs:54-100`.

**Messages and rewards.** A memo can carry a request or message pointer within §6.3's limits. Option D wallet exports cover transfer, unwrap, cancellation signing, X-Wing message-key seed derivation and ML-DSA-87 envelope signing. For a task reward or refund, authorize the business action separately, pay from prefunded inputs and reconcile the original order before issuing another. See `crates/wallet_wasm/src/root_account_signing.rs:567-706,1004-1109` and `proto/postfiat/message/v1/message.proto:92,352`.

## 8. Open gaps and errata

### Closed findings and shipped changes

| Change | What changed and where to verify it |
|---|---|
| #461 · `675471c25` | **Closed in the model.** An honest replica cannot prepare a conflicting swap after consumption. `crates/fastswap_model/src/lib.rs:395-403,715` |
| #601 · `a8b4634ce` | **Closed.** Vote permutations reconcile. Admission and fresh proposals refuse deposits when no fence slot remains. Block execution keeps its original rule. Bridge blocks persist changed lane state. `crates/types/src/fastpay_recovery_types.rs:1865-1897` · `crates/node/src/mempool_proposals.rs:9-34,5110` · `crates/node/src/batch_snapshot.rs:1252-1260,1317-1320` |
| #604 · `ce065d2b1` | **Closed for the quorum filing in §6.3.** The 7/16 limits remain only before compact activation on the root profile. The former projected ceilings of 16, 22 and 35 do not govern admission. `crates/types/src/fastpay_recovery_types.rs:57-134` · `crates/node/tests/fastpay_profile_limits.rs:439-486,519-559` |
| #622 · `bc441e38a` | **Closed.** Strict x402 rejects two authenticated replies when three are required. The pfUSDC withdrawal job normalizes case and accepts `pf` plus 40 or 64 hex digits. Option D signing and messaging exports are in §7. `tools/x402-facilitator/chain-adapter.js:758-766` · `tools/x402-facilitator/test_x402_native.js:372-376` · `wallet-proxy/pfusdc-withdrawal-jobs.js:9,47,64` |
| #625 · `fe2dd7efb` | **Proved in the model.** Quorum sizing, filing equivalence, epochs, guards and fee floor (§6.6). `formal/lean/fastpay-v3/FastPayV3/CompactRecovery.lean:249,958,1199,1368,1473` |
| #649 · `157d7d4a8` | **Closed in the web wallet.** Refuse a malformed roster or noncanonical advertised threshold. `wallet-web/src/lib/tx-builder.js:249-298` · `crates/types/src/fastpay_recovery_types.rs:439-447` |
| #659 · `134378772` | **Cumulative fence exhaustion addressed for reclaimable rows.** Eligible fences and reveals release space while the mint floor guards reused IDs. `crates/execution/src/owned_transfer_recovery.rs:1224-1308` · `crates/execution/src/fastpay_pruning_tests.rs:195-265` |
| #673 · `2e90961fb` | **Closed.** Count the direct root-profile burn once in keyed supply verification. `crates/node/src/keyed_ledger/certified.rs:294-317` · `crates/node/src/tests/fastpay_account_epoch.rs:80` |
| #688 · `5d522dc0f` | **Closed.** New root-profile recovery confirmations report the native fee even when the first output is issued. `crates/execution/src/fastlane_primary.rs:509-529` · `crates/node/src/tests/fastpay_account_epoch.rs:116-124` |
| #689 · `6e408cf54` | **Shipped.** Event-driven wallet refresh on apply, with polling fallback. `wallet-proxy/rpc-routing.js:2692-2736,2897-2920` · `wallet-proxy/test_fastpay_instant_push.js:1183-1191` |
| r9 · `1699e9b97` | **Closed.** The signer guard accepts 64 root inputs and rejects 65 for orders and cancellation evidence. The proposal retention sweep uses the 64 MiB profile block limit. `crates/node/src/validator_signer_guard/fastpay.rs:616-625,747-756` · `crates/node/src/validator_signer_guard/tests.rs:2132` · `crates/node/src/validator_loop.rs:1528-1546` · `crates/types/src/validator_profile.rs:14` |
| r9 · `1699e9b97` | **Shipped.** Separate confirmation builder, wallet activation checks and bounded subscription delivery. Governance replay counts paired storage authorizations once. `crates/rpc_sdk/src/fastpay_filing.rs:218-245` · `wallet-web/src/lib/tx-builder.js:478-490` · `wallet-proxy/test_fastpay_instant_push.js:1026,1076` · `crates/node/src/cobalt_handoff.rs:1010-1045` |
| #691 · `db159c4e1` | **Packaged.** Web and extension expose both recovery builders. The package test checks serialization with a synthetic witness. `crates/wallet_wasm/src/lib.rs:785-845` · `wallet-web/src/lib/wasm-fastpay-recovery.test.js:6-40` · `wallet-extension/wasm/postfiat_wallet_wasm.js:728,761` |

### Remaining gaps

| Boundary | What can still go wrong |
|---|---|
| Timely inclusion | A holder can retry past close under redemption v1. Eventual credit requires L1 inclusion and sufficient capacity. Unresolved records can still fill either table (§§2.3–2.4, 5.2). |
| Epoch handoff | Split locks can leave no attestation quorum for any one cancellation. Redemption v1 requires a common witness roster across started epochs. Neither a roster change nor elapsed time ensures progress (§§2.3, 6.4). |
| Committee history | Fence and reveal pruning leaves the separate 64-committee history bound in place. Rotation appends a committee and refuses a 65th. A long-running deployment needs a way to preserve historical verification while making room for successors. `crates/execution/src/owned_transfer_recovery.rs:2866-2895` · `crates/types/src/fastpay_recovery_types.rs:21-25,53` |
| Unwrap capacity | Transfer signing checks the pending-effect count. Unwrap signing checks account work and reservation space but skips that count. Unwrap apply checks it, so a vote can precede an apply refusal at 64. `crates/node/src/fastpay_recovery_node.rs:2655,2753-2774,2818-2838,3684-3691` |
| Fee and growth parity | Direct apply uses the tip's fee switch. Replay uses the fence's signed start height. Redemption v1 follows replay. Historical recovery uses the older growth check. A growing transfer can therefore face different limits. The accounting fixes do not align admission. `crates/node/src/fastpay_recovery_node.rs:1542-1548,3553-3559` · `crates/node/src/block_replay_wallet.rs:3296-3306` · `crates/execution/src/owned_transfer_recovery.rs:978-986,1041-1061,2507-2531` |
| Client coverage | The authenticated x402 verifier cited in §7 still checks ML-DSA-65. Its committee registry accepts any threshold in range. Pin the canonical quorum in configuration. `tools/x402-facilitator/facilitator.js:447-465` · `tools/x402-facilitator/chain-adapter.js:367-369,552` |
| Short recovery windows | Before activation a certificate can still miss its last reveal block. The web wallet submits for the first eligible block and retains a refused certificate for retry. See `recoverFastPay` in `wallet-web/src/lib/tx-builder.js`. |
| Historical retrieval | A pruned FastPay body may disappear from the live lookup. FastSwap repeat apply still reads the WAL. Prove retrieval and repair from an empty replica before treating either checkpoint as a substitute for served evidence (§§5.1–5.3). |

## 9. Academic Conformance & Intentional Design Divergences

The central distinction is between agreement on an order and the recipient's ability to spend. The comparisons below use the divergence numbers from the December 9 review.

### 9.1 FastPay

[Baudet, Danezis and Sonnino, *FastPay*, ACM AFT 2020](https://arxiv.org/pdf/2003.11506) separate certificate collection from dissemination. Propositions 5.2 and 5.3 give valid certificates a redemption path to the primary system or eventual credit within FastPay.

**DIV-1 · Finality and redemption.** One round gives Byzantine-consistent approval of the order under §1's assumptions. That is the scope of certificate finality. No L1 vote is needed to form the certificate. A second committee round produces apply receipts. The #689 push follows application and saves a polling delay. It adds no votes. Under redemption v1 an omitted certificate remains redeemable after close. The holder must retain it and obtain L1 inclusion. The root profile deliberately requires a certified parent before respending so a reversal cannot propagate through a chain of provisional coins (`crates/node/src/fastpay_recovery_node.rs:2578-2587`, `wallet-proxy/rpc-routing.js:2692-2736`).

**DIV-2 · Per-payment anchoring.** Recovery is optional when direct anchoring succeeds. Durable settlement still consumes block capacity per payment. The direct path carries the certificate with the effect, and a late redemption carries it in one ordered filing. Earlier reveals still need a decision. This gives an institutional operator one replayable account history for debits, credits and burns at the cost of a shared throughput limit. FastSwap's reserve checkpoint amortizes a different obligation (§3). It cannot stand in for a FastPay anchor. See `crates/node/src/block_replay_wallet.rs:3789-3835` and `crates/node/src/account_direct.rs:30-66`.

**DIV-3 · Authority and scale.** The normal genesis design uses the active validator roster for FastPay. At 25 members two quorums of 17 intersect in at least nine, exceeding the eight-fault budget. For comparison, a seven-member subset could issue five receipts while the other 18 validators alone form a block quorum. The recipient would have no honest receipt signer in that quorum to insist on inclusion. A subset also needs its own fault assumption to protect prefunded value. Using one authenticated roster avoids a second trust assumption for custody. The price is a linked validator ceiling and the need to check overlap again at handoff. The install checks in §6.3 establish membership at installation. Recheck overlap when the roster changes (`crates/node/src/consensus_artifacts.rs:4224-4265`, `crates/node/src/account_block_budget.rs:221-244`).

**DIV-4 · Keys and encoding.** #604 removes the hex expansion for packed keys and signatures and amortizes the cancellation header. It retains full recipient keys. Eight ordinary ML-DSA-87 keys alone occupy `8 × 2,592 = 20,736` raw bytes. Keeping them lets execution check the named key against the owner binding or descriptor. The remaining cost is paid on every such output (§6.3, `crates/crypto_provider/src/signature/tests.rs:40-42`, `crates/execution/src/owned_transfer.rs:756-790,970-982`).

**DIV-5 · Quorum and fees.** #622 and #649 close the authenticated acknowledgement shortfall and web roster checks respectively. #673 and #688 fix the direct supply check and recovery receipt. A correctly reported burn alone says nothing about which fee floor admitted the order. Redemption v1 selects the fee check at the signed start (§2.3).

### 9.2 Sui Lutris

[Sui Lutris, §§4–5](https://arxiv.org/pdf/2310.18042) combines broadcast for owned objects with consensus for shared objects. Reconfiguration preserves final effects through checkpoints and permits abandoned locks to clear at the epoch boundary.

**DIV-1 · Receipts and recovery space.** Both designs distinguish local execution from durable evidence. Here a root-profile vote accounts for local recovery obligations and a retained reveal owns a fence slot. That improves admission, but neither a local receipt nor a capacity check proves eventual inclusion. Use the block evidence in §1 for irrevocable delivery (`crates/node/src/fastpay_recovery_node.rs:2528-2569`, `crates/execution/src/owned_transfer_recovery.rs:1310-1354`).

**DIV-2 · Reclaimable rows.** #601 refuses to admit more deposits into an exhausted lane. #659 removes the lifetime stop for reclaimable records when activated. The mint floor preserves the version exclusion that individual retired rows used to provide. Redemption v1 protects only current effects during collection, so steady traffic cannot defer earlier eligible rows. Active obligations can still fill the tables (`crates/node/src/mempool_proposals.rs:9-34`, `crates/execution/src/owned_transfer_recovery.rs:1224-1308`).

**DIV-3 · Shared capacity.** One owner controls a FastPay coin version. Consensus v2 orders the root ledger's shared effects. Two-owner FastSwap runs its own lock, decision and effects rounds, with L1 deposits, redemptions and checkpoints. Requiring a verifiable primary history limits direct payments to the available inline work and at most 64 effects per block. Compact filing reduces recovery bytes without removing this limit or the validator cap (`crates/types/src/fastpay_recovery_types.rs:52-87`, `crates/node/src/consensus_v2_finality.rs:772-784`, `crates/node/src/fastswap_service.rs:892-973`).

**DIV-4 · Equivocation and epoch change.** A previous committee's admission interval can end while a signed order is still recoverable. Automatically forgetting the reservation would let a later order compete with that evidence. Instead the node retains the conflict check across registry changes and requires confirmation or a version-advancing cancellation. For example, two pairs of a four-member committee locked to different orders cannot supply three attestations for either. That lock can stall. FastSwap carries fenced reservations (§3). See `crates/node/src/consensus_artifacts.rs:6285-6312` and `crates/execution/src/owned_transfer_recovery.rs:2243-2264`.

**DIV-5 · Path parity.** The account verification budget and once-per-lock checks apply to both transfer and unwrap voting on the root path. The missing unwrap count check and the different fee and growth switches in §8 are implementation gaps. They are unnecessary for the owned/shared split. See `crates/node/src/fastpay_recovery_node.rs:2668-2674,2718,2768-2774,2818`.

### 9.3 The Consensus Number of a Cryptocurrency

[Guerraoui et al., Corollary 1 and §§4–6](https://arxiv.org/pdf/1906.05574) give the single-owner asset-transfer object consensus number one and the `k`-shared object consensus number `k`. Their Byzantine message-passing construction uses secure broadcast. The result concerns who may withdraw and how operations are ordered. It supplies no throughput or signature-size bound.

**DIV-1 · Scope of consensusless execution.** FastPay's one-owner approval fits the `k = 1` intuition even with several inputs belonging to the same signer. The validators check the owner's choice without globally ordering unrelated approvals. This does not extend the theorem to the complete ledger. Wrapping, final account credits, shared settlement and pruning depend on ordered blocks. A two-leg swap also needs both authorizations and an atomic decision (`crates/execution/src/owned_transfer.rs:934-950`, `crates/execution/src/fastswap.rs:161-185`, `crates/node/src/consensus_v2_finality.rs:772-784`).

**DIV-2 · Post-quantum sizing.** ML-DSA-65 signatures are **3,309 B** and ML-DSA-87 signatures **4,627 B**. At the compact cap, 17 validator signatures alone cost **78,659 B**. The decoder bounds item counts before allocating. The shared 25-validator and 64-input limits bound verification work and give a quorum filing room inside the canonical request limit. The cost is less freedom to grow the L1 roster. See `crates/crypto_provider/src/signature/tests.rs:28-42`, `crates/types/src/fastpay_compact_filing.rs:9-15,477-484` and §6.3.

**DIV-3 · Agreement at the adapter.** The two-of-three regression now fails closed in authenticated x402 mode. The web wallet also rejects an advertised quorum below or above the canonical value. These fixes close the reported false-success condition. Checking a count at a client is only one part of the paper's broadcast Agreement property (`tools/x402-facilitator/test_x402_native.js:372-376`, `wallet-web/src/lib/tx-builder.js:283-298`).

**DIV-4 · Fault isolation.** A lock protects one or more named versions, but unrelated payers compete for verification work, fence and reveal slots and block space. Bounded work protects validators from unbounded post-quantum requests. Pruning reopens space without erasing live obligations. A busy or stalled set of payers can still delay another owner, so independent progress per owner remains a stronger property than this implementation provides (`crates/node/src/account_block_budget.rs:38-55`, `crates/execution/src/owned_transfer_recovery.rs:1224-1235,2380-2384`).

## 10. Filing and recovery at the implementation boundary

**FastPay.** Distinguish the policy-aware entry point from its caller. The node's
`execute_fastlane_primary_for_chain_with_compatibility` in `crates/node/src/execution_actions.rs`
calls `execute_fastlane_primary_transaction_with_compatibility` in
`crates/execution/src/fastlane_primary.rs`. That wrapper passes a default
`FastPayFilingExecutionPolicy` with both flags false. In the explicit policy path,
`exact_quorum_active` on a root ledger rejects an overfilled reveal even if all signatures
are valid. With pricing active `record_fastpay_recovery_reveal_v2_with_pricing` in
`crates/execution/src/owned_transfer_recovery.rs` rejects duplicate filings.
`fastpay_pricing_exact_quorum_policy` and `fastpay_pricing_legacy_ignores_exact_quorum`
exercise the distinction. Automatic selection of these two flags by that node wrapper
is **SPEC ONLY / NOT YET IMPLEMENTED**. Trimming before filing remains useful for size.

Local apply can still roll back when a certified block omits the effect. The holder
can file the certificate after close under redemption v1. The node test
`fastpay_late_unwrap_through_governance_mempool_commit_and_replay` exercises the switch.
`crates/execution/src/fastpay_pruning_tests.rs` covers continuous traffic, full tables,
late filings and reminted IDs. These tests do not prove proposer fairness or committee handoff.

**FastSwap.** `validate_policy` and `validate_reciprocal` in
`crates/execution/src/fastswap.rs` check the finalized height against the policy window,
cap the signed expiry at the policy end and match the asset IDs, rule hashes and
amounts in both directions. The window can outlast a client's willingness to wait.
`objective_cancel_valid` in `crates/execution/src/fastswap_decision.rs` supplies evidence
for a decision. A local timer cannot refund escrow. Even an eligible cancellation
needs a driver and a quorum. An option premium or penalty for an abandoned lock
does not follow from a fee on a confirmed exchange.

**Certificate sizing.** Registration and decoding enforce a FastSwap roster of 4–25 and validator IDs of at most 255 bytes. At 25 members a quorum contains 17. Budget for all 25 signatures using the larger ML-DSA-87 width. The vote budget is `64 + 25 × (32,768 + 8 + 4,627) = 935,139` bytes. Each row includes its signing bytes, two length prefixes and one signature. Checkpoint admission reserves room for the longest signer ID. Primary certificate operations allow an additional 128 KiB envelope. This bound leaves the 128 KiB intent and FastPay filing limits intact.

FastPay text registration admits at most seven ML-DSA-65 members. The legacy wire parser retains its historical decode bound. Compact root registration uses the 25-member profile and its exact quorum encoding (§6.3). The history limit of 64 counts committees over time.

| Recovery question | Evidence | Remaining dependency |
| --- | --- | --- |
| Can another relayer finish? | `crates/node/src/fastswap_service.rs` · `replacement_relayer_recovers_expired_partial_prepare_via_rpc_evidence` | Reachable members must still supply evidence. |
| Will repeat application return the same result? | `six_validator_three_wave_lifecycle_is_terminal_and_restart_idempotent` in the same file and `crates/storage/src/fastswap_store.rs` · `applied_effects` | The handoff carries terminal decisions. Historical effects still require the WAL. |
| Is rotation possible? | `crates/execution/src/fastswap_checkpoint.rs` · `fastlane_checkpoint_rotation_ready` and `register_fastswap_committee` | Fence every old policy and anchor the handoff including unresolved locks. Unpaid claims carry forward. |

## Appendix: Academic Literature & Standards

FastPay and FastSwap share the first two references. The third concerns FastPay ownership. The last two concern FastSwap settlement and latency.

1. [FastPay: High-Performance Byzantine Fault Tolerant Settlement](https://arxiv.org/pdf/2003.11506) — Mathieu Baudet, George Danezis, Alberto Sonnino (2020).
2. [Sui Lutris: A Blockchain Combining Broadcast and Consensus](https://arxiv.org/pdf/2310.18042) — Sam Blackshear, George Danezis, Lefteris Kokoris-Kogias, Alberto Sonnino et al. (2023).
3. [The Consensus Number of a Cryptocurrency](https://arxiv.org/pdf/1906.05574) — Rachid Guerraoui, Petr Kuznetsov, Matteo Monti, Matej Pavlovic, Dragos-Adrian Seredinschi (2019).
4. [Atomic Cross-Chain Swaps](https://arxiv.org/pdf/1801.09515) — Maurice Herlihy (2018).
5. [Mysticeti: Reaching the Latency Limits with Uncertified DAGs](https://arxiv.org/pdf/2310.14821) — Kushal Babel, George Danezis, Lefteris Kokoris-Kogias, Alberto Sonnino et al. (2023).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. A valid transfer certificate has a redemption path. | FastPay certifies before inclusion. FastSwap separately accounts for deposited reserves and exits. | `crates/execution/src/owned_transfer_recovery.rs` · `redeem_fastpay_certificate` and `crates/execution/src/fastswap_checkpoint.rs` · `anchor_fastlane_checkpoint` | After activation FastPay removes the filing deadline. L1 inclusion and valid unspent inputs remain necessary. FastSwap exits still need evidence. |
| 2. Owned objects can use broadcast while shared effects require coordination and a safe epoch transition. | FastPay fences versions. FastSwap carries balances and unpaid exits through an anchored handoff. | `crates/execution/src/owned_transfer_recovery.rs` · `prune_finalized_fastpay_records` and `crates/execution/src/fastswap_control.rs` · `register_fastswap_committee` | Rotation still needs fences and a quorum. Excess state exceeds the bounded transfer budget. |
| 3. The number of authorized spenders changes the synchronization problem. | A single FastPay owner names versions. A swap needs reciprocal authorizations. | `crates/execution/src/owned_transfer_recovery.rs` · `validate_owned_transfer_v3_admission_with_fee_v1` and `crates/execution/src/fastswap.rs` · `validate_reciprocal` | The theorem supplies no per-owner progress guarantee under shared block and table limits. |
| 4. Atomic exchange needs a completion or safe recovery argument for each participant. | A shared committee accepts a terminal Confirm or Cancel. Test `terminal_decision_cannot_change`. | `crates/execution/src/fastswap_decision.rs` · `accept_decision_qc`, `objective_cancel_valid` | Bilateral committee settlement offers no independent cross-chain timelock refund or general multi-party clearing. |
| 5. DAG links can carry votes without separate certification of every block. | FastSwap uses explicit precommit, commit and apply evidence. | `crates/node/src/fastswap_service.rs` · `precommit_round`, `commit_round`, `apply` | Three sequential waves incur signature, storage and relay costs. Local timings give no WAN latency bound. |
