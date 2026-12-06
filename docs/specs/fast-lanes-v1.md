# FastPay and FastSwap on Post Fiat

FastPay lets one owner pay another from PFT already set aside, and FastSwap lets two owners trade assets they have set aside. Both lanes carry over to the new chain. A certificate in hand shows approval (273 ms median on the old development network, 183 ms in the earlier four-of-six study), and a merchant can act on it alone only after the newer recovery checks in §2, including assurance of space and timely inclusion. Matching signed receipts show a quorum applied the payment (five of six validators, 564 ms median from submission), and the merchant can act if every group able to approve a block includes an honest receipt signer. A merchant can release goods on verified inclusion in a block (3.77 s median for an ordinary account payment in a separate benchmark).

## What is wrong today

- **High · Paid requests.** The x402 adapter can report success with fewer signed receipts than the caller required.
- **High · Recovery.** Legacy FastPay recovery can strand a certified payment.
- **High for launch · New chain.** Protected key changes, guaranteed recovery space and proof of who could sign at the time still need the rules in §6.

## Decisions needed from the founder

- **If the sender changes a key or guard,** honor an already certified payment through its settlement windows while the signature scheme remains trusted.
- **How long should validators serve proofs?** At launch, serve the signed evidence for every confirmed payment and completed swap indefinitely.
- **How much consolidation fits in one payment?** Budget 64 inputs at launch and split larger consolidations across payments.

> **One ordinary FastPay payment on one validator.** Today the ledger, block, history index and local ledger snapshot grow by **198,491 B** in total (B means bytes). The new-chain target is **about 38 KB**, with the signed evidence kept once.
>
> Keep one certificate for payment lookups and block history. Encode its signatures compactly. Decide how long validators must serve older proofs.

---

## Part A. How the lanes work today

A merchant needs one authorization. An exchange must enforce two owners’ instructions together. The measurements below time what the user actually receives on the old chain.

### 1. What a payment or a swap gets you

Both sides of a swap get what they signed for, or neither does. Neither lane has a measured settlement time on the new chain.

A validator is a computer that checks and records transactions. When enough validators sign a block, its transactions become a permanent record. A FastPay merchant can sometimes release goods before then. The first question is what the wallet has in hand: approval to pay, or signed receipts showing who recorded the payment.

Each lane has its own group of validators, called a committee. A quorum is the number of members who must sign. A certificate proves that a quorum signed the same message. Each FastPay coin carries a version number. By signing for that version, the owner says exactly which coin the committee may spend.

| Question | FastPay | FastSwap |
| --- | --- | --- |
| Who agrees to what? | One owner names the coins and their exact versions, the recipient, amount, fee and deadlines for applying or recovering the payment. The owner can also return coins to an ordinary account. | Both owners sign the same trade. It names what each gives and receives, the asset and price rules, the committee and when the offer expires. |
| When can I accept? | Validators first reserve the coins for this payment. Their certificate shows approval. | Validators first reserve both sides together, then sign the decision to confirm or cancel. The wallet accepts when it verifies matching signatures that both sides actually received the agreed amounts. |
| What do I receive? | An applied payment gives you a PFT coin you own. Returning coins to an account is called an unwrap. | You receive signed evidence of the result and the assets in the swap lane. You can withdraw to an account with a signed claim. |
| What goes in a block? | A direct payment puts two things in the block. The full certificate contains the owner’s signed order and the committee signatures needed to approve it. | Many trades share a checkpoint, a signed summary of the lane’s records and totals. A trade from funds already set aside needs no block transaction of its own. |
| Where is it kept? | The ledger records balances, coin ownership and decisions. Each validator keeps its reservations, a journal of payments awaiting a block and a local copy for quick reads. | Each member keeps the coins, reservations, votes and outcomes. The main ledger keeps the money backing the lane, deposit and withdrawal records, operating rules and signed summaries. |
| What if it stalls or the committee changes? | Submit the certificate to the chain within its recovery window and ask for a decision. The chain checks who could sign the order at the time. | Another coordinator can finish using the signatures already collected. For a normal handoff the old group stops new trades, resolves open obligations and records a final summary in a block. |

**FastPay acceptance.** Enough signed receipts showing they recorded it let the wallet accept before a block, under §2.

**FastPay unwrap.** An applied unwrap credits the account locally. The credit becomes final when a block records it directly or through recovery.

**FastPay block record.** The spent-coin record prevents anyone from spending those versions again. Recovery uses separate block transactions.

**FastSwap block record.** Deposits and withdrawals use blocks.

**FastPay recovery.** Expiry alone never frees a coin.

**FastSwap handoff.** The new group checks its starting records against that summary.

On the old chain, the median wait for a FastPay certificate was 183 ms with four of six validators signing. With five of six on the development network (devnet), the median was 273 ms. Signed receipts from five validators took 564 ms from submission. Six swap validators ran on one machine. After the first swap, the median time to complete both sides was 125 ms. The old devnet recorded payments and ran the swap service.

The lanes stay separate on the project map. Both depend on authentic historical committee lists, signatures that cannot be forged and validators recording reservations durably before signing. Safety assumes faults stay within the committee limit. Completion also needs enough reachable signers and delivery before the relevant deadlines.

### 2. FastPay rules on main

A customer may show a merchant two kinds of evidence before a block arrives. The **certificate** proves that the payment committee approved the order and reserved the coins. A **signed receipt** proves that a particular validator recorded the payment.

**When to release goods.** First count the signed receipts. The wallet needs a quorum from different committee members: five in a group of six. Each receipt must name the same order, certificate and result. Ignore unsigned replies.

Then check who can approve a block. The payment committee and the block voters can be different groups. For a merchant to accept early, every group with enough votes to approve a block must include an honest receipt signer. That signer will refuse a block that leaves the payment out. Without that overlap, a block can omit the payment and force validators to undo their local entries. A merchant who needs a final block can check that the chain recorded the payment, directly or through recovery.

**If the payment stalls.** Recovery lets the recipient take the certificate to the chain. The order sets two deadlines. Up to the first, validators can apply it directly. After that, the recipient must file the full certificate in a block before the second deadline. Filing puts the evidence on record while other claims can still come in. A separate block step decides the outcome once that window closes. The recipient can ask for that decision from the closing block onward. Missing the filing deadline can cost the recipient the payment.

Under the **older recovery rules (v1)**, a competing request to cancel can stop a certified payment from settling. A merchant with only the certificate should keep the goods.

Under the **newer rules (v2)**, identify the committee that could sign at the time. Verify its certificate and save a durable copy. Check that the coin versions are still eligible and the filing window is open. The chain needs room for both the filing and the decision. Space available now can go to someone else. To release goods on the certificate alone, the merchant needs assurance of space and timely inclusion. The devnet timings measured when the certificate arrived. They did not reserve space or test timely recovery.

**How a payment moves**

1. **Set coins aside.** The owner signs a deposit. A block moves PFT from the account to a new coin and burns the fee. If a check fails, the balance, fee and coin all stay as they were. A deposit without the owner’s signature is refused.
2. **Choose what to spend.** The owner lists each coin once and signs its exact version. The coins must belong to the signer. Their value must cover exactly the payments and the fee, in the same asset. A transfer creates coins with fresh identifiers. An unwrap returns PFT to an account and makes a change coin if needed.
3. **Reserve the coins.** Each validator checks that the coins are still available and the order is open. It saves an exclusive reservation before releasing its vote.
4. **Collect approval.** The certificate contains the order, the owner’s authorization and votes from enough different committee members. Unknown signers and duplicate votes are rejected.
5. **Collect receipts.** Each validator checks the certificate and applies the payment locally. Before acknowledging it, the validator saves both the spent versions and the information needed to undo the local payment if a block omits it.
6. **Record it in a block.** Validators proposing or checking a block account for payments they have already recorded. If a certified block omits a payment held by a minority, they preserve the evidence for recovery.
7. **Prevent a second spend.** A confirmed payment permanently uses up the old versions. Cancellation gives the same owner the same coins at new versions.
8. **File for recovery.** If direct payment stalls, file after expiry and before recovery closes. A height is a block number. If the payment expires at 110 and recovery closes at 120, one of blocks 111–119 must include the certificate. Ask for a decision in block 120 or later.
9. **Decide a stalled payment.** At activation, the newer rules change how the chain handles competing claims. They recognize different groups of signers approving the same order. Before allowing cancellation, the chain checks for overlapping claims and which committees could still have signed.
10. **Pay the fee.** The active fee rules charge for the size of the message the owner signs and for growth in the number of coins. Earlier rules allowed a direct payment with zero fee.
11. **Check the limits.** The chain limits the size of an order, how many payments can await a block and how long an order can stay open.

Appendix A gives the implementation details, committee handoff and named tests for these steps.

### 3. FastSwap rules on main

A quorum certificate (QC) records enough signatures on one message. A LockQC attests that the inputs are reserved, a DecisionQC fixes confirm or cancel, and an EffectsQC attests to the resulting changes. A reserve backs lane assets on the main ledger. A checkpoint commits to its records with roots (cryptographic fingerprints).

The July packet list records what its authors exercised at that revision. These are the corresponding paths and source cases at the pinned revision. For six validators, each phase needs five distinct signatures. Any two such quorums share four members. Expiry allows a recovery proposal. It never gives one party the other party’s input. [July implementation record](fastswap-v1-implementation-status-20260714.md)

| Packet | Rule |
| --- | --- |
| P0 model | A validator cannot honestly prepare a consumed input. |
| P1 types | The signed intent binds chain, genesis, roster and policy, sorted input versions and both parties’ amounts and change. |
| P2 execution | Check both ML-DSA-65 authorizations, owner and version of every input, reciprocal amounts, active policy, signed rounding rule, expiry by finalized height and issuer permissions. |
| P3 storage | Sync one atomic reservation for all inputs before releasing a prepare vote. |
| P4 decision | Prepare/precommit votes yield LockQC. |
| P5 service | Validators can return stored evidence to a replacement relayer. |
| P6 bridge | A finalized deposit debits the account or trustline, credits its asset reserve and imports once. |
| P7 rotation | Stop new prepares under each old policy. |
| P8 wallet | Select the prefunded lane explicitly. |
| P9 activation | Governance atomically binds the first committee, ordered asset rules and policies and activation height. |

