# FastPay

## 1. What it does

**Matching receipts from five of six validators settle a payment without a block.** Alice signs an order. Once Bob has those receipts, he can spend the coin immediately. A committed block also settles the payment, even without receipts.

**The way of a payment**

| Step | What happens | Rules |
| --- | --- | --- |
| 1. Order | The owner signs which coins go to whom, and sends the order to all validators | FPAY-1 to 5 |
| 2. Vote | Each validator checks the order, locks the coins for it and signs a vote | FPAY-6 to 8 |
| 3. Certificate | Five votes make a certificate. Each validator that carries it out signs a receipt | FPAY-9 to 14 |
| 4. Settled | Five matching receipts or a committed block settle it | FPAY-15 to 18 |
| 5. Block | Blocks record payments. At handover all locks fall | FPAY-19 to 29 |

**Words used throughout**

| Word | Meaning |
| --- | --- |
| Committee | The validators that vote on orders and on blocks in one epoch |
| Quorum, q | Enough members to decide: five of six |
| Epoch | At least one day with a fixed committee and fixed settings |
| Coin | An amount of PFT with one owner. It is spent as a whole |
| Certificate | An order with the votes of q members |
| Receipt | The signed word of one validator that it has carried a certificate out |
| Hand-in list | The certificates that a validator has carried out and that no block holds yet |
| Ledger, working state | The ledger is what the blocks say. The working state is the ledger plus the validator's hand-in list |
| Ready, End | The signed words with which members begin and finish the end of an epoch |

This is the protocol of two papers, applied to coins that have one owner:

- **FP**: [FastPay: High-Performance Byzantine Fault Tolerant Settlement](https://arxiv.org/abs/2003.11506). Votes, certificates, deposits and exits.
- **SL**: [Sui Lutris: A Blockchain Combining Broadcast and Consensus](https://arxiv.org/abs/2310.18042v5), version 5. Coins with versions, receipts, the hand-in to consensus and the end of an epoch.

Where the papers leave a choice, part 10 names the precedent in Sui `mainnet-v1.49.2` or marks the rule as our own. "SL 4.1" is a section of a paper, "part 5" a part of this document.

**Speed.** Validators sign with ML-DSA-87, a signature kind that also resists quantum computers. Such signatures are large and cannot be combined into one, so the certificate of an ordinary payment has about 28,000 bytes. A block of 2,000,000 bytes holds at most 71 of them. Short peaks can be faster than the blocks. The lasting speed cannot.

**Status.** Most of the code is still to be written. The header records the result of each start attempt (part 8). The payment rules take effect when epoch 1 opens.

- *Proved in Lean, about the protocol and not about code:* no coin has two certificates in an epoch, no coin is spent twice, a settled payment survives the end of an epoch, a changed key makes no second certificate, and no money is made or lost. Part 10 has the names.
- *Also proved:* a closing epoch ends under the progress assumptions. Under A4 one honest holder suffices if enough of its proposals commit to clear the entries ahead and include the certificate before handover (FPAY-22). Every settled payment must be in the ledger by H, the last block that can hold payments.
- *Not proved:* that the Ready words come, how many blocks a closing takes, and the numbers for V and for the limits of a block.
- *Assumed:* A1 to A4 below.

| Question | Answer |
| --- | --- |
| Which money? | PFT only. An asset that its issuer can freeze or take back has two masters, and it moves in ordinary blocks. |
| What does the user wait for? | Two round trips for receipts. |
| What if a user signs two orders for one coin? | At most one of them can get a certificate. If neither does, the coin is free again in the next epoch. |
| What if the network is slow or full? | Payments wait. They are never paid twice, and a settled one is never lost. |

## 2. Model and assumptions

There are n validators and at most f of them are faulty, with n ≥ 3f + 1. A faulty validator may lie, stay silent or vote twice. The quorum is `q = floor(2n/3) + 1`. This chain has n = 6, f = 1 and q = 5.

Two groups of five out of six share at least four members, and at least three of those are honest. Every safety argument below uses this.

- **A1, faults.** At most f members of a committee are faulty in one epoch. A validator that has lost part of its stored state counts as faulty until the next epoch begins. Honest members of past committees never give away their old keys (SL 5).
- **A2, memory.** An honest validator writes a lock to disk before it votes, and a certificate before it answers.
- **A3, cryptography.** Signatures cannot be forged, and digests do not collide.
- **A4, consensus.** All honest validators see the same blocks. The right to propose a block passes around the validators, and blocks proposed by honest ones keep being committed. Messages between honest validators arrive in the end.

Safety needs A1 to A3 and agreement on blocks. Progress needs all of A4 (SL 2.1, 2.2, 5).

| Symbol | Meaning |
| --- | --- |
| n, f, q | Committee size, fault bound and quorum |
| B | Bytes charged for the certificate or signed deposit |
| `p`, `give(p)` | Storage paid for a coin and returned on spending it |
| V | Limit on certificates awaiting commitment at a validator |
| X | Block time |
| h, F, C | Attempted opening height, FastPay start and Cobalt start |
| o, e | Opening and first eligible heights of a candidacy |
| H | Height where End reaches quorum |

## 3. Orders and coins

A **coin** has an ID, a version, an owning account and a value. It stores the address of the account, not a key, and the amount that was paid for its place in the ledger (FPAY-14). A **reference** is the pair of ID and version. The ledger holds each unspent coin once.

**FPAY-1. The order.** An order names

- the chain, the paying account, and the number of the account's key that signs,
- the last epoch in which it may be voted,
- 1 to 64 coin references without repeats,
- for a payment, 1 to 8 outputs, each with an account and a value; for an exit, one account to credit and at most one output for the change,
- the fee and up to 4 memos with together at most 512 bytes of content.

The owner's signature covers all of it.

**FPAY-2. Coin IDs.** The ID of a new coin is the first 32 bytes of `SHA3-384("postfiat.fastpay.coin.v2" || 00 || order digest || position)`. The position of the output is a big-endian u64, starting at 0. For a deposit the tag is `postfiat.fastpay.deposit-coin.v2`, the digest is that of the deposit, and the position is 0. A new coin always has version 1. The field stays because coins from before the start have other versions.

*Why:* everybody can compute ID and version from the order alone. IDs never come back, because an order spends its coins and a deposit uses up a sequence number of its account.

**FPAY-3. Sums.** Let `p` be the amount paid for the place of a coin and `give(p)` the part that comes back. Then an order must satisfy

```text
value of the coins spent + sum of give(p) over them
  = outputs + amount credited + fee + sum of p over the new coins
```

All values are whole atoms, and the arithmetic is checked. Every output is above zero, and so is the amount credited by an exit. All coins are PFT. 1 PFT is 1,000,000 atoms.

**FPAY-4. The fee.** The smallest fee at the initial [settings](cobalt-v2.md#appendix-b-settings-and-switches) is

```text
units = 25 + ceil(B / 512) + 16 × q + number of coins spent + 128 if the owner signs with SLH-DSA
fee  ≥ units × reference price of the epoch
```

`B` is the size in bytes of the certificate for this order with exactly q votes (Appendix A). The kind of the owner's key fixes the length of the owner's signature, so everybody computes the same B before the first vote exists. The fee is burned.

The **reference price** is an amount in atoms for each unit, fixed for an epoch. A member sends its quote in its Ready word (FPAY-24). At handover sort the bounded contributions below from high to low and take the one at place n − q + 1 as the price. For six members this is the second highest. The start decision sets the price of epoch 1 (FPAY-33). Each member of the next committee counts with exactly one quote:

| Member | Its quote |
| --- | --- |
| Its Ready counts under FPAY-24 | The one in that word |
| It has none, but it is in the running committee and has named a quote in a Ready word that came into force at or since it last joined | The last such quote |
| Everybody else, also one that was away and comes back | The running price |

**Bound for the incoming epoch.** Let `M = 2^64 − 1`. For the first four fee settings `(a, b, c, d)` in Appendix A take

```text
U(a,b,c,d) = a + ceil(824830 / b) + 171 × c + 64 + d
bound = floor(M / max(U(25,512,16,128), U(a,b,c,d)))
```

Use the incoming settings. This allows for 255 members, q = 171 and a 64-input certificate of 3,593 + 29,792 + 57 + 171 × 4,628 bytes. The original ceiling still applies if fees fall. At startup reject a configured quote of zero. At F reject a zero opening price. Require every opening price and signed Ready quote in 1 through the applicable bound.

**Sending Ready.** Use the member’s own quote if set, otherwise the running price. Sign and send the smaller of that value and the incoming bound. Reject a received Ready outside the allowed range without rewriting it.

With a running price of 100 and no own quote, a member sends 80 if the bound is 80 and 100 if the bound is 500. If all members send Ready with their quotes unset, the price stays at 100 unless the new bound is lower.

**At handover.** A member without a Ready word that counts is silent. Use its last qualifying signed quote as in the table, or the running price if none qualifies. Count `min(quote, bound)` for each member. For a silent member this affects only the calculation. The ledger keeps each member's last quote from a Ready word that came into force, beside the committee. Keep the actual signed amount even when it exceeds a later bound. Replay and restart must accept that history. At the start of [Cobalt](cobalt-v2.md#7-start), the former and new IDs count as one member (COB-21). Record the amount in a Ready word that took effect even when the sender used the running price. Never record a fallback for a silent member as a new quote.

**Who can affect the price.** The maker of the last block accepting Ready can leave out a word if enough others still close the epoch. The omitted member’s older qualifying quote then counts, or the running price if none qualifies. For two or three members q = n. The highest bounded quote sets the price, so one member can raise it alone.

Sui [records next-epoch quotes](https://github.com/MystenLabs/sui/blob/62b9f371e37e618b7048417e2d232d6cd678c967/crates/sui-framework/packages/sui-system/sources/validator.move#L404-L413) during the epoch and [weights them by stake](https://github.com/MystenLabs/sui/blob/62b9f371e37e618b7048417e2d232d6cd678c967/crates/sui-framework/packages/sui-system/sources/validator_set.move#L622-L641). The last proposer cannot omit an already recorded quote. This does not guarantee inclusion of a pending update. FastPay counts Ready words under FPAY-24.

*Why:* the fee pays for the work and for the room in blocks. The 128 units are what this chain already adds for an SLH-DSA signature in an ordinary transaction. The limit for signature work counts the same number (FPAY-20), so filling blocks with such orders costs nearly as much as filling them with ordinary ones. At least q bounded contributions are at or below the price. A carried quote need not express present willingness. Members earn nothing from it, because fees are burned. They still have a reason to quote well: they carry the cost of the load, and a price that is too low fills their blocks.

**FPAY-5. Only a certificate spends a coin.** Within an epoch a coin leaves the ledger only through a certificate (SL 3.3).

There is one operation of another kind. An account's root key can take back a coin that no present key of the account can spend, because its kind of key was retired. That operation may stand in any block, but it only records the wish. It takes effect at the next handover (FPAY-27), and only if the coin is then still unspent. The account is credited with the coin's value and `give(p)`, as after an exit.

*Why:* an operation that took a coin directly in a block would pass by the locks. A certificate for the same coin could exist, and validators could already have answered with receipts.

## 4. The life of a payment

### 4.1 The vote

**FPAY-6. Checks before a vote.** The wallet sends the signed order to all validators. A validator votes only when all checks hold:

1. The chain fields are ours, and the running epoch is not later than the last epoch named in the order.
2. The epoch is open (FPAY-19).
3. Every coin is unspent at the named version in the validator's working state (FPAY-12). All of them belong to the paying account.
4. The order names the account's present key, as the validator's ledger shows it. The kind of this key is accepted in this epoch, and the key signed.
5. Sums and fee are right. For an exit the validator does not look up the recipient's balance (FPAY-32).

For an unknown coin, answer "missing" with its reference (coin ID and version). For an unknown key number, answer "missing key". The order names one paying account and key number. Neither reply is final (FPAY-11). For an order already carried out, return the receipt instead of a vote.

**FPAY-7. One lock per coin.** For every coin the validator stores the entry `(epoch, coin ID, version) → order digest`. If an entry exists with another digest, the whole order is refused. The coins of an order are taken in the order of their IDs by one writer at a time, and their entries are written together or not at all. They are on disk before the vote leaves. The same order asked again gets the same vote.

**FPAY-8. What a vote says.** The vote signs the order digest, the epoch and the root of the committee (Appendix A). The wallet of this chain sets the order's last epoch to the running one.

*Why:* the epoch stands in the vote because the validator knows which epoch is running, and the owner may not. With the last epoch set, nobody can bring back an old half-voted order later.

### 4.2 The certificate

**FPAY-9. The certificate.** A certificate is the signed order with valid votes of **exactly q** different members of the committee, sorted by member, all for the same epoch and committee root. A wallet that has more votes leaves the rest out. Two certificates with different votes for one order are the same payment. Anybody may collect the votes and deliver the certificate.

*Why no coin has two certificates in one epoch* (proved in Lean: `no_two_certificates`): suppose there were two, for different orders. Each has five votes, so at least four validators voted for both, and at most one of them is faulty. An honest validator would have voted for two orders on one coin, which FPAY-7 forbids (FP lemma A.1, SL lemma 3).

### 4.3 Carrying it out

**FPAY-10. Checks on a certificate.** A validator checks a certificate from a user and one in a proposed block in the same way. It checks the chain fields, all votes, the owner's signature, the coins, the sums and the fee. The certificate must name the running epoch and its committee root. The epoch must be no later than the last one in the order. The validator repeats every check even if it has carried out the order before. For an exit it does not look up the recipient's balance.

For a user the validator looks up the coins and key in its working state. For a block it uses the ledger and the certificates earlier in that block. The order names the owner's key by number. The key and its kind must be allowed in this epoch (FPAY-30). FPAY-20 says how to replay a final block after deleting the votes.

*Why:* a certificate with a wrong content is refused even if more than f members were faulty (SL 5.2). And all validators judge a block alike, whatever each has carried out itself (proved: `all_judge_alike`).

**FPAY-11. What a user gets for a certificate.** The validator goes through these cases in this order:

| Case | Answer |
| --- | --- |
| 1. It has carried out this order in the running epoch | Its receipt, also under load and while the epoch closes. It keeps its receipts until the epoch ends |
| 2. A block holds this order | The height of that block |
| 3. The certificate is from an earlier epoch and in no block | "epoch over" |
| 4. Otherwise | It checks the certificate (FPAY-10) and carries it out (FPAY-12), or gives one of the answers below |

A valid certificate stays good until the epoch closes. Five replies decline it:

| Answer | Reason | What the wallet does |
| --- | --- | --- |
| "missing" with coin ID and version | Unknown coin. The validator keeps nothing | Delivers the earlier certificate, then this one again. If already recorded, retries when the validator has that block |
| "missing key" | Unknown key number. The validator keeps nothing | Retries when the validator has the block with the key |
| "try again later" | The validator holds too much that is in no block (FPAY-13) | Delivers it again |
| "closing" | The epoch is ending (FPAY-25) | Waits for handover and checks the ledger (FPAY-18) |
| "epoch over" | Earlier epoch, absent from this validator's blocks (FPAY-28) | Treats the answer as pending and checks before reissuing (FPAY-18) |

None of them touches a settled payment. A block may still hold the certificate while the epoch closes.

**FPAY-12. Write, carry out, answer.** In this order, the validator

1. writes the certificate to disk, on its **hand-in list**,
2. spends the coins and creates the new ones in its **working state**,
3. signs and returns the receipt.

The **receipt** signs the order digest, the epoch, the committee root and the digest of the result, which lists the coins spent, the coins created, any amount to credit and the fee. An exit credits its account when a block holds it, not in the working state.

*Why step 1 comes first:* a receipt is a promise that the validator will bring this certificate into a block, and part 5 rests on that promise (SL theorem 2).

**FPAY-13. Load.** While a validator has V certificates or more on its hand-in list,

- it checks a new order and writes the lock, but holds back the vote and answers "try again later",
- it takes no new certificate from a user or another validator and answers "try again later". It has not carried it out and gives no receipt.

After ten seconds the wallet retries the same order or certificate. All validators use the same V throughout the epoch. V is the single setting `load_limit`. Its initial value for six validators is ten times the number of largest certificates that fit in a block (FPAY-20), or 10 × 30 = 300. Changing a block limit does not recalculate V. The factor ten is provisional until measured (part 11).

Even under continuous payment requests and retries, the validator must be able to persist votes, timeouts and blocks. RPC must serve queries from a finished copy without opening the validator's live database.

*Why the lock is written all the same:* some validators may already have locked the coin for this order. A different order could otherwise take the lock at the others, and neither would get a certificate.

*Why there is a limit:* somebody can collect certificates and deliver them all at once. No validator takes more than V. So at the end of an epoch the hand-in lists of the honest validators hold at most V each, and the closing takes a limited number of blocks. Whoever wants to keep the lists full has to pay for every place that a block frees.

**FPAY-14. The storage price.** There is no limit on the number of coins. Whoever makes a coin pays for its place, and most of that comes back when the coin is spent.

- The amount for a new coin is `p = 88 × storage price of the epoch`. A coin has 88 bytes: ID (32), version (8), account (32), value (8) and `p` (8). The coin remembers `p`.
- When the coin is spent, the order gets back `give(p) = floor((9,900 × p + 5,000) / 10,000)`, which is 99 percent, rounded. Use at least 128 bits for the numerator.
- The ledger keeps a **storage fund**. Every `p` goes in and every `give(p)` comes out. The rest stays in the fund for good and is not burned.

Governance sets the price from the measured cost of keeping a coin (part 11). Coins from before the start have `p = 0` and give nothing back.

*Why:* `give(p)` is never more than `p`, so the fund always covers what it owes (proved: `fund_covers`).

### 4.4 Settled

**FPAY-15. When a payment is settled.** A payment is settled when q different members of the committee have signed receipts with the same order digest, epoch, root and result digest. It is also settled when a committed block holds its certificate, however many receipts the wallet has. From then on it is final (SL 2.3). The receiver's wallet may show it as paid.

**FPAY-16. The wallet checks for itself.** The wallet verifies votes and receipts itself, and knows the committee without trusting the server that connects it. It is delivered with the committee of one epoch. Each handover block (FPAY-27) names the new committee and carries the signatures of a quorum of the old one, so the wallet follows the handovers one by one.

*Why:* a server between wallet and validators can then delay a message, but it cannot make a payment look settled.

**FPAY-17. A received coin can be spent at once.** A coin created by a carried-out certificate can be spent on the validators that hold it, before any block (FP proposition 5.4, SL 2.3). A wallet gives a validator that lags behind the earlier certificates it is missing. The receiver learns of the coin by asking the validators (FPAY-34), or the sender hands the certificate over directly.

*Why this always works:* at least q − f honest voters of each certificate have carried out the certificates before it, so the wallet can find them (SL lemma 10).

**FPAY-18. One order per coin.** All devices sharing a key share **one list** of open orders. Save the signed order before sending it. After an interruption resend the same order. Never sign another for that coin in the same epoch or sign without the list (FPAY-34).

Treat "unknown" as pending. Before reissuing, verify handover block H + 1. Also check every committed order of the old epoch through H to confirm the digest is absent, or verify that all original inputs remain unspent at handover.

*Why:* without one list, two devices can sign different orders for the same coin. Then perhaps neither gets a certificate, and the coin waits for the end of the epoch. Nothing is lost, and nobody else is harmed.

## 5. From the certificate into a block

A block is the lasting record. Every node can replay it without having seen a payment vote or a receipt.

**FPAY-19. States of an epoch.** The ledger holds the epoch number, its state (**open** or **closing**), the running committee, the previous one and the next one with its settings. The epoch begins at the time X of block F (FPAY-33) or H + 1 (FPAY-27). The ledger records X at the start of the next block. A checkpoint at F or H + 1 carries X beside the ledger.

**FPAY-20. What a block may hold.** Follow the order for its kind in [BLK-1](block-rules-v1.md#blk-1-kinds-of-block) and the limits in [BLK-2](block-rules-v1.md#blk-2-limits-on-bytes-and-work).

Before signing, check every certificate under FPAY-10. Use only the block and ledger. Ignore local receipts and queues. Each input must be unspent in the ledger or come from an earlier certificate in the list. Spend it only once.

**Who can follow the blocks.** Starting from a trusted committee, another chain can verify each height, parent ID, header and block votes without execution ([BLK-3](block-rules-v1.md#blk-3-header-and-votes)). Check the block ID tag to identify the signed format. A shared tag could fool an old reader that cannot see inside `payload_hash`. In the new format the next root names the next block’s signers, independently of the changing candidate (FPAY-24). Check that committee against the signed root before accepting its votes. Check bridge exit proofs against the root in the recording block.

**What is kept for good.** Before voting, validators check every field of the [header](block-rules-v1.md#blk-3-header-and-votes) against the block and ledger. Each certificate gives a pair of digests. The digest of the ordered pairs enters `payload_hash`. Only the votes digest covers FastPay v2 certificate votes. No signed field uses a hash, batch ID or other value computed from full FastPay v2 certificates. Keep the header, the block votes and each pair with its order and owner's signature in block order. Once the block is final a validator may delete the rest of each certificate.

**Replay after deletion.** The validator recomputes the content digest from the pairs, then `payload_hash` and the block ID. It verifies the block signatures. There must be exactly one signed order per pair. At each position the validator computes the paid digest from the order and the owner's signature and compares it with the paid digest in that pair. It checks the order, the owner's signature and the effects under FPAY-10 in block order, using the epoch and committee root in force for that block. For the deleted epoch, root and votes of each certificate it relies on the quorum that checked them before signing the block. The signed list still binds the votes digest. The deleted signatures themselves can no longer be checked.

*Why delete votes:* the signing quorum already checked them. They take four fifths of a certificate.

**FPAY-21. No block is refused for a missing payment.** A validator that holds a certificate the block does not contain votes for the block all the same. The certificate waits for a later block.

*Why:* leaving something out cannot undo a payment, because a block cannot hold a contradicting certificate. There is none.

**FPAY-22. Handing in.** Keep each certificate you carry out on disk until commitment or epoch end (FPAY-28). Restore the hand-in list on restart. When proposing a block, proceed as follows.

1. Take valid **Ready and End words** first (FPAY-24).
2. Keep **one queue** for certificates and other transactions. Give each governance, shielded or bridge action batch one place. Append entries in arrival order. Preserve arrival numbers across restarts. For older entries without numbers, preserve order within each family. Break ties by canonical family order (see [mempool selection, §3.2](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/mempool-and-ordering-v1.md#32-batching-deferral-and-eviction) for transparent transactions).
3. Refuse entries that alone exceed a running limit (FPAY-20). Remove them if already queued. Remove an entry when a committed block carries it out or it can never become valid. Keep it if only the remaining room was too small.
4. **During closing**, take all queued certificates before other transactions. Propose a transparent block whenever valid Ready or End words wait. Do the same while closing with certificates queued. Otherwise the first eligible entry fixes the kind.
5. Skip entries of another kind or otherwise unable to stand yet, such as those missing a predecessor. Keep their places. Stop before the first eligible entry that would exceed a block limit. Leave it in place for the next proposal.

Check the whole block before proposing it. If the selection fails, propose a smaller one that passes.

Fees buy no priority. Exchange listed certificates with other validators. Treat them like users' certificates. On commitment apply the block. Remove its certificates. Rebuild the working state over the ledger.

*When one honest holder suffices.* Under A4 enough of its proposals must commit before handover to clear the entries ahead and include the certificate by H. The holder has already carried out any certificates it depends on, so they precede it or stand in blocks. Each committed turn either includes it or removes at least one entry ahead. Only Ready and End can pass it, once per member and kind per candidacy. Only governance decisions and signature retirements change the root. Finitely many such changes during the wait mean finitely many words. Other transactions need repeated turns while the epoch is open. Only finitely many certificates pass them during closing.

Handover can come first for a pending payment. Every settled payment is in the ledger by H (FPAY-28).

## 6. The epoch and its end

An epoch can begin closing after one day. Its end frees coins that are stuck between two orders, lets the committee change and lets validators forget old locks. FP has no such end and leaves a doubly signed coin locked for ever. This chain follows SL.

**FPAY-23. Fixed within an epoch.** The members of the committee and their keys, the fee rules, the storage price, the load limit, the limits of a block and the accepted signature kinds stay the same for the whole epoch. A governance decision about any of them is recorded when it is made and takes effect at a handover (SL 4.2). This also holds for removing a validator: until the handover it counts among the f faulty ones.

**A signature kind that is retired at some height.** The last accepted owner kind cannot be retired. When a block reaches that height while the epoch is open, the kind goes from the settings of the next epoch. Apply the retirement at block end, after any words (COB-17). So the root of the next committee changes, and Ready words for the old root no longer count. If the epoch is already closing, or the words of this very block close it, the change waits for the handover after the next. If the handover block itself reaches the height, the kind goes from the settings of the epoch after the one that it opens. From that height on, no decision can name settings that accept this kind. Accounts with a newer kind of key go on.

**FPAY-24. Ready.** Here the next committee is the candidate for the next epoch. The day ends with the first block whose time is at least 86,400,000 ms after the beginning of the epoch.

**When a candidate changes.** A candidacy opens with the epoch or when the candidate root at block end differs from the one at block start. Record that height o. Clear pending Ready words and quotes even if the root has appeared before.

**When a member can sign.** Leave e absent until the first final block at or after o whose resulting state meets the bridge checkpoint rule. Record its height as e. Evidence is required only with a registered route and a next bridge roster different from the current one. If the rule is already met or does not apply at o, then e = o. Keep the evidence if the next roster stays the same. In A→B→A→B a returning roster needs fresh evidence whenever required. Every new candidacy needs fresh signatures.

Once the day has ended and e is known, each candidate member with the full ledger signs Ready. Its quote counts under FPAY-4. When blocks hold a candidate quorum of Ready words, closing begins. The candidate is then fixed. Later decisions wait for the following handover, including candidate changes due in the closing block (COB-17).

**Admission.** Broadcast both kinds free to running validators (FPAY-22). Check each signature against the membership, epoch and root at block start. For Ready check both signed block IDs, ID(o) and ID(e), and the incoming quote bound (FPAY-4). Reject invalid words. Reject repeat signers per kind throughout this candidacy.

| Word | Committee for signer, epoch and root | Required at block start |
| --- | --- | --- |
| Ready | Candidate | Open, day ended, e known and strictly below this height |
| End | Running committee | Closing, fewer than q Ends |

**Extra words count.** All Ready words of the block that completes the quorum are valid, and their quotes count. The state is *closing* for every block after it. All End words of block H (FPAY-27) are valid too.

*Why they come first:* payments wait while an epoch closes, so nobody may lengthen the closing by filling the queue. The words cannot fill blocks themselves, because each member has only one of each per candidacy.

**FPAY-25. Closing.** A validator that has committed the block with the last needed Ready gives no more votes on orders and takes no more certificates, neither from users nor from other validators. It answers "closing". It still answers questions and gives receipts it has already signed, and it still proposes, votes on and applies blocks. The certificates still open are on the lists of the validators that carried them out, and each hands in its own, before all other transactions (FPAY-22).

**FPAY-26. "All mine are in."** This word is possible only while the epoch is closing and the validator has stopped under FPAY-25. When a committed block holds every certificate on a validator's hand-in list, the validator writes the word **End** to disk, signs it and sends it out. It says that everything this validator has carried out in this epoch is in the ledger. After that word it carries out certificates of this epoch only from blocks.

**FPAY-27. Handover.** Let H be the block that brings the number of End words of the running committee to q. All certificates in H still count. Block H + 1 is the handover block. It records the next epoch number, the next committee and the state *open*, and it carries out the recorded wishes of FPAY-5. It holds no words, no certificates and no other transactions, so nobody has to ask which epoch they belong to. The old committee signs H + 1, the new one signs from H + 2 on. The first votes of the new epoch are given after H + 1 is committed.

From C, freeze the candidate’s network addresses with the candidate under FPAY-24. An address alone changes neither committee root nor candidacy. Changes in the closing block through H + 1 wait one more handover. After commitment use the [incoming routes](networking-v1.md#r2-match-the-topology-to-the-round) for H + 2 even for a member absent from every start file. A missing connection never changes the signing set.

**FPAY-28. A clean start.** When a validator commits H + 1 it

- takes back every carried-out certificate that is in no block, by dropping its working state and starting again from the ledger,
- deletes the locks and the hand-in list of the old epoch.

Both happen in one write to disk together with the block, before its first vote in the new epoch. A crash leaves either everything or nothing of it. A certificate of an earlier epoch has no effect from then on, at the vote, at delivery or in a block.

**A settled payment survives** (SL theorem 2, lemma 15). A committed payment already stands. Otherwise the receipt and End quorums share an honest signer (at least three with five of six). Each such signer checked inclusion before signing End. Thus every settled payment is in the ledger by H (`settled_survives`). Only unsettled payments can roll back (`takes_back_only_unsettled`).

**A stuck coin comes free** (`locks_fall`). After H + 1 no lock is left. The coin is still in the ledger, and its owner may sign again under FPAY-18 (SL theorem 6).

**Closing with six validators.** Once a quorum has stopped voting, no new certificate can arise. Each honest validator has at most V certificates to hand in. If all have the same ones, 300 of the ordinary kind need 5 blocks. In the worst case the five honest lists have nothing in common. That makes 1,500 certificates, and each list needs 5 blocks of its own validator. That is 25 blocks, or 50 if all are of the largest kind. Turns of a faulty proposer come on top. Then five End words follow, at the front of the next blocks. A validator that lags and does not know yet that the epoch is closing does no harm: together with one faulty validator it is far from five votes or five receipts.

**FPAY-29. A validator that lost its memory** gives no votes, receipts or End words before the next handover. It may have forgotten a lock. Meanwhile it follows the blocks. With six validators the chain can bear one such validator, and then no other fault.

## 7. Keys, deposits and exits

**FPAY-30. Changing the owner's key.** Accounts on this chain can change their key, in a block. The change gives the new key the next number. For each key the ledger notes the epoch in which it became the present one and the epoch in which it was replaced.

- **At a vote** only the present key counts, as the validator's ledger shows it.
- **In a certificate of epoch e** a key counts if it was the present key at some moment of epoch e, that is, if it began in e or before and was replaced in e or later, or not at all. An older key is refused by every check, also when a block is replayed.
- **In both cases** the kind of the key must be on the list of accepted kinds in the settings of that epoch.

*Why:* a certificate made under the old key stays valid until its epoch ends, so no settled payment is lost. A key from an earlier epoch can never authorise anything again, whatever the voters did. Validators may see the change at different moments. That is harmless for safety, because the lock is on the coin and not on the key (proved: `key_change_makes_no_second_certificate`, `replaced_key_is_dead`). The papers assume that an owner's key never changes.

An order that had some votes under the old key when the change came may never reach q votes. Its coin is free after the epoch. A wallet that changes a key on purpose therefore finishes its open orders first. A thief can use a stolen key until enough validators have committed the change.

**FPAY-31. Deposit.** A signed account transaction in a block takes the amount, the fee and the storage amount `p` from the account and creates one coin of that amount for the same account. The amount is above zero. The deposit puts `p` in the fund and burns the fee. The deposit names `p`, and the block refuses it if that is not the amount of the running epoch. It also names the last block height at which it may stand in a block. The account's present key signs the deposit, and its kind must be accepted in this epoch. If the guard of the account is switched on, its root key signs the same bytes as well, as today. A validator can vote on the coin once it has committed the block. The smallest fee, in atoms, at the initial settings is

```text
max(22, ceil(B / 512) + price of each signature + 10)
```

`B` is the size in bytes of the deposit with its signatures (Appendix A). An ML-DSA-87 signature costs 10 and an SLH-DSA signature 128. These are the numbers of the [fee schedule](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/fee-schedule-v1.md). Fee v1 charges 129 for root approval with an everyday signature. FastPay prices each signature separately. A guarded deposit with an ML-DSA-87 account key and an SLH-DSA root key pays 10 + 128 = 138 for signatures. For the limit of a block, a deposit counts like every other transaction (FPAY-20). Encode the signed deposit as **one string** in compact JSON. Use standard padded Base64 of the Appendix A bytes with signatures (RFC 4648, section 4). A reader refuses any other way to write the same bytes.

**FPAY-32. Exit.** An exit pays an account balance (FP 4.3). Votes, certificates and settlement follow the usual rules (FPAY-15). The block holding the certificate credits the account as it spends the coins. Only then can the account use the money. Spent coins prevent reuse without a list of redeemed numbers.

**Crediting the account cannot fail** (FP 4.2). Neither a vote nor a certificate check looks up the recipient's balance. If the account is missing, the block creates it at the credited address with the credited amount as its balance, sequence 0, no public key, no root authority, the guard off and all flags clear. For an existing account only the balance changes. No account reserve, account creation fee or recipient memo requirement applies to an exit.

**Never more out than in** (proved: `conservation`, `never_more_out_than_in`). Start with the value of all coins when epoch 1 opens. Add what deposits brought in, including storage payments. Subtract the credits from exits and recoveries by the root key and the fees burned by orders. What remains is the value of all unspent coins plus the storage fund (FP theorem 5.1).

*Why the credit fits:* When epoch 1 opens, the total of all native PFT in the ledger fits in a u64 (FPAY-33). Deposits, payments, exits and recoveries move value between accounts, coins and the fund (FPAY-3, 5, 31, 32). Burning fees reduces the sum. No balance can exceed it. An overflow in the block means the ledger is broken. It is never grounds for refusing the certificate.

## 8. Start, and questions to validators

**FPAY-33. Start.** FastPay v2 requires the root-key validator profile. Validators may already govern policy before Cobalt starts. Before scheduling an opening height h, check the vectors under [BLK-4](chain-state-v1.md#blk-4-state-and-test-vectors). Use the signed decision in [BLK-5](chain-state-v1.md#blk-5-start-decisions-and-keys). More than two thirds of the validators in force at the decision's inclusion height must sign it with their block keys. The decision is invalid unless the block clock is active at h. Heartbeat (empty) blocks must also be active at h. The clock stays active. The [header format](block-rules-v1.md#blk-3-header-and-votes) changes at the first such h and stays in use even if the start lapses.

Before signing the decision, stop new legacy orders. Show unrecorded orders as pending without promising delivery. Confirm that every payment promised as paid is in a committed block. A separate signer without chain access stops legacy FastPay signing when its highest recorded consensus signing height reaches or exceeds the configured opening height, or on a certified header for F.

At h propose an empty block at once. The validators in force before h sign it. Each validator compares the running committee with the approved 4–255 members and keys (BLK-5). Require an exact match. Require sound settings. Check that total native PFT is below `2^64` atoms. The fund already includes storage payments, so the validator does not add the coins' `p` fields again.

If any check fails, block h records “lapsed” and FastPay stays off. The next committee root names the committee that signs h + 1 under the existing rules. Blocks go on and a new start needs a new decision.

If all checks pass, block h is the **FastPay start block F**. It records “opened”. Epoch 1 begins with the running committee and these settings. Any pending validator change scheduled under the old rules for a height above F lapses. Epoch 1 leaves out any signature kind whose retirement height is F or lower. The next committee root in F is the root of epoch 1 with those settings. From then on only orders and certificates of this specification count, at a validator and in a block. Every unspent PFT coin in the ledger stays with its owner, with its ID, version and value, and with `p = 0`. Orders, votes, locks and certificates from before F have no effect.

The ledger holds no coin of an issued asset at h. A decision that names h is invalid if the ledger holds such a coin at that moment. From the block that records the decision on, a deposit of such an asset is refused. Blocks before F replay under the rules of their time.

From F + 1 through the **Cobalt start block C**, a handover after F, the signing committee uses each member's **former ID**. Take SHA3-256 of the exact ASCII bytes of its registered name (1 to 255 bytes). Changing its block key leaves this ID unchanged. [COB-21](cobalt-v2.md#7-start) says how the committee chosen to start Cobalt gets its new IDs.

**FPAY-34. What a validator answers.** Answer without charge or state change from the copy in FPAY-13. Limit each answer to 1,000,000 bytes and say where to continue. Temporarily stop answering frequent callers.

| Question | Answer |
| --- | --- |
| Which certificates pay this account and are in no block? | The certificates, each with this validator's receipt, oldest first |
| Which certificate made this coin, or belongs to this order digest? | The certificate and the receipt, or its block height, or "unknown" |
| What is the lock of this coin at this version? | The signed order that holds the lock, or "free", or "spent" with the digest of the order that spent it |

- **How many to ask.** Ask all n at once and wait for q answers. With six validators, five answers include at least three honest signers of a five-receipt payment. Even n empty replies can miss an order in transit. "Unknown" stays pending (FPAY-18).
- **Fewer than q receipts.** The wallet delivers a certificate it has found to every validator that did not show it, and collects the missing receipts. It does not wait for the sender.
- **Missing earlier certificates.** The wallet goes back from coin to certificate until all coins are known, and then delivers them, the oldest first. It asks all validators at the same time, so one that stays silent or always says "missing" costs no time (FP section 5).
- **After losing the list.** The wallet asks for locks and, for spent coins, certificates by digest. It checks its own signature on recovered orders. It may resend its verified orders; wait for the next verified handover and ledger reconciliation before signing new ones (FPAY-18).

*Why it is safe:* the wallet checks all signatures itself (FPAY-16). A false "missing", "missing key" or "free" can cost time but no money.

## 9. Worked examples

The certificate of a payment with one coin, two outputs and no memo has 28,075 bytes. The examples assume a reference price of 100 atoms and a storage price of 100 atoms, so `p` is 8,800 for each coin. Both prices are made up. The payment has 25 + 55 + 80 + 1 = 161 units and costs 16,100 atoms, and `give(8,800) = 8,712`. An exit of one coin has 28,035 bytes and also 161 units. All amounts are in atoms.

**A payment and a payment on top of it.** Alice deposits 25 PFT. Her account pays 25,008,800 and the deposit fee. She has one coin of 25,000,000, and the fund holds 8,800.

| Step | Coin spent + given back | Fee + storage of new coins | Result | Fund |
| --- | ---: | ---: | --- | ---: |
| Alice pays Bob 10 PFT | 25,000,000 + 8,712 | 16,100 + 17,600 | Bob 10,000,000, Alice 14,975,012 | 17,688 |
| Bob pays Carol 4 PFT at once, no block in between | 10,000,000 + 8,712 | 16,100 + 17,600 | Carol 4,000,000, Bob 5,975,012 | 26,576 |
| Carol exits to a new account | 4,000,000 + 8,712 | 16,100 + 0 | account credited 3,992,612 | 17,864 |

The block creates Carol's new account with 3,992,612 atoms and sequence 0. A transparent block with just these three certificates keeps three signed orders and three digest pairs in the same order. The list of pairs takes 2 + 3 × 96 = 290 bytes. After deleting the certificate votes, the validator hashes those same 290 bytes with the contents tag and gets the same input to `payload_hash`.

Coins left: 14,975,012 + 5,975,012 = 20,950,024. Fund: 17,864, of which 17,424 come back when the two coins left are spent and 440 stay for good. Credited: 3,992,612. Burned: 48,300. Together 25,008,800, which is what came in.

Bob's certificate arriving first gets "missing" with his coin ID and version. The wallet sends Alice's, then Bob's again. Proposers must keep that order.

**Two attempts to start.** At the first height named, a committee check fails. The block already uses the FastPay tag. The FastPay flag and start result read 0 and 2. The next block keeps the tag and reads 0 and 0. A later decision succeeds at F (1 and 1). F + 1 reads 1 and 0. Its block votes and those of C still give former IDs in `validator`. C + 1 gives Cobalt IDs.

**Two orders for one coin.** Mallory sends order X to validators 1, 2, 3 and order Y to 4, 5, 6. Each gets three votes. Validator 6 is faulty and votes for X too, which makes four. X still has no certificate. With one more validator for X, X would have five votes, and Y could never have more than two.

**The end of a day.** With Cobalt active, Ready reaches quorum at 9,000. Validators 1–5 receipted P. Faulty 5 omits it at 9,001. Even if 5 and 6 send End, three others must see P committed first. Validator 1 includes P at 9,002.

For the signing order at heights 9,004–9,006 see [BLK-8](block-rules-v1.md#blk-8-handover-in-three-blocks).

In the same epoch only validator 3 carried out Q. Its one receipt leaves Q pending. If 3 signs End, Q is in a block. But one turn might only shorten the queue. If the other five end the epoch without Q, validator 3 rolls Q back at handover.

**A burst of certificates.** Mallory delivers 3,000 ordinary certificates in one second. Each validator takes up to V = 300 and answers "try again later" to the rest. Keeping lists full costs 16,100 atoms per place freed. Here 71 × 28,075 leaves 6,675 bytes. Each Ready takes 4,859. With nothing else, zero or one Ready allows 71 certificates, two to six allow 70. With five Ready the cost is 70 × 16,100 = 1,127,000 atoms. Members can quote a higher price for the next epoch.

## 10. Rule, paper, reference, code, test, proof

`S/` stands for `crates/sui-core/src/` and `T/` for `crates/sui-types/src/` in Sui `mainnet-v1.49.2`, and `F/` for `fastpay_core/src/` in the FP authors' [own code](https://github.com/novifinancial/fastpay). Our paths start under `crates/`. All of it was read, not run. "Base" means an existing function that the new one is written from. "To build" means that no function does this yet. A test or theorem is named only if it exists. All tests of the new rules are to be written.

The Lean theorems are in [`formal/lean/fastpay-epoch`](https://github.com/postfiatorg/postfiatl1v2/tree/main/formal/lean/fastpay-epoch).

<!-- fastpay-rules v2 begin -->
| Rule | Paper | Reference | Ours | Existing test | Lean |
| --- | --- | --- | --- | --- | --- |
| FPAY-1 order | SL 3.1, A.2. FP 4.1 | `T/transaction.rs` · `TransactionDataV1`, `TransactionExpiration` | Base: `types/src/fastpay_recovery_types.rs` · `OwnedTransferOrderV3`, `OwnedUnwrapOrderV3` | none | none |
| FPAY-2 coin ID | SL lemma 7 | `T/base_types.rs` · `derive_id` | To build. Replaces `execution/src/owned_transfer.rs` · `owned_output_id`. Base for deposits: `owned_deposit_object_id` | none | to prove: IDs are unique |
| FPAY-3 sums | FP A.2 | `F/authority.rs` · `handle_confirmation_order` | Base: `execution/src/owned_transfer.rs` · `prepare_fastpay_transfer`, `prepare_fastpay_unwrap` | `execution/src/owned_transfer.rs` · `applies_conserving_transfer`, `rejects_non_conserving_wrong_owner_and_version` | `conservation`, without "above zero" |
| FPAY-4 fee | SL A.4 check 2. The price: left open | `T/gas.rs` · `SuiGasStatus`. `T/transaction.rs` · `GasData`. `crates/sui-framework/packages/sui-system/sources/validator_set.move` · `derive_reference_gas_price` | Base: `execution/src/fee_schedule_v1.rs` · `minimum_fee_v1`, without its storage parts | `node/src/tests/fastpay_payment_safety.rs` · `fastpay_votes_price_the_settlement_quorum` | `same_price` covers selection before bounding. The bound and sender default are outside the model |
| FPAY-5 certificates only | SL 3.3, 4.2 | `S/execution_cache/object_locks.rs` · `acquire_transaction_locks` | To build. The recovery to change: `types/src/transactions_mempool_receipts.rs` · `RecoverOwnedObject` | none | `coin_leaves_only_by_certificate` |
| FPAY-6 checks | SL alg. 1. FP fig. 2, 4.2. Replies are ours | `S/authority.rs` · `handle_transaction_impl` | Base: `node/src/fastpay_recovery_node.rs` · `owned_sign_v3_typed` | none | `honest_order_settles` |
| FPAY-7 lock | SL A.3, alg. 1. FP 4.1 | `S/execution_cache/object_locks.rs` · `acquire_transaction_locks` | Base: `node/src/consensus_artifacts.rs` · `reserve_owned_input_locks` | `node/src/tests/fastpay_payment_safety.rs` · `concurrent_conflicting_owned_sign_calls_emit_at_most_one_vote` | `no_two_certificates` |
| FPAY-8 vote | SL A.4 | `T/crypto.rs` · `AuthoritySignInfo` | To build | none | none |
| FPAY-9 certificate | SL 3.3 step 3, lemma 3. FP lemma A.1 | `F/messages.rs` · `CertifiedTransferOrder` | Base: `execution/src/owned_transfer_recovery.rs` · `verify_fastpay_votes_v3` | `execution/src/owned_transfer_recovery.rs` · `v3_tampered_lock_duplicate_vote_and_foreign_epoch_do_not_mutate` | `no_two_certificates` |
| FPAY-10 check again | SL 5.2. FP 4.2 | `S/authority_server.rs` · `handle_certificates` | Base: `execution/src/owned_transfer_recovery.rs` · `verify_fastpay_certificate_v3_for_ledger` | as FPAY-9 | `voted_key_counts`, only for the rule about the key |
| FPAY-11 answers | FP 5.2, 5.3. SL alg. 4, lemma 14. Replies and reissue are ours | `S/authority_server.rs` · `handle_certificates`: first the stored answer, then the load | To build | none | `certificate_stays_good` within an epoch |
| FPAY-12 write first | SL 4.1, theorem 2 | `S/authority_server.rs` · `handle_submit_to_consensus`. `S/authority.rs` · `sign_effects` | Base: `node/src/fastpay_recovery_node.rs` · `retain_fastpay_speculative_effect` | `node/src/tests/fastpay_payment_safety.rs` · `fastpay_v3_real_store_persists_certificate_effect_fence_before_signed_ack` | `working_state_exists` |
| FPAY-13 load | Load and database access are ours | `S/authority_server.rs` · `handle_transaction` (lock first, then the answer), `handle_certificates`. Ten seconds: `S/authority.rs` · `check_system_overload`. The count: `S/execution_cache/writeback_cache.rs` · `approximate_pending_transaction_count` | To build | none | none |
| FPAY-14 storage price | left open | `T/gas_model/gas_v2.rs` · `track_storage_mutation`, `sender_rebate`. 9,900: `crates/sui-protocol-config/src/lib.rs` · `storage_rebate_rate`. `T/object.rs` · `storage_rebate` | To build. Replaces `execution/src/owned_transfer.rs` · `ensure_owned_object_capacity` | none | `conservation`, `fund_covers` |
| FPAY-15 settled | SL 2.3, 3.3 step 7, theorem 2 | `S/authority_aggregator.rs` · `process_certificate` | Base for the receipt: `execution/src/owned_transfer_recovery.rs` · `verify_fastpay_apply_ack_v1` | none | `settled_survives` for q receipts |
| FPAY-16 wallet checks | FP 4.5. SL 4.1 | `F/client.rs` · `communicate_with_quorum`. Handovers: `crates/sui-light-client/src/checkpoint.rs` | To build | none | none, a check in the wallet |
| FPAY-17 spend at once | FP 5.4. SL 2.3, lemma 10 | `F/authority.rs` · `handle_confirmation_order`, `handle_account_info_request` | To build | none | `parents_come_first`, `received_coin_is_there` |
| FPAY-18 one order | FP 4.5. SL 3.5, lemma 12. Reconciliation is ours | `F/client.rs` · `pending_transfer` | To build for the epoch | none | `honest_order_settles` assumes one order and fresh inputs |
| FPAY-19 epoch state | SL alg. 5. When to record X is ours | `S/epoch/reconfiguration.rs` · `ReconfigCertStatus` | To build | none | with FPAY-27. Checkpoints and state roots are outside the model |
| FPAY-20 block and header | SL 4.1, 4.2. Block kinds, limits, accounting, proposals, header and tags are ours | Committees and state: [CometBFT](https://github.com/cometbft/cometbft/blob/main/types/block.go) · `Header`. Handover: `T/messages_checkpoint.rs` · `CheckpointSummary`, `EndOfEpochData`. Limits: `consensus/core/src/block_verifier.rs` · `check_transactions`. Ordered pairs: `T/messages_checkpoint.rs` · `CheckpointContentsV1`. The paid and votes digests are ours. The block as proof: `T/executable_transaction.rs` · `CertificateProof`. Order: `S/checkpoints/causal_order.rs` · `causal_sort` | To build. Votes: `ordering_fast/src/consensus_v2.rs` · `consensus_v2_vote_signing_bytes`. The limit of signature work exists: `node/src/account_block_budget.rs` · `check_v1` | none | `no_coin_spent_twice`, `same_payments_same_coins`, `block_proves_votes`, `replayed_has_no_rival`, `all_judge_alike`, `votes_in_block`, `shortcut_splits`. Header bytes and batch separation outside the block model. The queue uses `fits` for the limits |
| FPAY-21 none refused | SL 4.1 | the same | To build | none | with FPAY-20 |
| FPAY-22 hand-in | SL 4.1, lemma 15. Queue and block kinds are ours | One queue: `consensus/core/src/transaction.rs` · `TransactionConsumer`, `next`. Words first: `S/post_consensus_tx_reorder.rs` · `order_by_gas_price`. After a restart: `S/consensus_adapter.rs` · `submit_recovered` | To build. Base for the exchange: `node/src/transport_runtime/fastpay_pull.rs` · `serve`, `pull` | none | `queue_never_grows_before`, `carried_out_gets_in` assumes continued validity and recurring turns, `other_gets_in` needs open turns, `queue_can_go_on`, `kind_turn_takes` with transparent entries assigned their kind |
| FPAY-23 fixed rules | SL 4.2 | `S/authority.rs` · `reconfigure` | To build | none | assumed |
| FPAY-24 ready | SL 4.2 step 2, alg. 5. Freshness is ours | start: `S/checkpoints/checkpoint_output.rs` · `next_reconfiguration_timestamp_ms` | To build. Block time: `node/src/block_clock.rs` | none | `closing_is_possible`. `root_comes_back` rejects prior openings. Eligibility is assumed |
| FPAY-25 closing | SL 4.2 steps 2, 3 | `S/consensus_adapter.rs` · `close_epoch`. No new entries: `S/authority_server.rs` · `should_accept_user_certs` | To build | none | `closing_epoch_ends` |
| FPAY-26 End word | SL 4.2 step 3 | `S/consensus_adapter.rs` · `submit_and_wait_inner`. `T/messages_consensus.rs` · `EndOfPublish` | To build | none | `settled_survives` |
| FPAY-27 handover | SL 4.2 step 4, alg. 5 | `S/authority/authority_per_epoch_store.rs` · `process_end_of_publish_transactions_and_reconfig`. Nothing after it: `S/authority.rs` · `create_and_execute_advance_epoch_tx` | To build | none | `settled_survives`, `closing_epoch_ends`. `epochs_go_on` shows that such runs exist, without payments. H + 1 has no transactions: `only_handover` |
| FPAY-28 clean start | SL 4.2 step 4, lemma 1, theorem 6 | `S/authority.rs` · `revert_uncommitted_epoch_transactions` | To build. Taking back, base: `node/src/fastpay_recovery_node.rs` · `rollback_unanchored_fastpay_effects_for_certified_block` | none | `takes_back_only_unsettled`, `locks_fall` |
| FPAY-29 lost memory | left open | none found | To build | none | covered by A1 |
| FPAY-30 owner's key | SL 3.1 for the signature. The change is ours | none in this release | Base: `execution/src/owned_transfer_recovery.rs` · `certificate_owner_from_account` | none | `key_change_makes_no_second_certificate`, `replaced_key_is_dead`, `voted_key_counts` |
| FPAY-31 deposit | FP 4.3 | `F/fastpay_smart_contract.rs` · `handle_funding_transaction` | Base: `execution/src/owned_transfer.rs` · `apply_owned_deposit`. Fee: `execution/src/fee_schedule_v1.rs` · `minimum_fee_v1` | `execution/src/fastlane_primary.rs` · `signed_owned_deposit_failure_matrix_never_mutates` | `conservation` |
| FPAY-32 exit | FP 4.2, 4.3, 5.1, 5.2 | `F/fastpay_smart_contract.rs` · `handle_redeem_transaction` | Base: `execution/src/owned_transfer.rs` · `prepare_fastpay_unwrap`. New account: `LedgerState::ensure_account`, `Account::new` | none | `never_more_out_than_in` covers the totals only |
| FPAY-33 start and signatures | ours | none | To build | none | `conservation` includes the starting coins. The decision, checks at h, failed starts and member IDs are outside the model |
| FPAY-34 questions | FP 4.4, 5. SL lemma 10. Lost list and reissue are ours | `F/authority.rs` · `handle_account_info_request`. `S/authority.rs` · `handle_transaction_info_request`, `handle_object_info_request`. Too many questions: `S/traffic_controller/mod.rs` · `TrafficController` | To build | none | none |
<!-- fastpay-rules v2 end -->

Before the start, a shared test history has to run in the model and in Rust: two orders for one coin, a chain of three payments, a key change, the end of an epoch with one settled and one unsettled payment, and an old certificate afterwards. Six separate validators must show each promise of part 1 with one validator lying, with two restarting, with full blocks, and with an epoch that ends in the middle of payments.

## 11. Limits

**What is not promised**

- With two or more faulty validators out of six, nothing here holds.
- **The lasting speed is that of the blocks.** Every certificate enters a block with its votes, as in Sui. Sui's votes are short because they can be combined, and ours cannot.
- **Whoever pays for the room can fill it.** While the blocks are full, others wait, and a higher fee does not help them. In Sui it does not help either: a higher price orders transactions within one round of consensus, and an overloaded validator turns orders away by chance and not by price.
- A low reference price lasts until the next handover, which may take longer than a day. Ready has no quorum deadline.
- During closing new payments wait. Settlement requires q matching receipts or inclusion in a committed block. Otherwise follow FPAY-18 before paying again.
- If more than one validator stops, votes stop too, and the end of the epoch waits with them.
- Settlement of an exit does not make the account balance usable. That takes a block.
- An owner who signs two orders for one coin may wait until the next epoch. This includes several people who share a key.
- Payments are public. FastPay hides neither accounts nor amounts.

**To be measured before the start**

- For the storage price: the bytes of one coin in the ledger with its index entries, the growth on disk, and the largest number of coins with which a validator still makes blocks in its normal time.
- For V: how many certificates fit into a block in practice, and how long a validator needs to rebuild its working state with V certificates.
- For the reference price: the cost of a certificate for a validator, as a starting point for the members' quotes.

**Different from the papers**

| Here | In the papers | Why the guarantee holds |
| --- | --- | --- |
| One proposer per block | Every validator feeds consensus | One holder needs enough committed turns by H. Receipt and End quorums overlap (FPAY-28) |
| Owners can change keys | Keys are fixed | The lock is on the coin. The order names the key |
| A limit on load | Not in the papers. In Sui's code | It delays votes and certificates and never touches a settled payment |
| A fee for each payment, with a price for the bytes of the certificate | FP 8 would rather take a flat fee. SL has gas but no price for it. In Sui's code the bytes of a certificate cost nothing | It is known before the vote and fixed for the epoch |
| The next committee comes from governance | It comes from stake | The handover counts words of members, whoever chose them |
| Post-quantum signatures, listed one by one | FP lists them one by one too. SL combines them into one | The same count of different members. Certificates are larger |

## Appendix A. Formats

**How bytes are written.** For FastPay objects, numbers are big-endian with a fixed width. A list starts with its length in one byte unless a different width is given. Every field is required. Each object has one encoding. A reader refuses bytes left over at the end. The fees of orders and deposits count these bytes. A block carries certificates in this form. [BLK-2](block-rules-v1.md#blk-2-limits-on-bytes-and-work) defines the block count.

**Digest and signature.** The digest of a FastPay object is `SHA3-384(tag || 00 || bytes)`. A FastPay signature covers `tag || 00 || bytes` itself, with the context `postfiat.fastpay.v2`. Validators sign with ML-DSA-87. Owners use their registered key kind. The tag differs for each kind of object, so a signature for one can never pass as another.

**Chain** starts each signed FastPay object. Give the byte length of the chain ID in one byte. Write the ID (at most 64 ASCII bytes), genesis hash (48) and protocol version (u32) in order. Parentheses below give byte lengths or integer widths.

| Object and tag | Fields in this order | Model |
| --- | --- | --- |
| **Order** `postfiat.fastpay.order.v2` | Write Chain, paying account (32), key number (u64), last epoch (u64) and kind (u8, 0 for payment or 1 for exit). Give the coin count (u8, 1 to 64). For each coin give ID (32) and version (u64). Give the output count (u8, 0 to 8). For each output give account (32) and value (u64). Only for an exit append the credited account (32) and amount (u64). Write the fee (u64), then memo count (u8, 0 to 4). For each memo give type, format and data, each with a two-byte length. Limit them respectively to 64, 64 and 256 bytes. Allow 512 bytes across all memos excluding lengths. | `TransactionDataV1`, authors' `Transfer` |
| **Vote** `postfiat.fastpay.vote.v2` | Write Chain, order digest (48), epoch (u64) and committee root (48). | `AuthoritySignInfo` |
| **Certificate**, not signed as a whole | Write the order followed by the owner's signature. The key number determines its kind and length (4,627 for ML-DSA-87 or 29,792 for SLH-DSA-SHAKE-256s). Append epoch (u64), committee root (48) and vote count (u8, exactly q). In rising order of place write each member's place (u8) and signature (4,627). | authors' `CertifiedTransferOrder` |
| **Certificate in a block**, two digests | Digest the order and owner's signature under `postfiat.fastpay.paid.v2`. Digest the remainder under `postfiat.fastpay.votes.v2`. | `CheckpointContentsV1` |
| **Certificate contents of a block** `postfiat.fastpay.contents.v2` | Write the count (big-endian u16). For each certificate in block order write its paid digest (48) followed by its votes digest (48). The content digest is SHA3-384 of the tag, one zero byte and these bytes. The empty list is `00 00`. | `CheckpointContentsV1` |
| **Result** `postfiat.fastpay.result.v2` | Write the order digest (48). For spent coins write the count (u8), then ID (32), version (u64) and `give(p)` (u64) per input in order. For created coins write the count (u8), then ID (32), version (u64), account (32), value (u64) and `p` (u64) per output in order. Append credited account (32) and amount (u64), both zero for payments. Finish with the fee (u64). | `TransactionEffects` |
| **Receipt** `postfiat.fastpay.receipt.v2` | Write Chain, order digest (48), epoch (u64), committee root (48) and result digest (48). | `SignedTransactionEffects` |
| **Deposit** `postfiat.fastpay.deposit.v2` | Write Chain, account (32), key number (u64), account sequence number (u64), amount (u64), fee (u64), `p` (u64) and last permitted block height (u64). | authors' `FundingTransaction` |
| **Committee** `postfiat.fastpay.committee.v2`, its digest is the root | Write Chain, epoch (u64) and member count (u8, 1 to 255). For each member in ID order give ID (32, FPAY-33 and COB-21), block key (2,592) and distinct bridge public key (64). Append the settings digest (48). | `Committee::authority_index` in `T/committee.rs` |
| **Settings** `postfiat.fastpay.settings.v2` | Write storage price (u64), V (u32), block byte limit (`max_bytes`, u32) and signature work limit (`max_work`, u32). Write the eight current fee values (u32 each) in [COB-11 table order](cobalt-v2.md#appendix-b-settings-and-switches), four for FPAY-4 then four for FPAY-31. Both fees use `fee_bytes_per_unit`. Give the count (u8) of accepted owner signature kinds. Write each kind (u8) in rising order (1 for ML-DSA-87, 2 for SLH-DSA-SHAKE-256s). | `EpochStartConfiguration` |
| **Ready** `postfiat.fastpay.ready.v2` | Write Chain, next epoch (u64), next committee root (48), ID(o) and ID(e) (48 each, FPAY-24), then price quote (u64). | algorithm 5, `Ready` |
| **End** `postfiat.fastpay.end.v2` | Write Chain, epoch (u64) and committee root (48). | `EndOfPublish` |

Vote, receipt, Ready and End travel with the place of the member (u8) and the signature (4,627). A member's place is its index from 0 to n − 1 in the committee list sorted by member ID. The root in the object names the committee. For Ready it names the next committee. A committee has at least one member and no repeated member ID. Its count fits in one byte, so 255 is the most it can have.

An order travels with the account signature. A deposit carries the same kind of signature. For a guarded account append the root signature (29,792 bytes).

Use SLH-DSA-SHAKE-256s for an SLH owner key. Use SLH-DSA-SHA2-256s for root signatures, bridge key proofs and legacy SLH validator signatures. The account profile already separates the SHAKE successor key from the SHA2 root. Keeping those roles lets existing keys carry over. Equal lengths do not make signatures interchangeable.

The reference price is outside the committee root. It comes from the start decision for epoch 1 and from quotes at each handover.

**Start decision (FPAY-33).** Encode the decision and prove the keys under [BLK-5](chain-state-v1.md#blk-5-start-decisions-and-keys).

### Block header

Use [BLK-3](block-rules-v1.md#blk-3-header-and-votes) for proposals, the header and votes, and [BLK-4](chain-state-v1.md#blk-4-state-and-test-vectors) for the state root.

### Certificate sizes

For the chain ID `postfiat-testnet-1` and q = 5:

| Certificate | Order | Certificate | Units |
| --- | ---: | ---: | ---: |
| 1 coin, 2 outputs, no memo | 251 | 28,075 | 161 |
| Exit of 1 coin, no change | 211 | 28,035 | 161 |
| 64 coins, 8 outputs, full memos | 3,547 | 31,371 | 231 |
| 1 coin, 2 outputs, no memo, SLH-DSA key | 251 | 53,240 | 338 |

With the longest chain ID the largest certificate has 31,417 bytes. With an SLH-DSA key of the owner it has 56,582 bytes and needs 5 + 128 = 133 units of signature work. A block takes 2,000,000 / 56,582 = 35 of these by bytes but only 4,096 / 133 = 30 by signature work, so 30 is the number in FPAY-13. The [page with the checks](fastpay-v2-checks.md) has a program for these numbers.