**P0 model.** A terminal decision cannot switch sides. The bounded Rust search explores crash, expiry, partitions and rotation. The separate Lean safety model does not prove production durability or eventual completion.

**P1 types.** All phases use the same signature context and message tag. A signed phase byte distinguishes them. Committees admit 4–64 identities with floor(2n/3)+1 votes. Limits are 128 KiB per intent, 16 asset inputs and four fee inputs per party and eight outputs.

**P2 execution.** Change and PFT fees must balance. The two fee burns add with checked arithmetic. Live ledger admission checks revocation and asset controls. Prior certified effects keep their settlement path.

**P3 storage.** Sync the decision lock and terminal effect before acknowledging their waves. A confirmed effect removes all consumed objects and reservations, adds new objects, accrues fees and writes a terminal tombstone. Cancel releases the reservations and leaves the assets with their owners. Restart replays the snapshot and authenticated log.

**P4 decision.** Commit votes yield DecisionQC. Confirm effects require that decision and the signed intent. Higher-round recovery carries evidence of existing locks, rejects stale certificates and uses primary height for objective cancellation. An expired partial prepare can end in Cancel. A previously locked Confirm can still complete.

**P5 service.** A slow sixth replica can catch up on certified effects. Repetition cannot change a terminal decision. Below quorum, a wallet cannot advance.

**P6 bridge.** An exit consumes lane value. The certified claim redeems once. A certified checkpoint reconciles live objects, outstanding exits and pending burns with reserves, then debits anchored fees once.

**P7 rotation.** Finish or cancel open work, settle pending burns and redeem outstanding exit claims. Anchor the drained checkpoint. The successor verifies its base against that root before serving. Retain historical proof under the old roster.

**P8 wallet.** Preview is read-only. Verify the LockQC, matching Confirm DecisionQC and EffectsQC against the expected effects before showing Accepted. Persist the session so another relayer can finish or repair it. The alternative wallet mode, W6, sends the swap through ordered block execution.

**P9 activation.** Preview can run before activation. Voting requires canonical activation. Provision a matching base for each replica.

Appendix B lists the source and named tests for each FastSwap packet.

### 4. Speed and the receipt being timed

| What the user has | Median wait | Merchant | Task Node application |
|---|---:|---|---|
| FastPay certificate in hand | 183 ms in the four-of-six study, 273 ms on the five-of-six devnet | Unsafe alone under recovery v1. Under v2, apply §2’s committee, input, window, capacity and durable recovery checks before releasing goods. | Start a paid call on a certificate only under those same conditions. |
| FastPay applied on a quorum | 564 ms on the devnet, from submission | Five signed acknowledgements show that validators recorded this payment. Pre-block acceptance requires the honest overlap in §2. | Can mark an authorized payout applied after verifying the required quorum of matching signed receipts and that overlap. The x402 adapter needs the threshold fix in §8. |
| Ordinary account payment confirmed in a block | 3.77 s with six validators | Can release goods on verified block inclusion. | Can record a block-confirmed payout or use ordinary settlement for a payer with PFT in an ordinary account. |

The 564 ms includes collecting the certificate. The 3.77 s was a separate one-sender benchmark. None of these timed task execution or the replacement chain. [Six-validator block benchmark](network-benchmark-v1.md#2-what-exists-today-the-baseline)

The r1, r3 and r8 labels identify successive devnet releases. Phase 0 was the first removal of history scans and repeated database opens.

Appendix C gives the run conditions, stage timings and sources for each measured receipt.

**Where the time goes.** On the November topology the fifth signer’s ping was about 230 ms. One fresh sign wave must cross that path. Apply acknowledgements require a second wave, about 460 ms of propagation in total before signing, storage, framing and scheduling. This floor changes with client location, available signers and quorum.

In r3 the server signed in 13.9–18.6 ms at the medians across the five signers. The old apply request was 53,115 B and the journal rewrote 1,607,429 B for 27 pending effects. One slow disk open or an idle connection could cost another round trip or more. R8 measured zero hot-path database opens in the trial.

FastSwap adds a third sequential committee wave on the successful path, plus owner coordination and any preview. Three times a WAN quorum RTT is a propagation model. The 125 ms result is local. [Phase timings and model](improving-fastpay-latency.md) · [R8 measurements](../handoffs/2026-11-28___antigravity__fastpay_r8_zero_redb_hot_path_and_docs.md)

W0 through W4 below are the five follow-up workstreams.

WAL means write-ahead log: a validator records enough to recover before it returns a vote or receipt.

| Workstream | Status at the pinned revision |
| --- | --- |
| W0 · TCP after idle | Host setting and controlled A/B proposed. Baseline echo tests measured slow start. |
| W1 · quorum-first | Merged. Early certificate return, durable delivery according to configured persistence, independently funded object pool for concurrent calls. |
| W2 · storage | Merged. Framed append-only speculative WAL, tip generation and ledger snapshot sidecars, cache warming and commit-time WAL pruning. |
| W3 · committee rotation | Governed installation is implemented. Epoch 2 was installed for a future admission window. |
| W4 · transport | Merged. Persistent direct TLS 1.3, binary Protobuf RPC v2 and votes-only fast apply. |

**W0 · TCP after idle.** No repository record found of the proposed fleet-wide A/B or persistent host setting.

**W2 · storage.** Full ledger sidecar still costs bytes at block boundaries.

**W3 · committee rotation.** R8 still needed all five available epoch-1 signers. Sixth-signer latency benefit unmeasured in that run.

**W4 · transport.** Idle timeout is independent of request timeout.

W1/W2/W4 are in the lineage of [implementation](https://github.com/postfiatorg/postfiatl1v2/commit/1e6c28e0a), [merged release](https://github.com/postfiatorg/postfiatl1v2/pull/335) and [R8 follow-ups](../handoffs/2026-11-28___antigravity__fastpay_r8_zero_redb_hot_path_and_docs.md). The original W4 budget of 245–270 ms for a one-wave WAN certificate and 500–550 ms for two waves was a model. R8 measured the two endpoints independently.

## Part B. What they cost in storage and the target

Count **one already funded direct operation on one validator**. A byte of net live state, a byte appended to a block, and a byte rewritten during compaction answer different questions. The target keeps one compact copy for both payment lookups and block history.

### 5. What each lane writes

A fence is the ledger’s decision record for a set of coin versions. A spent-version guard answers “can this coin still be used?” A certificate digest is a fingerprint of the signed evidence. Validators need both, and a way to retrieve the evidence.

#### Measured

The four FastPay records grew by 49,438 + 49,398 + 50,217 + 49,438 = **198,491 B**. That excludes the separate 526 B signing log still present after the block.

Today four records hold the same 48,618-byte payment certificate. They are the ledger’s record of spent coins, the block itself, the block-history index used to find the payment, and a local snapshot of the ledger.

**Why the budget matters.** At devnet block 2,259, 777 confirmed fences filled 41,502,134 B of a 47,262,406 B compact ledger record (87.812%). The separately compacted JSON fence objects used 41,501,356 B, or 53,412 B each on average. Their certificate values alone used 40,848,757 B.

Appendix D gives the per-store accounting, archive calculation and fixture measurements for the payment and swap.

#### Proposed rule

Each validator also keeps a small permanent record so the same coin cannot be spent twice.

On the new chain, people sign everyday payments and validators sign votes with ML-DSA-87. An account root is the offline key you use to replace your everyday key. Account roots, governance and validators’ backup keys use a different signature scheme, SLH-DSA-SHA2-256s. It uses hashes so recovery can still work if the everyday scheme fails.

Both columns below use the proposed format. Only the signature scheme changes.

> | One ordinary operation, five of six validators signing | New chain, ML-DSA-87 | Today’s signature scheme, ML-DSA-65 |
> |---|---:|---:|
> | FastPay signed evidence, stored once | 36,370 B | 26,542 B |
> | FastPay total, including up to 1,536 B to record the decision and 68 B to find the evidence | **37,974 B** | **28,146 B** |
> | FastSwap signed evidence for both sides together | 103,429 B | 75,903 B |

**Measured.** The measured swap wrote 216,996 B to six files before cleanup.

**Proposed rule.** The 38 KB payment target assumes one coin goes in and one comes out. On the new chain, the same swap would keep 103,429 B of signed evidence. Allow **up to 704 B more** to record the result and prevent reuse of the four spent coins.

The assets, the entries used to find those records and the trade’s share of a block summary cost extra. Section 5 also accounts for live coins, each validator’s log of what it signed and space shared across a block.

#### Compact certificates (computed, not built)

**Proposed rule.** Use the consensus vote layout for new lane proofs. Store the shared message once and each signature as raw bytes, indexed by the signer’s position in the authenticated historical committee. A vote set takes 54 B for its header and 5 B plus the signature per signer. Keep every signature.

Require ascending unique positions, the right roster root and size, the registered scheme and the lane quorum. Define distinct kinds for FastPay approval and the three FastSwap phases. Verify the original lane message and signature context for that position. A consensus vote cannot authorize a payment. Keep old certificate IDs and replay rules on their original chain.

The merged codec currently defines only consensus kinds. [Compact vote spec](consensus-compact-vote-v1.md) · [Merged codec and size function](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/compact_vote.rs#L15-L84)

**Measured · Where the 48 KB comes from.** Five validator signatures occupy 16,545 raw bytes or 33,090 hex characters in the measured payment. The order and owner authorization account for most of the rest.

Consensus v2 votes repeat public keys. FastPay votes already contain just a validator name and hex signature. FastSwap votes repeat phase fields and store signatures as decimal byte arrays in JSON. In both lanes the verifier already has the validator keys in its roster. Owner keys and authorizations still count. [FastPay vote](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/account_owned_asset_types.rs#L83-L89) · [FastSwap vote and QC](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/fastswap_types.rs#L1270-L1304)

**Bytes per proof.** “Today” prices the current JSON shape. “Compact” prices binary storage on the same order shape. Each swap has three certificates. The EffectsQC column prices the final one alone. The last column includes all three, both owners’ signed intent and the effects.

ML-DSA-87 and the larger rosters are size projections. Keys, signatures, names and amounts have the fixture shapes below. Root co-signatures, new account fields, lookup keys and transport wrappers are outside this comparison.

| Signers | ML-DSA | FastPay today | FastPay compact | Swap EffectsQC today | EffectsQC compact | Full swap proof today | Full swap proof compact |
|---|---|---:|---:|---:|---:|---:|---:|
| 5 of 6 | 65 | 48,618 | 26,542 | 65,626 | 16,985 | 296,837 | 75,903 |
| 5 of 6 | 87 | 66,994 | 36,370 | 89,091 | 23,575 | 399,598 | 103,429 |
| 11 of 16 | 65 | 88,627 | 46,426 | 144,387 | 36,869 | 530,154 | 135,555 |
| 11 of 16 | 87 | 122,819 | 64,162 | 196,010 | 51,367 | 717,389 | 186,805 |
| 24 of 35 | 65 | 175,324 | 89,508 | 315,025 | 79,951 | 1,035,633 | 264,801 |
| 24 of 35 | 87 | 243,784 | 124,378 | 427,657 | 111,583 | 1,405,895 | 367,453 |

For one five-vote payment, keeping one current-format proof with the proposed decision and key costs 50,222 B. Compact encoding lowers that to **37,974 B with new-chain ML-DSA-87** or **28,146 B with today’s ML-DSA-65**, against 198,491 B across the four measured stores. This compares retained decision and proof payloads. Live objects, shared counts and block framing are additional.

The five-vote swap on the new scheme needs a 103,429 B proof plus its 704 B hot decision allowance, lookup keys, live outputs and share of a checkpoint.

**How to reproduce.** Appendix D gives the counting procedure and Appendix E reconstructs each proof size from its signed fields.

#### Proposed storage rules for the new genesis

##### 1. Count three kinds of permanent bytes

**Rule.** Count uncompressed keys and values for (a) permanent decision records and their indexes, (b) retrievable signed evidence and (c) live money. Price net object creation. Report block history and physical disk separately. These budgets govern new writes. Preserve historical chain data and its original verification rules.

##### 2. FastPay decision

**Proposed rule.** Target at most 1,024 B for a one-input compact fence value and 1,536 B for direct confirmation only, covering permanent decision metadata including the fence key, one spent-version guard and selected-digest lookup. The archive’s projected 825 B average justifies testing the smaller value.

**Inputs.** Allow up to 320 additional metadata bytes per additional input at launch with bounded 32-byte IDs, including the prior and successor references and spent row. Maximum 64 inputs is proposed. Reserve room for every legal settlement or recovery path before signing. The reviewed exact key/value grammar wins over a size estimate.

**Retained evidence.** A reveal files a certificate for a recovery decision. The tag says whether this row holds the signed body or points to the selected one.

Price the joined body separately at its exact length E plus its single 68 B storage key (rule 3). Ordered recovery and late reveals have separate bounded rows: reveal metadata, per-lock and global counts, and input lookups and their counts while needed.

**Proposed rule.** Each unselected reveal also retains its full body E and length under tag 0x01. Budget these by admitted reveals, inputs and encoded lengths. Reserve their capacity before issuing an order.

**Per million.** One-input ordinary payments therefore budget 1.536 GB of decision metadata per million **plus** one million retained bodies, their keys, live outputs and history.

**Admission.** Set separate payment, swap and checkpoint proof limits from the active vote scheme, largest allowed roster and signer set, largest legal message and all owner co-signatures. Qualify full frames, retained historical proofs and compulsory recovery under every permitted switch (§6). Do not issue a certificate whose compulsory confirmation or recovery cannot fit. [Permanent records and exact encoding](fastpay-storage-performance-v1.md#commitment-format)

##### 3. Keep the FastPay witness available

**Proposed rule.** Store the selected, verified body **once per validator**. Use one canonical key for a confirmed body: `fastpay_certificate/` (20 B) followed by the raw 48 B lock ID. A lock lookup reads it directly. A selected-digest query reads `fastpay_digest/` + digest → lock ID (15 + 48 + 48 = 111 B, already in the 1,536 B), then reads the same body.

**Reveals.** The digest in the fence identifies the selected evidence. Unselected reveals keep their own tag-1 body in the reveal row; a selected reveal stores tag 0 and joins by lock.

**Block history.** Historical block and proof readers use these same bytes. The new block format must require ascending unique signer positions on the wire so reconstructed witnesses reproduce the original block bytes. On main a block fence preserves arrival order while the storage codec sorts a copy; retain the original historical blocks. The anchor index records the block position and digest.

**Publication.** Publish the certified tip only after the body is durable and verified. Block export and replay must reconstruct the full witness and verify its original commitment. A missing body stops publication or restore. Temporary crash-recovery copies may overlap until that check passes.

**Replay.** Each distinct admitted proof keeps its own identity, including an unselected reveal. Keep every prior-version guard permanently, including cancellation. Keep reveal and conflict counts, original authority, order and certificate digests. Preserve other admitted reveal evidence according to the reviewed tag rule. A signed request may legitimately replay long after expiry.

**Retention.** At launch, validators serve bodies by lock ID or digest indefinitely. Retain inverse data through the recovery window for unresolved work. Once anchored and recoverable, reclaim the covered journal, obsolete delivery work and replaced cache generations. Never discard an unresolved reservation because a timer elapsed.

**Restore.** The minimum first version maintains the live tip and synchronizes by replaying blocks from genesis. Snapshot restore and prune gates apply when pruning is switched on. At a prune boundary authenticate both base and tip, persist and verify the export and proof, then replay the retained suffix into fresh staging before publishing. A missing proof fails restore. [Reviewed rules R1–R6](fastpay-storage-performance-v1.md#rules-shared-by-both-chains)

##### 4. FastSwap

**Proposed rule.** Budget zero new per-trade primary-ledger rows and zero per-trade block bytes on the prefunded path. In the lane store target 128 B per terminal decision plus 144 B per consumed version for a permanent check against reuse, excluding live money and retained evidence.

**Budget.** The current checkpoint preimage already encodes 48 B of swap ID, a one-byte decision and a 48-byte certificate digest. The remaining 31 B cover key framing and epoch selection. The proposed 144 B guard allows a 48 B object ID, eight-byte old version, 48 B deciding swap ID and 40 B for namespace and framing.

**Validation.** Qualify the exact codec before issuance. Four consumed versions give **704 B** or **0.704 GB per million** in lane decision metadata.

**Cancellation.** Cancelling a reservation leaves the input spendable: retain the Cancel tombstone, never mark the released version spent. Reusing any consumed ID/version or changing the outcome of a decided swap must fail after restart and rotation. [Checkpoint preimage](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastswap_checkpoint.rs#L75-L88) · [Current terminal writes](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/storage/src/fastswap_store.rs#L1263-L1377)

##### 5. FastSwap proof service

**Proposed rule.** Keep the intent, locks, certificates, effects and undelivered messages through a verified checkpoint. A relayer must be able to recover after losing a response in any wave. At launch keep a verifiable terminal bundle available by swap ID and certificate digest indefinitely, with one content-addressed copy of each distinct proof in the replica’s evidence store.

**Proof size.** Count the bundle’s lookup keys, two-owner intent, all three vote sets and effects under its scheme-specific limit, independently of decision metadata. At six ML-87 members, even six votes in each of three phases carry 83,286 B of validator signatures before owner authorizations. Test the cap against the full permitted roster before setting it.

**Compaction.** Release temporary round votes and covered WAL generations only after checkpoint publication, durable reconstruction of undo-free state, proof read-back and independent lagging-replica repair.

**Rule on main.** Repeat apply currently reads the lock-certificate digest from the swap record and the effects from the WAL.

**Proposed rule.** To meet the 704 B target, repeat apply must retrieve and verify both from the retained terminal bundle by swap ID, including after restart and compaction. [Repeat apply](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastswap_service.rs#L872-L900)

**Snapshot.** Today the snapshot routine syncs the snapshot before truncation. A production pruning policy must also preserve effects and exits through both APIs. [Snapshot](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/storage/src/fastswap_store.rs#L624-L657) · [WAL-backed lookups](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/storage/src/fastswap_store.rs#L855-L908)

##### 6. Checkpoint and reserve budget

**Proposed rule.** Keep one live reserve amount per funded asset plus durable import/redemption guards and outstanding claims. Every anchor must authenticate the historical roster, previous checkpoint, object and terminal roots, reserves, burns, deposit and redemption sets. Keep all historical anchors and their proofs. Target 1,024 B for the reference, plus a proof bounded by the profile.

**Size.** Today the checkpoint embeds three variable lists of asset totals (64 B per entry), policy hashes (48 B each) and fenced policy epochs. A small reference can fit at roughly 500–700 B. Even ten assets present in all three lists use 1,920 B for the entries alone.

**Variable lists.** For larger sets keep the lists in the authenticated proof and only their roots and fixed fields in the reference. Budget and test maximum list lengths separately. For N trades the shared allowance is (1,024 + checkpoint proof allowance)/N B. [Checkpoint fields and encoding](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/fastswap_types.rs#L1799-L1856)

**Block history.** Preserve the full checkpoint transaction in blocks. Resolve its proof and the proof-service response from the same stored bytes. Sparse traffic may have N=1. Never delay a required drain or safe exit to improve the average.

**Restore.** Restore an empty replica from an independently authenticated checkpoint and replay the suffix. Verify balances, terminal decisions and one-time bridges before reclaiming covered local files. An ordinary epoch handoff still requires a fully drained, claim-free old committee. [Solvency and checkpoints](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastswap_checkpoint.rs#L33-L152)

**What stays per ordinary operation?** One direct payment budgets 1,536 B + 68 B + the served body. A four-input swap budgets 704 B plus its served bundle and lookup keys. Live balances and shared costs are extra. The ordinary five-vote examples in the §5 cost table use the computed bodies above.

For scale, a 1 MiB payment body would bring the payment total to 1,050,180 B. A 1 MiB swap bundle including its keys would bring the swap total to 1,049,280 B before its checkpoint share. At that size one million bodies alone cost 1.049 TB per replica. Historical block access and proof serving share those bytes.

**How to reproduce.** Appendix E gives the fixture checks for the proposed limits.

## Part C. On the new chain

The replacement uses the present node, a new genesis and three changes. Every chain feature carries forward. FastPay keeps pre-block acceptance.

### 6. On the new chain

#### Proposed rule for a key or guard change

**Certified payments survive a user key change — manager's recommendation, for the founder to confirm.** The founder kept FastPay acceptance before a block. A sender who has received goods must not be able to cancel a certified payment by replacing the everyday key (kind 5) or changing the guard (kind 20). Honor that payment through the settlement window below, including when the change and the payment appear in the same block. The receipt conditions in §2 still apply. The new chain must enforce all six rules.

1. **Keep the history of each account key.** For every `(account, key_epoch)`, retain the everyday signature scheme, public key, guard policy and `active_from_height`. A key or guard change closes the old epoch at the change block’s height (`superseded_at_height`) and opens the new one. The current epoch has no upper bound until it closes. Keep closed records immutable. Retain them at least until every committee and order window that uses them has closed. They must remain available for pending decisions and historical replay. The companion account layout currently specifies only the current key and guard.
2. **Check the current key to vote and the recorded key to settle.** At its own finalized tip `h_v`, a validator checks the order, live inputs and committee. Require `order.owner_key_epoch == account.current_key_epoch`, the current everyday signature and, if the current guard is on, the root co-signature. Require `active_from_height <= valid_from_height <= h_v <= expires_at_height`. Refuse an older epoch even if the sender backdates the order. Save exclusive input reservations before releasing the vote. Preserve them and the evidence across key changes, committee changes and restart. Reserve settlement capacity once per obligation.

    At direct apply, block anchoring, block replay, recovery reveal and confirming a revealed certificate in recovery decision, look up the historical authority for order.owner_key_epoch. Verify the certificate’s quorum votes, the original everyday signature and any root co-signature required by that epoch’s guard. Require active_from_height <= valid_from_height in every epoch. For a closed epoch, require active_from_height <= valid_from_height < superseded_at_height. The upper bound is strict. A certificate signed before the change can settle in the change block even if the change executes first. An epoch opened and closed in the same block has no eligible start height. Confirming a certified payment requires no fresh owner signature.

    Do not accept a closed epoch for uncertified cancellation. An uncertified order has no committee certificate proving it existed before the key or guard change. Both validator cancel-attestation signing and the cancel branch of recovery decision must authenticate the owner against the account’s current key_epoch, current everyday key and current guard policy (requiring the root co-signature if the guard is on). To cancel a stalled old-epoch lock before committee horizons expire, authorize the cancellation request under current authority rather than replaying a revoked old-epoch owner signature.

3. **Let the account key spend ordinary coins.** On main each coin stores `owner_pubkey_hex` and a spend must match it. On the new chain, look up the key by the coin’s `recovery_address` and the order’s epoch. After replacement, the new key controls new orders on every unspent ordinary coin, including coins received under the old key. It can also request ordered cancellation of stalled, uncertified orders under the recovery rules. Any future dedicated per-object key must be explicit and documented as separately controlled.
4. **Enforce both settlement deadlines.** Direct apply requires `valid_from_height <= parent_height <= expires_at_height`. Direct block anchoring and replay must also check the actual parent height. Require `block_height <= expires_at_height + 1` for a direct anchor. Main replays the direct effect at its recorded decision height (the signed start height) without checking that block bound. For ordered recovery, require `expires_at_height < reveal_height < recovery_closes_at_height`. Decide from `recovery_closes_at_height` onward and confirm only a certificate revealed in time. If both the direct anchor and the recovery filing miss their deadlines, the payment can never confirm.

    For a change at `h_rot`, the old order must start by `h_rot − 1`. From that last start, direct apply lasts at most `max_validity_blocks`. The last reveal is at most `max_validity_blocks + max_recovery_blocks − 1` blocks after that start. Main caps each span at 10,000 blocks. Together those spans give at most 20,000 blocks from the signed start to closing. That would be about 21 hours at 3.77 seconds per block or 83 minutes at 250 ms per block. Shorter genesis spans shorten the exposure. A timely filing can still be decided after closing.

5. **Stop at retirement of the signature scheme.** A user’s key or guard change preserves a valid certificate only while its signature scheme remains trusted. If governance retires ML-DSA-87 at height H, reject newly presented, unanchored certificates using it at H or later, whatever start height they claim. Only effects anchored before H stand. Apply the original rules when replaying those blocks. Owners can reclaim surviving coins with their SLH-DSA root.
6. **Have the committee follow finalized blocks.** Each honest member applies the key or guard change at `h_rot` and stops issuing votes under the old epoch. With the §2 quorum of `n−f`, once `f+1` honest members have applied the change, fewer than a quorum remain able to vote for a fresh old-epoch order. While members are catching up, the change may still be racing an order on coins already in FastPay.

**What a stolen everyday key buys.** A thief can keep a certificate already obtained on unguarded, wrapped coins and settle it within rule 4’s windows. The reserved inputs stay unavailable to the owner until the lock resolves. The thief may also get an order approved before enough committee members see the change. After the cutoff, the old key alone cannot get a fresh order certified, obtain cancel attestations to lock coins, or trigger ordered cancellation, even with an earlier date. A guard already in force requires the root co-signature. The certificate gives no authority over the ordinary account balance. Once the protective change takes effect, an old-epoch signature cannot debit the account or wrap more funds.

**How to reproduce.** Require port tests that accept an earlier certificate across either user change, reject fresh invalid orders and reproduce both decisions on replay. For FastSwap, specify and test the authority point for each owner and settlement of both legs. Old-chain timing tests cannot establish this behavior.

Two companion specifications **must be changed to match**. The following passages conflict with honoring the authority under which a FastPay order was certified. Part R is the specification for ledger rows and block execution.

| Document and passage | Existing wording |
| --- | --- |
| [signatures-multischeme-v1.md](signatures-multischeme-v1.md), protective controls (line 65) | “A protective edit at root sequence 2 increments the epoch to 2 and invalidates every everyday message signed at epoch 1.” |
| [ledger-rows-and-execution-v1.md, FastPay across rotations](ledger-rows-and-execution-v1.md#fastpay-across-rotations), line 105 | “No pre-anchor application, RPC acknowledgement of spendability, or off-block signing promise of spendable money.” |

**Signature schemes, FastPay owner checks (line 161).** “Compare both with current state at admission and settlement.” “Recheck at block settlement, with no spending of provisional outputs.” “Use the stored key for ordinary orders, without a root signature.” “Replacing the account key alone does not retire a separately held object key.”

**Signature schemes, Part R step 3 (line 257).** “In particular a same-block kind 5 or tightening 20 precedes even a previously certified everyday FastPay order.” “Recheck the order’s signed epoch on the updated overlay at settlement.” “A stale confirmation invalidates the candidate payload.”

#### Changes to each lane

Each change affects a different part of the receipt.

| Change | FastPay | FastSwap |
| --- | --- | --- |
| Keyed state engine | Key objects, fences, bodies, spent versions, reveals and counts. A block reads and updates the affected rows at one certified tip. | Key primary reserve, receipt, claim and checkpoint rows. Off-block lane WAL, proof serving and checkpoint construction require their own bounded store. |
| Compact votes | Keep single-owner authorization, committee vote domain, signed apply receipt and ordered recovery distinct. For both lanes start with ML-DSA-87, register each validator’s hash-based fallback key at genesis and tag lane votes with the scheme. | Keep both owner authorizations and phase-specific quorums. An indexed signer set can omit repeated identities and common context. |
| Root-key accounts | The recipient verifies the root-derived recovery address in its receive descriptor and on wrap, transfer and change. Each ordinary coin carries that address. | Bind each lane position and output to its owner’s address and everyday key. Check each leg’s epoch and guard independently. |

**FastPay · Keyed state engine.** Replay preserves the payment and its evidence.

**FastSwap · Keyed state engine.** Replacing the primary ledger cannot eliminate their scans.

**FastPay · Compact votes.** Governance can switch the voting scheme without a reset. Bind the signature scheme, roster, epoch and signer positions to each message.

**FastSwap · Compact votes.** Each signer still supplies a verifiable signature for its phase. Never reinterpret a block vote as a LockQC, DecisionQC or EffectsQC.

**FastPay · Root-key accounts.** The owner signs the order’s key epoch. A new guarded spend requires the owner’s root co-signature. Use the account key for that epoch under the rules below.

**FastSwap · Root-key accounts.** Carry issuer controls, outstanding exits, recipient rights and both original authorizations through migration.

#### Measured

**Time and space.** In the 2,259-block archive replay the median block changed two rows. The 8.6 ms timer covered the final diff and durable engine commit. The 146.6 ms baseline covered ledger storage alone. Execution, whole-block latency and the independent full-map check were outside the keyed timer. With the keyed engine, an untouched fence incurs no foreground whole-ledger scan.

In a quiet Ryzen 9 9950X test at 21M entries, 30 cold blocks of approximately 1,000 changed entries took 10.63 ms median and 11.37 ms p95 through durable publication. Warm median was 9.63 ms. These are storage-only measurements; the overall qualification missed page-disjointness and hash-growth criteria. Reopening read 22.29 GB in 21.51 s in the cold arm.

Proof bodies still occupy disk and transfer bandwidth. [Archive replay](https://github.com/postfiatorg/postfiatl1v2/blob/93a757c008c1712fe235a2dbeed64487760f49ea/benchmarks/ledger-engine/blocks.csv) A resident digest index at roughly 110 B per entry (earlier 2.32 GB/21M prototype) adds about 110 MB per million *entries*, potentially several per payment. In the merged quiet run the entire process peaked at 0.29 GiB for 1M entries and 3.08 GiB for 21M, about 150 B per additional entry across those two samples.

New validators must acquire and verify the committed data and history. A keyed write is no substitute for that work. The standalone engine merged in [PR 554](https://github.com/postfiatorg/postfiatl1v2/pull/554). Wiring these lane rows into ledger execution is separate. [Quiet-engine samples and gate](https://github.com/postfiatorg/postfiatl1v2/tree/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/benchmarks/state-engine/pfchk3-quiet-9950x) · [Resident-index measurement](fastpay-storage-performance-v1.md#size-and-time)

#### Proposed rule for genesis

**Genesis requirements.** Pin chain ID, genesis hash, versioned object and body codecs, authenticated initial roster, network and lane domains, ML-DSA-87 voting keys and a registered hash-based fallback for every validator, scheme tags and a governed switch without a reset, quorum, fees, limits, root-address account policy, protection ordering and selected heights.

**Starting state.** Genesis starts with plain account balances only. Neither lane has pre-funded objects. Historic evidence remains bound to its originating genesis.

**FastPay.** FastPay needs an installed epoch whose admission interval covers height one, recovery v2 from the first legal order, spend and reveal tables, a working signed wrap from block one, and usable validator signing/verification for votes, cancel attestations and acknowledgements.

**FastSwap.** FastSwap needs a fully provisioned epoch one, active primary controls, permitted assets and immutable price/fee policies, a root-matched base on each replica, consistent per-asset reserves, and an enabled deposit/import route from block one. Empty reserves require empty corresponding liabilities.

**How to reproduce.** Publish deterministic empty roots and a first deposit, spend/swap, recovery, checkpoint and genesis block-replay vector. Add checkpoint-restore vectors when pruning is enabled. Preinstall the result of the governed bootstrap in the genesis transition or make activation effective before the first request. Merely shipping an RPC listener cannot do this.

#### Signature and frame limits

**Rule on main.** Main uses fixed ML-DSA-65 in these lane paths. The compact block vote codec does not port them.

**Size at the proposed scheme.** An ML-DSA-87 signature alone takes 4,627 B. For a ten-validator committee, seven votes take 32,389 B. Add an ML-DSA-87 owner public key and signature (2,592 + 4,627 B) and an SLH-DSA-SHA2-256s root public key and signature (64 + 29,792 B). The total is 69,464 B before framing, over today’s 65,536 B FastPay RPC limit.

**Proposed rule.** Size full and partial committees, two-owner orders, guarded accounts and all recovery frames against the negotiated profile. Block-one enablement requires matching implementations and historical replay vectors. [Compact vote design](consensus-compact-vote-v1.md) · [Launch signature and frame sizes](signatures-multischeme-v1.md)

**Why the limits follow the scheme.** A 1 MiB allowance fits the ordinary ML-DSA-87 examples at six to 35 validators. It fails even on ML-DSA-87 for a 64-member swap with full votes, a 128 KiB intent and two guarded owners (1,107,809 B on the §5 effects shape).

**Fallback.** SLH-DSA-SHA2-256s fallback uses 29,792 B per validator signature. For 16 members, 11 votes in each of three phases put the ordinary swap body at 1,017,250 B; two root co-signatures with their keys add 59,712 B and take it over 1 MiB.

**Roster limits.** At 17 members the three minimum vote sets alone exceed 1 MiB; at 35 the ordinary swap body is about 2.08 MiB. For FastPay the minimum vote set alone exceeds 1 MiB at 53 members.

**Proposed rule.** Size both production and recovery for all legal signer counts up to the whole roster. Measure LMS/XMSS before choosing a stateful hash-based fallback. For a planned switch, preserve outstanding certificates and compulsory recovery actions. For retirement of a broken scheme, apply rule 5 above.

### 7. Who can use the lanes

**Task Node.** These are payment routes available to an integration today. Each needs an application decision about when to release work. No end-to-end Task Node timing or deployed lane integration has been established.

- **Pay an earned reward.** After the application authorizes the award, the treasury needs prefunded PFT, the worker’s recipient details and a signed FastPay order.
- **Refund a payment.** Authorize the refund against the original action. Pay the original payer from a fresh spendable input and record the refund order so a retry cannot pay twice.
- **Collect a fee.** The payer needs a prefunded input and the agreed amount and fee recipient before signing.
- **Buy a tool call.** Bind the price, recipient and request memo to the call. Start work on a certificate (273 ms devnet median) only under §2’s recovery-v2, historical committee, input, window, capacity and durable apply/reveal conditions. Verified quorum application (564 ms) requires the signed-receipt overlap in §2.
- **Exchange two assets.** FastSwap needs both owners’ authorizations, prefunded permitted assets and a registered price policy. Release the trade result on a verified Confirm EffectsQC.
- **Generate or accept a task, judge evidence, authorize rewards, or change shared escrow or governance.** These steps need the application or an ordered state transition. A payment receipt cannot decide which work earned a reward or shorten inference.

For each payment, bind the task action to the chain, lock and immutable order digest before delivery. Recover that same order on retry. A service that requires a block must wait for the certified anchor.

#### x402 paid requests

**Rule.** Bind the order and request memo to one paid HTTP/MCP action. Certificate-mode delivery follows every recovery-v2 acceptance check in §2, including durable retention and timely application or reveal. Legacy v1 is unsafe for certificate-only delivery.

**Inputs.** A customer can pre-split independent coins for parallel calls. Recover a stalled order before reusing an input.

**Measured.** The November 322 ms median was a co-located HTTP client/facilitator in certificate mode.

**Rule.** The application that requires authenticated apply quorum must verify the threshold itself until the §8 adapter finding closes. [Facilitator and payment flow](../integrate/fastpay-for-agents.md)

#### Closed Internet service bonds

**Proposed rule.** A user or sponsor would pledge collateral for a service session. On an honest close the committee would release it without a transaction in a block.

**Rule on main.** Today a FastPay voter can durably reserve a PFT coin version for a specific transfer or unwrap. Recovery v2 has committee-signed cancellation attestations. An attestation is evidence for an ordered cancellation after the recovery window. It cannot unlock the coin on its own, and expiry alone never releases it.

**Open.** The committee has no service-bond open or honest-close operation. The proposed zero-block-byte path needs both.

| Service need | Addition to the existing committee |
| --- | --- |
| Open and release a bond | Implement the proposed `ServiceBondV1` and `SponsoredBondV1`. Bind service, terms, beneficiary, sponsor cap and claim deadline to a durable reservation shared with ordinary spending. |
| Survive an epoch change | An active-bond root certified by the outgoing committee and witnesses the successor can verify. The alternative for a long-lived bond is a directly anchored bilateral channel. |
| Resolve a fault | Preserve evidence through the claim deadline. Support deterministic slashing and the specified disputed-claim adjudication. |

**Open and release a bond.** Verify `BondRelease` against the claim state and return principal to the owner or sponsor exactly once, with a committee receipt. FastPay today wraps only native PFT. Issued collateral such as pfUSDC or NAVCoin also needs an issuer rule and reserve backing.

**Survive an epoch change.** A normal release within one epoch is the zero-block-byte target; the shared transition has a block cost.

**Resolve a fault.** These exceptional paths require ordered state.

Three other Closed Internet assumptions need their own evidence:

- **Connection size.** Its 36.5 KB and 79.6 KB figures price votes alone using ML-DSA-65. On ML-DSA-87 the compact vote sets at 11 of 16 and 24 of 35 cost 51,006 B and 111,222 B.

  **Full certificate.** A full ordinary FastPay certificate costs 64,162 B and 124,378 B before any bond-specific fields, delegation or handshake signatures. Reprice message 3 and its TCP slow-start round trips: the existing ~46 KB and ~89 KB message budgets cannot fit even the payment certificate.
- **Bond release.** The design discards bond locks through version v after attested cancellation or expiry plus grace. FastPay keeps a permanent spent-version guard and expiry never unlocks an input. A separate bond state machine must coordinate with ordinary spending and preserve both guarantees.
- **Service operations.** The $0.05 person-to-person spam bond burn (`SpamForfeit`), $0.005 x402 admission stamps and 24-hour on-chain cure period for an unpaid `X402PaymentPromise` are proposed hooks. Ordinary FastPay and the payment latency trial do not implement or time those hooks, bond opening or release. [Closed Internet bond and adjudication design](closed-internet-v1.md)

### 8. Deployment record, findings and open decisions

**Measured.** The old devnet recorded FastPay anchoring repair in September, FastPay committee epoch 2 installation at height 1,123 on October 12 for orders starting at 10,001, FastSwap epoch 2 serving on all six validators on October 21, and r8 FastPay receipts in November. The November 30 fleet record identifies the release at height 2,059. The later block 2,259 byte measurement was offline.

**Swap receipts.** The July swap soak substantiates local terminal receipts. An epoch-2 capability response establishes a service and roster; no paired WAN swap submission and terminal timestamps were located.

**New genesis.** There is no recorded new-genesis deployment or observed recovery-v2 activation in these sources. [Network status](../status/network-status.md) · [Fleet chronology](../status/chain-state-current.md) · [FastPay anchoring](../status/fastpay-effect-anchoring-fix-20260928.md)

#### Findings and disposition

**High · Paid requests.** On main the authenticated x402 applied-quorum adapter can report success after receiving fewer signed acknowledgements than requested. Its terminal count check rejects zero only. Require the actual threshold, keep a below-threshold result pending, and test partial acknowledgement delivery. No test found for that positive-below-quorum rejection. [Adapter result](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/tools/x402-facilitator/chain-adapter.js#L739-L773)

**High · Recovery.** Legacy FastPay recovery can strand a certified payment. Recovery v2 repairs competing-lock cancellation and same-order signer-subset handling behind a height gate. Verify the active rule before relying on it. Use v2 from new genesis. [Recovery cases](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastpay_recovery_v2_tests.rs)

**High for launch · Authority and space.** New-chain protected key changes, guaranteed recovery space and historical ML-87 committee authority need implementation of §6’s certification-time authority and reservation rule. Prove safe ordering across key/committee rotation, plus crash recovery and replay from genesis, before issuing irreversible receipts. [Keyed execution profile](ledger-rows-and-execution-v1.md#fastpay-across-rotations)

**Medium · Capacity.** Cumulative fence/reveal limits stop new work. Full certificate copies dominate the archived ledger. FastSwap checkpoints and snapshots can still scan growing collections. Record disk, restore time and occupied capacity at the proposed limits.

**Medium · Proof retrieval and fees.** FastSwap retains terminal records and proof files; removing a covered WAL without an alternate effects source would impair retrieval. Prove cold repair by swap ID after a checkpoint, compaction, and rotation. FastPay direct and ordered fee/cap paths also differ (§2).

**How to reproduce.** Verify that a partial apply quorum stays pending. Exercise key and committee rotation, crash recovery at full capacity, solvency across a checkpoint and block replay from genesis. Replay must serve the original certificate and terminal receipt and preserve all spent guards.

**Timing and pruning.** Repeat the WAN timing with that wallet success condition. When pruning is enabled, also require empty-node checkpoint restore, proof retrieval and repair after compaction. These pruning gates do not block launch with the live tip and full block replay.

**Evidence.** No new-chain run establishes these guarantees yet.

#### Choices for the founder

**Confirm the manager’s key-change recommendation.**

Keep FastPay acceptance before a block under §2. Honor a payment certified under a valid everyday key through its direct and ordered recovery windows, even if the sender replaces the key or changes a guard in the same or a later block.

Stop admitting unanchored certificates when governance retires their scheme. Apply changed authority to new orders. The founder’s confirmation of this key-change rule is outstanding (§6).

**How long should validators serve proofs?**

- A. Serve every confirmed body and terminal bundle indefinitely.
- B. Move older bodies to independently replicated archives after a governed window.

Recommend A for launch. B reduces validator disk only once late requests can carry a verified witness and restoration and repair succeed through an archive outage. It leaves permanent guards and commitments intact.

**How much consolidation fits in one payment?**

- A. Keep 2,048 inputs.
- B. Budget 64 at launch, with larger consolidations split across payments.

Recommend B to bound proof validation, permanent guards and recovery space. Recheck fees and capacity against maximum-size input sets before fixing the limit in genesis.

## Appendix A. FastPay implementation details and tests

**For engineers: implementation details and tests**

These rules describe [public/main at 3e0eeaffd](https://github.com/postfiatorg/postfiatl1v2/tree/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c). Recovery v1 and v2 govern the same v3 payment format. The standalone storage engine entered main at [f69d2a8cb](https://github.com/postfiatorg/postfiatl1v2/commit/f69d2a8cb).

- **Deposit.** The signed native-PFT deposit names the destination key, amount, next sequence, expiry and positive fee. Execution checks the sequence, balance, capacity and coin ID, debits the amount plus fee and creates one version-1 object.
- **Signed order and votes.** The owner and validators sign operation-specific ML-DSA-65 bytes binding chain and genesis, protocol, roster and epoch, inputs, recipients, amounts, fee, nonce, memos, the reservation ID derived from the order (lock ID), and the start, expiry and recovery closing heights. For n members, tolerate f = floor((n−1)/3) faulty members and require q = n−f distinct valid votes. Reordering votes leaves the certificate digest unchanged. Commitment v2 also covers admission heights and retained bodies.
- **Receipts.** Verify receipt signatures against the authenticated roster. The signed acknowledgement binds the vote domain, lock, order, certificate, terminal result and validator identity. A non-signing holder can return an unsigned receipt. Test `fastpay_v3_cli_committee_file_pins_votes_and_acks_to_committee`. [Wallet receipt verifier](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/wallet-web/src/lib/tx-builder.js#L292-L334)
- **Block and spent record.** The proposer lists durable pending effects sorted by lock ID. Voters require their own pending effects and replay dependencies before ordered transactions. On receiving an already certified block that omits a minority-held payment, reconcile by reversing the local payments since the last block and preserving recovery evidence. A fence binds lock, committee, origin, inputs, outcome and successor versions. A confirmation embeds the certificate. A cancellation advances the existing inputs’ versions and preserves owner and value. A direct fence records the signed start height. Only the certified block gives its anchor height.
- **Recovery.** The decision uses the execution height. V1 confirms one revealed digest. Different digests can conflict. With no reveal at the lock, v1 accepts an owner cancellation without committee evidence. Under v2, a valid repeat reveal for one order returns the first record, even at capacity. From multiple historical signer sets for one order select the smallest digest. Distinct orders still conflict. Authenticate replaying owners. Cancellation requires no overlapping reveal. With one relevant committee, require its quorum attestation. With two or more, wait. With none, require empty evidence. A committee ceases to count once its last admission height plus the maximum validity and recovery spans is past.
- **Fees and capacity.** An atom is the smallest unit of PFT. Before fee v1 a direct order can pay zero. The 100-atom example in §5 pays 99 and burns one under those earlier rules. The recipient owns the new 99-atom coin and the sender’s old version is spent. After activation, minimum atoms = 25 + ceil(unsigned signing bytes/512) + 1,000 × max(outputs−inputs, 0) + inputs. For an ordinary one-input, one-output ML-DSA-65 transfer with nine or ten 512-byte quanta, the minimum is 35 or 36 atoms. Unwrap counts only a change coin. Direct fee-v1 growth caps are 10M coins globally and 4,096 per owner. Deposits retain the 100,000 global growth check. Ordered recovery uses legacy fee/cap handling. No test was identified that requires direct and recovery fees to agree. In the port, test across the activation block. Direct apply reads fee v1 at the tip, while block replay reads it at the fence’s decision height (the signed start for direct apply). Also test pending-effect capacity for unwrap. Its signing path omits the count check used by transfer signing.
- **Admission limits.** At most 2,048 inputs, eight outputs, four memos (256 data bytes each, 512 total including type and format), 64 pending direct effects per block and a 65,536 B binary RPC frame. Policy bounds each validity/recovery span to at most 10,000 blocks. At most 128 members per committee, 64 retained committees, 4,096 reveals and 65,536 terminal fences.

**Committee handoff.** Governance binds the roster, epoch, registry root, quorum and admission interval. Committee rules v1 check successor windows, allow a lapsed window to be repaired and refuse signed deposits only while no committee can admit orders now or in the future. Installing a future successor reopens deposits immediately, even before its start. Earlier orders keep their original signing committee. Recovery and replay need the committee that authorized that order. Test `fastpay_rules_v1_recover_a_lapsed_window_and_stop_deposits_meanwhile`. [Admission and installation](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer_recovery.rs#L1623-L1768) · [Signed deposit gate](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastlane_primary.rs#L168-L180)

| Rule | Main implementation | Named test |
|---|---|---|
| 1 · Deposit in a block | [owned_transfer.rs L882](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer.rs#L882) · [fastlane_primary.rs L97](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastlane_primary.rs#L97) | `signed_owned_deposit_is_atomic_conserving_and_replay_safe` |
| 2 · Spend exact versions | [owned_transfer.rs L514](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer.rs#L514) · [owned_transfer.rs L622](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer.rs#L622) | `rejects_non_conserving_wrong_owner_and_version`, `certified_unwrap_credits_amount_and_mints_change` |
| 3 · Reserve before releasing the vote | [fastpay_recovery_types.rs L1668](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/fastpay_recovery_types.rs#L1668) · [fastpay_recovery_node.rs L2289](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastpay_recovery_node.rs#L2289) | `v3_certificate_applies_only_inside_window_with_exact_derived_lock`, `cancel_attestation_and_vote_lock_each_other_out` |
| 4 · Verify the committee | [fastpay_recovery_types.rs L191](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/fastpay_recovery_types.rs#L191) · [owned_transfer_recovery.rs L426](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer_recovery.rs#L426) | `fastpay_committee_prepare_and_certificate_threshold_at_each_size`, `v3_certificate_digest_is_vote_order_independent_and_duplicate_fail_closed` |
| 5 · Deliver the certificate | [fastpay_recovery_node.rs L2899](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastpay_recovery_node.rs#L2899) · [fastpay_recovery_node.rs L2552](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastpay_recovery_node.rs#L2552) | `fastpay_v3_real_store_persists_certificate_effect_fence_before_signed_ack` |
| 6 · Anchor in a block | [block_replay_wallet.rs L2951](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/block_replay_wallet.rs#L2951) · [block_replay_wallet.rs L3078](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/block_replay_wallet.rs#L3078) | `fastpay_non_signer_view_zero_proposer_anchors_held_effect`, `fastpay_replay_schedules_same_block_object_dependencies_before_lock_id_order` |
| 7 · Keep the old version spent | [owned_transfer_recovery.rs L760](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer_recovery.rs#L760) | `v3_direct_apply_is_identical_across_honest_validator_tip_heights` |
| 8 · Recover after expiry | [owned_transfer_recovery.rs L818](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer_recovery.rs#L818) · [owned_transfer_recovery.rs L889](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer_recovery.rs#L889) | `complete_certificate_reveal_confirms_after_expiry_and_conserves`, `abandoned_lock_cancels_at_boundary_and_delayed_certificate_is_fenced` |
| 9 · Use recovery v2 at its activation height | [fastlane_primary.rs L97](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastlane_primary.rs#L97) · [owned_transfer_recovery.rs L1239](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer_recovery.rs#L1239) | `two_quorum_subsets_deadlock_before_activation_and_confirm_after`, `cancel_waits_while_two_committees_can_certify_the_inputs` |
| 10 · Charge for bytes and coin growth | [owned_transfer.rs L57](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer.rs#L57) · [owned_transfer.rs L102](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer.rs#L102) · [owned_transfer_recovery.rs L561](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer_recovery.rs#L561) | `pillar2_fastpay_fee_v1_formula_admission_and_account_soft_cap`, `signed_owned_deposit_rejects_the_declared_object_cap_without_mutation` |
| 11 · Bound admission | [owned_transfer.rs L766](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/owned_transfer.rs#L766) · [fastpay_recovery_types.rs L48](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/fastpay_recovery_types.rs#L48) · [core_chain.rs L301](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/core_chain.rs#L301) | `rejects_oversized_transfer_resource_limit`, `duplicate_reveal_at_full_table` |

## Appendix B. FastSwap sources and named tests

| Packet | Source and named test |
| --- | --- |
| P0 model | [Model](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/fastswap_model/src/lib.rs#L1-L667) · `n6_safety_model_is_counterexample_free` |
| P1 types | [Limits and domain](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/fastswap_types.rs#L13-L18) · [Signed phase byte](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/fastswap_types.rs#L1284-L1297) · `committee_domain_requires_exact_bft_quorum_for_every_supported_size`, `fastswap_intent_conformance_vector_is_frozen` |
| P2 execution | [Admission and conservation](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastswap.rs#L105-L209) · `valid_dual_auth_swap_produces_deterministic_conserved_effects`, `conservation_property_holds_across_ten_thousand_amount_splits`, `intent_admission_checks_the_ledger_once_the_asset_gate_is_active` |
| P3 storage | [Durable records](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/storage/src/fastswap_store.rs#L659-L789) · `reservation_is_synced_and_replays_exactly`, `restart_after_each_signed_wave_replays_before_next_vote` |
| P4 decision | [Round and cancellation rules](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastswap_decision.rs#L139-L414) · `stale_lock_qc_is_rejected_after_higher_round_vote`, `replacement_relayer_preserves_locked_confirm_and_finishes_swap`, `expired_prepare_recovers_to_quorum_cancel_without_unlock_race` |
| P5 service | [Validator prepare, commit and apply](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastswap_service.rs#L476-L933) · `byzantine_vote_is_ignored_and_below_quorum_cannot_advance`, `quorum_early_path_ignores_a_gated_sixth_response` |
| P6 bridge | [Deposit and redeem](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastswap_bridge.rs#L255-L381), [checkpoint debit](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastswap_checkpoint.rs#L190-L306) · `issued_deposit_debits_trustline_credits_reserve_and_imports_once`, `certified_exit_redeems_exactly_once_and_preserves_solvency`, `canonical_checkpoint_clears_pending_burn_once_and_replays` |
| P7 rotation | [Drain predicate](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastswap_checkpoint.rs#L127-L152), [migration verification](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastswap_service.rs#L1773-L1906) · `migrated_committee_base_must_match_anchored_drain_root`, `committee_migrate_refuses_store_with_pending_fee_burn` |
| P8 wallet | [Wallet acceptance and restart case](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastswap_service.rs#L3765-L3902) · `six_validator_three_wave_lifecycle_is_terminal_and_restart_idempotent`, `replacement_relayer_reconciles_accepted_terminal_without_resubmission` |
| P9 activation | [Epoch-one bootstrap](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastswap_control.rs#L39-L97), [service height check](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastswap_service.rs#L1563) · `governance_bootstrap_binds_payload_and_installs_epoch_one_atomically`, `canonical_activation_height_gates_swap_votes_fail_closed` |

## Appendix C. Benchmark runs and conditions

| Run and conditions | Timed result |
| --- | --- |
| Series II, June. | Wallet to certificate 55 ms p50 / 58 p95. |
| Series II, six validators across Europe, New Jersey and Singapore. | Certificate 183 ms p50 / 186 p95. |
| November devnet, five available signers of six across three continents. | Cold SSH-forwarded TCP r1 p50 was 6,796 ms direct / 7,342 ms x402. |
| November 28 devnet, r8, same five available signers, persistent direct TLS. | Direct certificate 273.0 / 306.6 ms p50/p95. |
| FastSwap, July release build, six local TCP processes, persistent wallet, 100 warm swaps plus one cold. | Terminal receipt 210 ms cold, 125 / 133 / 134 ms warm p50/p95/p99. |

**Series II, June.** Three European validators, native TCP, co-located client, 25,000 owned orders. Same fleet, 25 account transfers. Ordered account submission to finality 152 / 162 ms on that particular fleet. [Series II measurements](https://postfiat.org/blog/postfiat-l1v2-fastpay-latency/)

**Series II, six validators across Europe, New Jersey and Singapore.** Historical four-of-six configuration, persistent TCP, 5,000 orders. Today’s six-member payment quorum is five. [Latency baseline](improving-fastpay-latency.md)

**November devnet, five available signers of six across three continents.** Direct sign plus apply, 15 trials. x402 challenge through success, 10. With the Phase 0 cache and persistent connections, r3 p50 was 1,488 / 1,471 ms. Co-located client sign plus apply fell from 5,317 to 52.4 ms. [Phase 0 measurements](improving-fastpay-latency.md)

**November 28 devnet, r8, same five available signers, persistent direct TLS.** 50 sequential direct payments, 50 co-located client/facilitator HTTP payments, 32 concurrent calls. Trial crossed 19 blocks. Direct quorum apply 563.8 / 596.0. HTTP 402→200 in certificate mode 321.7 / 350.2. Eight concurrent callers sustained 9.33 calls/s in the 32-call burst. Co-located sign alone 11.7 / 18.3 ms. [Repository handoff](../handoffs/2026-11-28___antigravity__fastpay_r8_zero_redb_hot_path_and_docs.md) · [Published run](https://postfiat.org/blog/sub-second-post-quantum-fastpay-x402/)

**FastSwap, July release build, six local TCP processes, persistent wallet, 100 warm swaps plus one cold.** Warm stage medians were 4 ms dual signing, 7 preview, 27 prepare, 37 decision and 33 effects. Each phase returns at five votes. Six-replica repair follows. No equivalent timed WAN receipt was identified. [Release record](fastswap-v1-implementation-status-20260714.md)

The earlier planning estimate for an ordinary payment was 3.8–5 s. November supplied no paired account-payment trace. The 152 ms Series II control above was measured on the same three-validator fleet as its 55 ms FastPay result.

## Appendix D. Storage measurements and how to reproduce them

The table gives payload or file lengths in decimal bytes. A million operations at B bytes each is B MB, or B/1,000 GB. The million column is a linear projection for the stated shape. Present lifetime limits prevent a million new FastPay fences in one ledger. Page allocation, filesystem metadata, database journaling, replication and backup copies are additional.

The same certificate may contribute to several rows. For long-term capacity, start with the ledger and retained proofs. For disk throughput, start with the journal and files rewritten at each block.

**Archive measurement.** At devnet block 2,259, 777 confirmed fences filled 41,502,134 B of a 47,262,406 B compact ledger record (87.812%). The separately compacted JSON fence objects used 41,501,356 B, or 53,412 B each on average. Their certificate values alone used 40,848,757 B.

Removing those values and their field framing from this re-encoding leaves 824.90 B per fence object. This is a projection of the smaller fence, with the certificate still retained elsewhere. It is neither a hard limit nor a disk saving of 88%. [Archive measurements in PR 506](https://github.com/postfiatorg/postfiatl1v2/blob/d5d400b3e9f41e45bb32b09b448c563d4a3a278c/benchmarks/ledger-growth-profile-20261204/fence-certificate-sizes.txt) · [Reviewed size calculation](fastpay-storage-performance-v1.md#size-and-time)

**One payment and one swap, measured offline on the original [lane fixture revision](https://github.com/postfiatorg/postfiatl1v2/commit/ed1ec35fb).** FastPay used one 100-atom coin at the active-storage fixture, one 99-atom output, a fee of one before fee v1 activated, five votes in a committee of six. A separate ordered transfer triggered its block. FastSwap used the six-validator service fixture, four inputs, six outputs, two fee atoms, and three five-vote QCs. Read one validator before any repair or snapshot compaction. Values can change with input IDs, signatures, committee size and serialization. GB below means decimal GB per million identical operations.

| Per operation on one replica | Current bytes, stated boundary | Per million at that shape | Proposed permanent budget |
| --- | --- | --- | --- |
| FastPay · ledger | +49,438 B compact payment view (32,554 → 81,992), including 49,367 B fence with 48,618 B certificate. Same fence verified after block commit. | 49.438 GB net, including 49.367 GB fences. Historical archive instead averaged 53.412 GB of fences per million. | ≤1,536 B direct confirmation metadata for one input, plus the single proof with its key and the change in live objects. |
| FastPay · block | +49,398 B for the first direct effect field in compact JSON (proposal with/without: 60,898/11,500). The field is the same in BlockRecord. | 49.398 GB if one per block; a later element costs 49,368 B. | One verified full witness in historical block data. The proof service reads those same stored bytes. |
| FastPay · block-history indexes | +50,217 B of logical redb entries at anchor. Anchor key/value 114 + 49,493 B; order lookup 113 + 497 B. | 50.217 GB of index entries, separate from the ledger and block. | Use compact anchor and order lookups without copying the full fence. |
| FastPay · local safety files | +526 B signing-lock WAL, still 526 at anchor. +53,472 B speculative WAL at apply, 0 after anchor. | 0.526 and 53.472 GB of writes before any compaction. Speculative retained growth 0 after each anchor. | Preserve signing exclusivity and the certified spent guard across restart. Reclaim speculative inverse data only after resolution. |
| FastPay · replaceable sidecars | Ledger sidecar 33,352 → 82,790 B at block commit. Tip-generation sidecar 678 → 679 B. | 49.438 GB net ledger-sidecar growth at this shape. Gross bytes rewritten depend on the whole previous ledger and block schedule. | A bounded tip reference and affected cache rows. No second permanent full-ledger copy per payment. |
| FastSwap · primary state and block during swap | 0 B and 0 B on the prefunded three-wave path. | 0 GB each before shared anchors. | 0 dedicated primary rows or transaction bytes per trade. |
| FastSwap · lane state | Full pretty-JSON state-file representation 162,110 → 244,630 (+82,520 B). Compact field deltas: live objects +16,462; swaps +1,280; tombstones +582; pending burns +242 B. | 82.520 GB projected for that serialized delta. It includes net creation of two live objects. | ≤704 B terminal metadata including four spent guards, plus net live value rows and one served terminal bundle. |
| FastSwap · journal and side files | 49,771 B WAL. Three vote files 12,778 + 12,948 + 13,024 B; two QC files 63,873 + 64,602 B. | 216.996 GB of payload writes. Wallet session separately encoded to 296,822 B; excluded from validator totals. | Covered journal and temporary round records reclaimable only after verified repair. One retained terminal bundle under the scheme- and roster-specific limit in §5. |
| FastSwap · checkpoint shared by N swaps | At N=1 the synthetic anchor added 72,183 B to primary ledger (43,133 → 115,316), including the 72,149 B QC and balance/field framing. Checkpoint transaction compact JSON payload 72,206 B (QC + 57). | At fixed envelope and N=1: 72.183 GB ledger, 72.206 GB transaction payload. Divide by N for the same-size shared anchor. | ≤1,024 B reference with variable lists committed by their roots, plus one separately bounded proof per checkpoint. Historical block payload and reserve/bridge records are additional. |

**Proposed permanent budget · FastPay · block.** The hot fence carries the digest.

**Current bytes, stated boundary · FastPay · block-history indexes.** Each value includes 49 B authentication framing.

**Current bytes, stated boundary · FastPay · local safety files.** Legacy journal 0 throughout.

**Current bytes, stated boundary · FastPay · replaceable sidecars.** Both were unchanged by direct apply.

**Current bytes, stated boundary · FastSwap · journal and side files.** Total files excluding WAL 167,225 B, total including WAL 216,996 B.

**How to check the counts.** In the [active-storage payment fixture](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/tests/fastpay_payment_safety.rs#L2917-L3172) and its [apply and anchor test](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/tests/fastpay_payment_safety.rs#L3174-L3428), compare compact Serde JSON lengths before and after its first five-node apply, then anchor that payment alone. Compare the serialized proposal with its effects field cleared. Take file lengths before sign, after apply and after commit.

At the history-index insert, count the raw key and authenticated value lengths. The two JSON payloads were 49,444 and 448 B. [Index writer](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/storage/src/transactional.rs#L1548-L1584) For the [three-wave swap fixture](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastswap_service.rs#L3765-L3859), size the canonical state-file encoding before/after, validator-0’s WAL and five proof files after effects, and the wallet’s durable JSON.

For the checkpoint, initialize primary reserves from the prefunded objects, build the checkpoint on that terminal state with no predecessor and sign with five members. Measure primary ledger length before and after anchoring. The checkpoint transaction figure counts the archived transaction body only. A block header, batch envelope, receipt and allocating database pages add shared bytes.

The state-file delta is a representation cost; this fast path actually appended the WAL and proof files. Do not add a snapshot rewrite to the per-swap immediate writes.

The four FastPay records grew by 49,438 + 49,398 + 50,217 + 49,438 = **198,491 B**. That excludes the separate 526 B signing log still present after the block.

The fixture replaces a 20-byte test input ID with a 64-character output ID, adding 44 B to live object text. Using a 64-character input would add 132 B to the measured JSON fence (three occurrences). The first payment also creates JSON array framing: 28 B in the ledger, 31 B in the block and 28 B in the ledger snapshot file. These are fixture deltas, not a constant physical disk charge.

As a cross-check on the payment budget, the same fixture’s compact fence value is 604 B under the reviewed V1 commitment codec. With its 62 B key, 98 B spent entry for a 20-byte input ID and 111 B digest entry, this costs 875 B before the shared count row. Its canonical certificate is 48,339 B plus a 68 B certificate key. Thus one complete **retained** direct decision in the reviewed historical encoding is 49,282 B plus shared counters, live money and block history, even though the hot metadata fits under 1,536 B.

With a 64-character input ID the four metadata terms become 62 + 692 + 142 + 111 = 1,007 B, plus 302 B per extra input. Using raw 32-byte IDs gives 911 B and 206 B respectively. These are encoding calculations. Measure the new binary profile separately.

**Where the second copy goes.** A second payment in the same JSON effects array adds its encoded fence length plus one separator. The first also creates the otherwise omitted field. Transactional storage indexes confirmation and block position. The anchor lookup stores the complete fence again. The order lookup maps the order to its block and position.

Their encoded keys and values, tree pages and history retention depend on the backend and tip. The commit also rewrites the ledger snapshot sidecar, which includes existing state. Attribution of a complete database-page write or snapshot file to every enclosed payment would multiply the shared work. Measure logical deltas against a matched block and report physical writes separately.

R3’s older pretty-JSON journal measured 59,220 B for one effect. Current FastPay WAL frames are 12 B plus the CBOR effect with its fence, inverse objects, optional prior unwrap account and retained tip. Truncate a covered local prefix only after its anchor is durable. [FastPay indexes](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/storage/src/transactional/fastpay_index.rs#L169-L262) · [WAL framing](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastpay_recovery_node.rs#L949-L965) · [Commit cleanup](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/node/src/fastpay_recovery_node.rs#L1896) · [Old journal measurement](improving-fastpay-latency.md)

A FastSwap WAL record is four length bytes, compact JSON payload and a 48-byte integrity tag. Bytes vary even for a fixed vote count because JSON encodes raw signature bytes as decimal arrays. Additional rounds, alternative signer subsets, catch-up, exits and wallet outboxes change the bill. Each checkpoint transaction carries a certificate. Each stored anchor retains the certificate, including the checkpoint in each vote.

For a batch of N swaps, allocate its primary block transaction bytes/N and its net new ledger bytes/N once. Report deposits and redemptions separately. Redeemed claim IDs and imported deposit IDs have continuing replay value. Reserves are stock per asset, never one reserve per swap. [WAL framing](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/storage/src/fastswap_store.rs#L1540-L1575) · [Primary checkpoint transaction](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastlane_primary.rs#L228-L264) · [Retained anchor](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/execution/src/fastswap_checkpoint.rs#L273-L305)

## Appendix E. Proof-size calculation and fixture checks

**How to reproduce the calculation.** Use the one-input payment and four-input, six-output swap fixtures linked above. Let K and S be the public-key and signature lengths in bytes. They are 1,952 and 3,309 for ML-DSA-65, or 2,592 and 4,627 for ML-DSA-87. For q signers the binary vote set is V = 54 + q × (5 + S). One vote set at five signers therefore costs 16,624 B or 23,214 B. [Signature sizes](signatures-multischeme-v1.md)

- **Payment.** The measured unsigned JSON order is 4,650 B, including one recipient key in hex. In both columns its length O is 4,650 + 2 × (K − 1,952). For today’s column serialize the tagged transfer certificate with that order, a hex owner key and signature and voters named `validator-0` through `validator-(q−1)`. The five-vote result matches the measured 48,618 B envelope.

The compact body takes 7 + O + K + S + V bytes. Allow one byte each for version, operation and owner scheme, and four for the order length. Keeping the full order makes the owner authorization independently verifiable.

- **Swap, compact.** The canonical intent measures 4,988 B with two owner keys. The canonical effects measure 13,462 B with six output keys. Add 8 × (K − 1,952) for the change of scheme. In role order add two scheme tags and two raw owner signatures.

Each QC uses one shared vote signing prefix plus V. The measured prefixes are 265 B for lock, 313 B for decision and 361 B for effects, after removing the 4-byte length and 11-byte signer name that the verifier reconstructs. The full proof adds 22 B for version, lane kind and five 4-byte component lengths.

Thus every byte in the signed intent, effects and three phase messages can be reconstructed. [Intent, effects and vote signing bytes](https://github.com/postfiatorg/postfiatl1v2/blob/3e0eeaffd1edcbb87d14749c0d1d11904a9c031c/crates/types/src/fastswap_types.rs#L1050-L1304)

- **Swap, current JSON.** Serialize a five-element array of signed intent, effects, LockQC, DecisionQC and EffectsQC with no whitespace. Fix the fixture’s other field widths. For reproducible decimal-array sizes fill each K- or S-byte field with 0 through 255 repeated to length. Use the requested quorum and roster size and the same numbered signers as FastPay.

At six members the signed intent and effects together have 9,524 B outside ten key arrays and two signature arrays. Each one-digit signer adds 981, 1,154 or 1,315 B in the respective phases before its signature array and array separator. Include the QC field wrappers and the outer array.

In the actual five-vote rerun the proof components totaled 296,932 B with that outer framing. Decimal widths account for the difference from the modeled 296,837 B. The 216,996 B of validator writes above measures files touched at settlement, a different boundary.

For each fixture measure delta of all live rows, incoming gross writes, block/archive bytes, proof-store bytes, WAL high-water mark, snapshot at cut and bytes after restart/compaction. Repeat for cancellation, multiple signer sets, maximum inputs, maximum roster and a full recovery window.

Two independent nodes must restore identical roots, serve the same receipt and reject a second spend. Memory or disk exhaustion before settlement is an admission failure. No production qualification of these limits has been recorded.
