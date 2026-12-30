# Cobalt

## 1. What it does

**Cobalt lets validators change the rules, and the list of validators, together. Each validator decides for itself whom it trusts.** One of them proposes a change, and the others support it or not. With enough support the change is ratified and gets a time. Linked validators ratify the same changes in the same order, with the same times.

This is the protocol of the paper [Cobalt: BFT Governance in Open Networks](https://arxiv.org/abs/1802.07240v1) by Ethan MacBrough, written down for the Post Fiat ledger. That ledger runs today as the test network `postfiat-testnet-1` with six validators ("this chain"). A block committee orders its payments, or settles them before any block by [FastPay](fastpay-v2.md). Cobalt decides who is in that committee and under which rules it works.

**Why Cobalt.** If everybody follows one list, its publisher controls the network. XRP's own protocol needs about 90% common members against forks. Its authors show 102 validators with 99% common lists and no liar that are stuck for ever: half are on one ledger, half on another, and nobody may switch until people step in ([Chase and MacBrough](https://arxiv.org/abs/1802.07242), example 9). Cobalt needs a little more than 60%. For the same 102 validators we have proved in Lean that XRP's rules stay stuck whatever happens later, and that Cobalt always has a way on to a decision, the same one for all. The proof shows that this way is always there, not that it is taken or how fast. For that we rely on the paper: decisions end with probability 1, if messages arrive and the coin works.

| Question | Answer |
| --- | --- |
| Who can stop a change? | Enough of the validators you trust, simply by not supporting it. Silence counts as no. |
| Do all have to trust the same list? | No. Two validators that share one sound group of trusted validators never decide differently. |
| Do payments wait for Cobalt? | Normally not. Blocks stop only if an accepted proposal stays undecided, or too many validators send no CHECK, for longer than the longest waiting time of a change. That is two weeks and two minutes, and 17 minutes on `postfiat-testnet-1` (COB-17). |

**How a change becomes a rule.** It passes five steps.

| Step | What happens | Rules |
| --- | --- | --- |
| 1. Propose | A validator sends a change to all who listen to it. Those whose operators say yes support it | COB-7, 11 to 13 |
| 2. Date | Every 15 seconds, validators report which accepted proposals still have no time. This gives them one | COB-14 |
| 3. Choose | One proposal with one time wins the slot, also if several compete | COB-8 to 10, 15 |
| 4. Wait | The change waits until everybody can know about it. The removal of a coin key does not wait | COB-9, 15, 16 |
| 5. Apply | A block lists the change. It takes effect there, or later if it is a rule switch or a setting that has to wait for one. Changes for the block committee and FastPay are carried out at a handover | COB-15, 17 |

**Words used throughout**

| Word | Meaning |
| --- | --- |
| Slot | One place in the sequence of changes: 1, 2, 3 and so on. Each slot gets exactly one change |
| Run | One execution of a building block of part 4, for one slot |
| CHECK | The message of step 2: "these are the proposals that I have accepted and that have no time yet" |
| X and Z | X is the time of a block. Z is a time that the block names: all changes dated up to Z are known |
| Final block | A block that the block committee can no longer replace |
| Handover | The last block signed by one block committee. The next committee signs from the block after it. [FastPay](fastpay-v2.md) defines it |

**Status.** Cobalt is not live on `postfiat-testnet-1`, and most of its code is still to be written.

- *Proved in Lean,* about the protocol, not about code. Linked validators never decide differently, and every result had real support (COB-2, 3, 7, 8 and 10). They ratify in one order, with the same times, and only on a yes given for that very place (COB-12 to 15). No block misses a rule switch that is due (COB-17). Linked validators get the same coins (COB-9). Whoever replays the blocks gets the same validators, rules and settings (COB-19).
- *Proved in Lean, on not getting stuck.* In a finite, strongly connected network, from every reachable state of COB-8 and COB-10 there is a way forward in which every unblocked validator in reach gets a result. For COB-10 a healthy validator in reach must already have a valid value.
- *Not proved.* That this way is taken, and how long it takes.
- *Not finished.* How a coin key is added after the start (COB-9 (a)).
- *Taken from the paper.* Under the conditions of COB-8 and COB-10, decisions end with probability 1 (theorems 24 and 30). Proposition 35 and theorem 37 rest on this.
- *Assumed.* Signatures and digests are safe, trust views stay fixed or change as COB-4 describes (what happens "in the end" is proved for fixed views only), messages between working validators arrive, and the coin's building blocks hold: a key has only one valid signature on a tag, any t + 1 good shares with the same commitment give it, a holder answers while it works, and the holders of the Cobalt start block do hold their shares (COB-21).

**How to read this.** "Paper 4.2" is a section of the paper, and theorems with a number are the paper's. Part 9 names what was taken from other chains. [Earlier documents, tests and checks](cobalt-v2-history.md) have their own page.

## 2. Trust and faults

**COB-1. Trust view.** Operators choose each validator's **trust view**, a list of **essential subsets**. Each subset S has n validators. At most t may lie and at least q must take part. Different numbers distinguish subsets even with identical members. The validator listens to (counts messages from) only their union, its **trusted list**, except for coin messages under COB-9 (c).

**COB-2. Sound numbers.** A validator refuses a view unless it has at least one subset and every subset satisfies (paper 2):

```text
0 ≤ t, q ≤ n      t < 2q − n      2t < q
```

*Why:* by the second condition, any two groups of q members share an honest one. Without the third, nothing could be decided even if everybody were honest. If n ≥ 3t + 1 and q = n − t, all conditions hold. This chain has n = 6, t = 1 and q = 5.

**COB-3. Support.** A validator has

- **strong support** for a message when it has received it from at least q members of **every** one of its subsets,
- **weak support** when it has received it from at least t + 1 members of **some** subset.

If the validator is a member itself, its own message counts.

*Why:* two facts carry everything else. **Linked validators never have strong support for two contradicting messages** (lemma 2, `linked_no_contradiction`). **If one of two fully linked validators has strong support for a message, the other will get weak support for it,** as long as it works itself (lemma 1, `Run.strong_gives_weak`).

**Kinds of validators**

- A validator **lies** if it sends a message that the rules do not allow. One that has only stopped is faulty but still honest.
- A validator is **healthy** if liars cannot mislead it. To find the healthy ones, start with the set of all liars. Add every validator that has, in one of its subsets, more than min(t, n − q) members of this set. Repeat until the set stops growing. Everybody outside it is healthy.
- A validator is **unblocked** if, in addition, the faulty ones cannot hold it up. The search is the same, but it starts with all validators that are unhealthy or not working.

**How two validators are connected**

- They are **linked** if they share a subset in which at most t members lie. (The paper writes "fewer than t" but proves it for "at most t".)
- They are **fully linked** if, in addition, at least q members of that subset work correctly, and t ≤ n − q.
- A validator can **reach** everybody on its trusted list, everybody on the lists of the honest ones among them, and so on.
- A validator is **weakly connected** if it is fully linked with every healthy validator it can reach.
- A validator is **strongly connected** if it can reach itself and all healthy validators it can reach are fully linked with each other. Its **network** consists of just the validators it reaches, including itself. The promises of COB-7 and COB-10 apply within this network.

*Example:* on this chain, if one of the six lies and the other five work, these five are healthy, unblocked and strongly connected. If two lie, nobody is healthy.

**Time.** Messages may take any time to arrive. Clocks matter only for sending CHECK (COB-14), and a wrong clock never makes a decision wrong. Up to n − q wrong clocks in each subset do no harm. If more are wrong, proposals wait longer for their time. If those clocks are off by more than the longest waiting time (W + D, COB-15), the blocks wait too.

**COB-4. Which view counts.**

1. Everything that belongs to slot k (part 5) uses the validator's view for slot k. This includes the test in step 2 of COB-14 for a pair (A, k). For slots before its first view, a validator uses its first view.
2. CHECK belongs to no slot. To see whether it is complete (COB-16), the validator counts CHECKs with the view for the lowest slot it has not ratified. If this view names somebody new, it asks for that member's stored CHECKs. For a slot of an older view, CHECKs from members of that view still count as long as steps 2 to 4 of COB-14 remain active for that slot.
3. A new view starts with a slot for which the validator has not used a view yet: it has sent no message for it, counted no CHECK and voted on no block with the view for it. So a new view waits until the lowest open slot is ratified.
4. Every validator hands out its signed view on request (COB-20). Before an operator confirms a new view, the program follows the published views from both the old and the new trusted list. For each validator it finds, it shows the subsets shared before and after the change, with the limits on liars and failures for each (COB-3). It lists validators losing their last shared subset first. Before asking a third party for a view (type 20), get the owner's key (type 26). If the key or view is missing, report the view as unknown. The report cannot tell who lies.

*Why:* every run belongs to one slot and needs one fixed view for each validator. Order, times, full knowledge and the blocks also hold over changes of views (`Changing.one_order` and others, proved in Lean) if two things are true:

- In every slot, the healthy validators cannot be misled, and any two of them are linked.
- From one slot to the next, their subsets overlap enough. With the same n and t, and q = n − t, at most n − 3t − 1 members may be replaced at a time. For six validators with t = 1 that is two.

Nobody can enforce this, because every operator chooses alone. The proof follows one fixed group of validators. It does not follow a full replacement of all members, step by step. But a newcomer that checks old slots is not misled, as long as a line of validators that ratified them leads to it, each linked with the next (`Changing.newcomer_not_misled`).

*How to change safely:* two validators with one subset each that change it in different slots are not linked in between. So both change in the same slot, or each keeps the old subset beside the new one until the other has changed.

## 3. Messages

**COB-5. Sending.** Appendix A assigns each message a type number. GET-VIEW (20), GET-AMENDMENT (22), GET-MESSAGES (24) and GET-KEY (26) ask for a view, amendment, messages and key respectively. KEY (27) returns a key. PORTION (31) introduces part of an answer to GET-MESSAGES.

### 1. Transport

Prove both IDs with Cobalt keys on every connection (Appendix A). Close on failure or after 45 seconds without traffic in either direction. Allow 10 seconds without progress within a frame. Allow at least 10 seconds plus 1 second per 65,536 declared plaintext bytes for the whole frame.

Reserve one place per distinct ID in your trust views. Here and in COB-20 (3) include all unpruned and later slots. Never give one ID two reserved places. Only a confirmed handshake (COB-5 (3)) can displace another connection. Dials are simultaneous if the inbound dial began before you received a frame on your outbound connection. Then keep the connection dialled by the lower ID. Otherwise close the older one.

Send everything except requests and answers to all listeners. Answer only on the requesting connection. Sign every message except types 26 and 27.

### 2. Storage

Before sending, write your messages, the coin with `est` (COB-8 step 6 and COB-10 step 5) and operator decisions atomically. Include your trust views and highest slot using a view. For each open slot include accepted proposals still in P (COB-14) and whether it has a valid value. Preserve proofs and signers' Cobalt keys (COB-19 (2)) and pruning records (COB-19 (4)) across restarts. Resume from disk (COB-10). Never recompute that round's `est`. Never contradict a stored message.

### 3. Confirmation and retry

As listener, authenticate the dialer's first protected frame to confirm the handshake. Require a valid request of type 20, 22, 24 or 26 from the handshake ID. Limit it to 1,048,576 bytes (1 MiB).

On each side resume interrupted requests or send GET-MESSAGES from your lowest unratified slot and first incomplete T (COB-16). Retry every 10 seconds while gaps remain unless awaiting a portion here. Start the 10-second deadline for PORTION at the last byte written of GET-MESSAGES; unrelated traffic never resets it. Let a frame started before that deadline finish under COB-5 (1). If PORTION does not start in time, close and retry from the same mark.

### 4. Portions

Return signed messages in portions by rising slot, then CHECKs by rising time (Appendix A). If more follow, request the next portion immediately after each complete one. At the end resume at the earliest gap. After restart, refetch missing messages from others. Outside COB-19 (2) proofs, their absence leaves the store valid.

*Why:* a message that has reached one working validator must reach the others even if its sender has stopped (paper 2).

**COB-6. Runs.**

1. Messages identify their slot and run. Count messages together only within one run. "Not sent yet" means in that run.
2. All rules stay active until the run ends. A waiting step runs as soon as its condition holds. Other steps continue meanwhile.
3. Evaluate every FINISH immediately, even for later COB-8 rounds, and every INIT starting the next COB-10 round. At the limit drop future or unsupported ones and fetch them again (COB-20). Store other later-round messages within the limit and count them on reaching their round. A slot proof needs no intervening messages (COB-19).
4. Messages identify amendments by digest. Request missing text only on weak support for the digest, except that you may ask the proposer immediately if it named the digest. As a validator, keep at most 8 requests for missing texts open in total.

## 4. The building blocks

### 4.1 Broadcast of a proposal

**COB-7. Democratic reliable broadcast** (paper 4.2.2, 4.2.4). A proposer sends INIT(M). Every validator, including the proposer, follows these rules:

1. When INIT(M) arrives from the proposer: if the validator **supports** M and has not sent an ECHO yet, it sends ECHO(M).
2. On weak support for ECHO(M): the same as in step 1.
3. On strong support for ECHO(M): it sends READY(M), if it has not sent a READY yet.
4. On weak support for READY(M): the same as in step 3. This applies even if the validator does not support M.
5. On strong support for READY(M): it **accepts** M.

*What holds, proved in Lean:* linked validators accept the same M (`Broadcast.consistency`). If a healthy validator in a strongly connected network accepts M, every unblocked validator in that network eventually accepts M (proposition 5, `Broadcast.reliability`). For a healthy, weakly connected validator, a majority of the honest members of one of its own subsets supported what it accepts (`Broadcast.democracy`).

### 4.2 Yes or no

**COB-8. Binary agreement** (paper 4.3.2). Every validator puts in one bit, and all get the same bit out. Two rules apply at all times:

- On weak support for FINISH(v), a validator sends FINISH(v), if it has not sent a FINISH yet.
- On strong support for FINISH(v), the result is v and the run ends.

The rest runs in rounds r = 0, 1, 2 and so on. `est` is the validator's current estimate, which starts as its own input. `values` is the set of bits it has confirmed in this round, and it starts empty.

1. The validator sends INIT(est, r).
2. On weak support for INIT(v, r), it sends INIT(v, r) as well, if it has not done so.
3. On strong support for INIT(v, r), it adds v to `values`. If it has not sent an AUX in this round, it sends AUX(v, r).
4. It looks for q members in every subset whose AUX of this round carries a bit that is in `values`. These bits need not be equal. Once it has them, it sends CONF(`values`, r).
5. It looks for q members in every subset whose CONF of this round names only bits that are in `values`. The sets need not be equal. Once it has them, it takes the coin s of this round (COB-9) and waits for it.
6. It looks at `values` as it is when the coin arrives. If `values` holds both bits, `est` becomes s. If it holds a single bit v, `est` becomes v. If that v equals s and the validator has not yet sent a FINISH, it writes FINISH(v) with the coin and `est` (COB-5 (2)), then sends it.
7. It starts round r + 1 with step 1.

*What holds, proved in Lean for any coin whatever:* linked validators never get different results (`Binary.consistency`), and what an unblocked validator gets is a bit that some unblocked validator put in (`Binary.validity`). The run ends with probability 1 (theorem 24). A coin that somebody can predict costs time, never safety.

### 4.3 The coin

**COB-9. The coin** (paper 4.1 and appendix B). A coin is a random number. Everybody gets the same one, and nobody knows it before an honest validator has asked for it. It is made from the signatures of all **coin keys**.

**(a) Keys and shares.** Each coin key was made by one validator, its **dealer**, who has shared the secret out in one or more subsets, separately in each. The members of these subsets are its **holders**, so the key works without its dealer. The share of member i is f(i), where f is a polynomial of degree t with the secret as f(0). Any t + 1 shares are enough to sign. The **commitment** of f is t + 1 public points, and the first of them is the public key p. From them anybody computes the public share of each member, against which its signatures are checked (Appendix A).

The coin keys are those of the Cobalt start block (COB-21), less those removed. How a key is added later is a [draft of its own](cobalt-coin-dealing-v1.md).

**(b) Which keys count.** For slot k they are the keys of the Cobalt start block without those that an amendment ratified in a slot below k removes. A validator takes a coin for slot k only after it has ratified all slots below k.

*Why:* linked validators then use the same keys, whatever their clocks say (`Keys.book_same`).

**(c) Signing.** A coin's tag names its run and round. Accept SHARE and COIN from the key's dealer and named holders even outside your trust view. This does not change whose messages count for support (COB-3).

1. When a holder takes the coin itself, it signs the tag with each of its shares and sends a SHARE. The dealer, which knows the secret, sends the whole signature as a COIN.
2. Check each signed share against its place's public share using the start commitments. Drop bad shares. Any t + 1 good shares from distinct places in one subset give the signature of p on the tag. Verify it with p alone and pass it on.
3. The coin is the digest of the tag and the signatures of **all** coin keys, in rising order of the bytes of the keys. COB-8 uses its lowest bit.

*Why:* a single safe key keeps the coin secret. If a coin could be made from only some of the keys, two validators could get different coins.

**(d) Removing and leaving.** An amendment that operators approve removes a key. The last one cannot be removed (`Keys.last_key_stays`). A holder keeps answering, also when views change, until final blocks list the removal of every key of which it holds a share. So no holder of the last key may ever leave. A validator that comes back under a new ID (COB-19) gets no new coin key. For views that stay the same it is proved that nobody needs it later (`Keys.leaving_is_safe`).

*What can go wrong:* every run of COB-8 needs a coin, even if all inputs are equal (paper 4.3.2). A key is **dead for a validator** if, going only through unblocked validators, it reaches neither one that can receive the unblocked dealer's signature nor one that can receive shares from t + 1 unblocked holders of the same sharing, with the t of that sharing. Then this validator can decide nothing any more, not even the removal of the key. While the network and the views stay as they are, no key can die for an unblocked validator (`Coin.keys_answer`, `start_key_answers`). The danger begins when holders leave or views change, so a key has to be removed before that.

The signatures are BLS12-381 threshold signatures. A quantum computer could predict such coins and hold decisions up, but not make them wrong. All other signatures are ML-DSA-87.

### 4.4 One of several values

**COB-10. Agreement on a value** (paper 4.4.2). Validators choose one of several possible values. Each validator keeps:

| Name | Meaning |
| --- | --- |
| valid values | The values that may win. COB-14 delivers them, and more may come during the run. COB-14 says who gets them |
| r | The round, starting with 0 |
| `values` | The values still in the race in round r. In round 0 these are the valid values. Later rounds start empty and step 7 fills the set. After a restart, each round starts with every value that the validator's own ELECT and CONT messages of that round name |
| question r | One run of COB-8 for each round, which asks: can we stop with round r? 1 means yes |
| rank | The rank of A in round r is the SHA3-384 digest of the 56 bytes of A (amendment digest, then time), followed by the 48 bytes of the coin s of this round. Ranks are compared as big-endian numbers |
| `est` | The value with the lowest rank in `values` when step 5 computes it. After that it stays the same in this round |

1. **Vote.** As soon as `values` holds some A, the validator sends ELECT(A, r), once in each round.
2. **Is it clear?** It looks for q members in every subset whose ELECT of this round names something in `values`. Once it has them, it sends FINISH(A, r) if A is the only entry in `values`. Otherwise it sends CONT(`values`, r).
3. **Answer question r.** It puts in 1 on strong support for FINISH(A, r). It puts in 0 if it instead receives a CONT(L, r) from anybody, where L has at least two entries and all of them are in `values`. Before putting in 0 it sends CONT(`values`, r).
4. **If question r is answered with 1,** the validator sends FINISH(A, r) once it has weak support for that message, if it has not sent a FINISH in this round. The result is A, and the run ends, as soon as three things hold:
   - it has strong support for FINISH(A, r),
   - A is one of its valid values, and
   - it has the answers to the questions of all earlier rounds, and each of them was 0.
5. **If question r is answered with 0,** the validator does the following, one after the other:
   - It waits for a CONT(L, r) as in step 3 and sends CONT(`values`, r). It sends it again whenever `values` grows.
   - It waits until some set L, whose entries are all in `values`, has strong support for CONT(L, r).
   - It takes the coin s and computes `est`. It writes s, `est` and INIT(`est`, r + 1) together (COB-5 (2)), then sends the INIT.
6. **Pass on.** It also sends INIT(A, r + 1) on weak support for that message, or when a value A with a lower rank than `est` joins `values`. It sends each such message once.
7. **Next round.** On strong support for INIT(A, r + 1), it adds A to the `values` of round r + 1 and starts that round with step 1. It may do so before question r is answered. This is safe, because only the first round answered with 1 gives the result (step 4).

*What holds, proved in Lean:* linked validators never get different results (`Value.consistency`), and every result is a valid value (`Value.validity`). In a strongly connected network, if each unblocked validator in reach gets at least one valid value and only finitely many, each gets a result with probability 1 (paper, proposition 29 and theorem 30). The expected number of rounds grows with the logarithm of the number of values (paper, appendix C).

## 5. From a proposal to a rule

**COB-11. Amendments.** An amendment changes one thing. Use the kind numbers of Appendix A.

1. Add or remove one block validator, replace one or both committee keys, or change its network address.
2. Set a rule switch.
3. Set a setting.
4. Remove a coin key.

For disabled kind 5 and reserved kind 6 see [BLK-7](chain-state-v1.md#blk-7-extensions-to-the-amendment-list).

Each amendment also names its slot k and the digest of the amendment ratified for slot k − 1. So the digest of an amendment stands for one change in one place.

Use the [single list of names, bounds and joint checks](#appendix-b-settings-and-switches). A new name or a wider range comes with a rule switch. A validator refuses support (COB-13), whatever its operator has said, if the name is unknown, the value is out of range or nothing would change.

**Where to reach a member.** On addition require one validator P2P address. Only the member can authorize its address or a change to it (Appendix A). Any validator can carry the signed request through COB-12. It still needs COB-13 support and ratification. A key change keeps the address. Removal needs no consent and drops the address with the seat. A returning member must sign again and may reuse a former address once free.

Check the signature, [R1 format](networking-v1.md#r1-build-the-address-list) and uniqueness before support. Refuse an unchanged address or one held by another ID in the running, next or deferred committee or assigned by a lower slot. A pending removal or move cannot free an address still in use. Compare canonical bytes, never DNS answers. An unreachable address costs the member its ability to receive traffic there. Count a silent member among the faulty ones. Its votes still need its key and its seat still counts towards quorum. Operators can remove it under this rule. No fine, automatic removal or vote for a substitute follows from a failed dial.

A validator refuses support for any of these changes to the block committee:

- adding a validator already on the list,
- adding a validator when 255 are already on the list (the FastPay committee count takes one byte),
- changing or removing a validator that is not on the list,
- assigning either key of another listed validator, a zero key on add or replacement, or replacing without change, or
- removing the last validator.

For kinds 1–4 check support against the projected rules and committee after **all** lower slots take effect. Also check addresses still held and the effective limits and quota steps of Appendix B against the latest final state. Do not repeat these checks on listing. All other steps of COB-7 to COB-17 run as usual, also for a change that the validator does not know or support. No switch or setting may limit which changes of validators are allowed. The list in the program must not hold such a name, and step 2 of COB-13 then keeps it out. Nobody can make such a change in any other way, and undoing one takes a new amendment.

*Why:* the paper is about "a set of protocol rules that evolves over time" (paper 2), and changes to the block committee "are executed as amendments through Cobalt" (paper 1).

**COB-12. Slots.** Amendments are ratified one after another, in **slots** 1, 2, 3 and so on. A validator ratifies slot k only after all slots below k. Any validator can propose. Those that listen to the proposer see the INIT, and others join once they have weak support for ECHO. Every pair of proposer and amendment has its own broadcast run.

**COB-13. Support.** A validator supports a proposal for slot k only if

1. it has ratified an amendment for every slot below k, and the proposal names slot k and the last one,
2. its program knows this change and can apply it on top of those earlier amendments (COB-11), and
3. its operator says yes to exactly this digest.

For a change of a validator or of a coin key, an unknown rule switch or setting in a lower slot does not matter. So an old program can still help to remove a bad validator.

Without a decision by the operator, the answer is no. The operator may say yes later. The validator then sends its ECHO under COB-7. Until the slot is ratified, the operator may take back a yes. The validator then sends no new ECHO for that proposal. An ECHO already on disk stands. When a slot is ratified, every other yes for it is void. A change that is still wanted is proposed for the next slot, and the operators are asked again.

*Why:* a yes counts "in the context of the amendments ratified before" (paper 4.4.1). Otherwise an old yes could bring back a change that has been undone.

**COB-14. The time stamp** (paper 4.5.1). Each validator keeps a set P of the proposals (A, k) that it has accepted by COB-7 and that have no time yet. Whenever its clock reaches a multiple T of 15 seconds, it does the following for T:

1. Send CHECK(P, T), even if P is empty. Include pairs only for slots still open in P, from your lowest unratified slot through 8 slots above it (COB-20). There is exactly one CHECK for each T, with rising times.
2. If at least q members of every subset have named (A, k) in their CHECK for T, send ACCEPT(A, k, T). You may do this for several pairs.
3. On weak support for ACCEPT(A, k, T), send the same message if you have not done so.
4. On strong support for ACCEPT(A, k, T), the pair (A, T) becomes a valid value of slot k. Remove all pairs of slot k from P. Add no more for k.

Steps 2 to 4 stay active for a slot until the validator has ratified it, has sent ACCEPT for the ratified amendment and time, **and** a final block lists the amendment.

*No T is used twice.* After the first CHECK (COB-19), take the next multiple after the greatest T of your own CHECKs, including pruned CHECKs. Get operator confirmation before sending more if your clock is over a day past your last own CHECK. After a pause, restart or clock jump, send missed CHECKs in order, at most 64 at a time, with the current P. Serve peers between batches. You may skip times through the last final Z (COB-17). After a clock setback, wait until your clock passes your last own CHECK time.

*Why:* if the proposer named the time, somebody could hold the proposal back until it had passed. In a strongly connected network, all unblocked validators get the same valid values, as long as steps 2 to 4 are active (proved: `Slots.valid_reaches_all`).

**COB-15. Ratifying.** Each slot has one run of COB-10 on the valid values of COB-14. Its result (A, T) **ratifies** amendment A for this slot, once all slots below are ratified. When A takes effect depends on its kind:

| Kind | Takes effect |
| --- | --- |
| Validator | In the block that lists it (COB-17), so at T + W at the earliest |
| Setting | In the first block, from the one that lists it on, in which every rule switch of a lower slot has taken effect |
| Rule switch | In the first block with a time of T + W + D or later |
| Coin key | From the next slot on (COB-9) |
| Kind 5 | See [BLK-7](chain-state-v1.md#blk-7-extensions-to-the-amendment-list) |

W and D are fixed at the start:

- **W, for finding out,** is two minutes. It is the paper's τ_adv, "the expected maximum amount of time that DABC should take to ratify some slot" (paper 4.5.1).
- **D, for installing,** is two weeks, and 15 minutes on `postfiat-testnet-1`. In this time operators install a program that knows the new rule. The paper does not have it. A change of a validator never waits for it, so a bad one can go quickly.

*What holds:* linked validators ratify the same amendments in the same order (proved: `Slots.one_order`). In a strongly connected network, times rise with the slots (`Slots.times_rise`). Rule switches and settings all together take effect in the order of their slots, and so do changes of validators among themselves (`Blocks.effect_in_order`).

*Why a setting waits for every switch:* an old program cannot know which settings depend on a new switch. If only some validators waited, their settings would differ until the switch is due (`SettingFaults.waiting_by_knowledge_splits`).

**COB-16. Knowing that nothing is missing** (paper 4.5.1). A validator is **complete up to time Z** if it has done the following for every multiple T of 15 seconds with T ≤ Z. In every subset it has found q members that sent a CHECK for T, and for every pair (A, k) in these messages it has ratified an amendment for slot k. It may choose the q members, and so leave out a liar. Times before the first T (COB-21) need no CHECKs. Neither do times up to the Z of the last final block, once it has ratified everything that the blocks list (COB-19).

*What holds:* a healthy, weakly connected validator has then ratified every amendment that it will ever ratify with a time T ≤ Z (proposition 36, `Slots.nothing_missing`; for times that a final block covers, `Blocks.covers` and `Blocks.voter_knows`). In a strongly connected network an unblocked validator does not wait for ever (proposition 35).

**COB-17. Into the blocks.** Every block has its own time X. It also names a time Z, a multiple of 15 seconds, up to which the changes are known.

1. X is later than in the block before. Z is not lower than in the block before, and X − W − D ≤ Z ≤ X − W.
2. The block lists, with their full text, their times T and in the order of their slots, all amendments with T ≤ Z that no earlier block lists.
3. A validator votes for the block only if it is complete up to Z and has the same list, times included. For a new block, the proposer names the latest Z that step 1 allows and up to which it is complete itself. A block that the block consensus makes it propose again keeps its X, Z and list.
4. A block applies the changes that take effect in it by COB-15. Rule switches and settings then hold for the whole block. Changes for the next committee and for FastPay count at the end of the block, after its Ready and End words (FPAY-24). A signature kind that a rule switch retires is retired at the height of the block in which the switch takes effect (FPAY-23).
5. A change of membership, either committee key, network address or a FastPay setting is then carried out at the next handover that can still take it. A change that takes effect in a handover block counts for the epoch after the one that this block opens. FPAY-27 fixes the signing committee at each height. See [BLK-8](block-rules-v1.md#blk-8-handover-in-three-blocks).
6. The block votes cover X, Z and the digest of the list, including the times T (Appendix A). In block C they cover the digest of the start content in place of the list. A handover block carries these fields too. They are outside the transaction limits of [BLK-2](block-rules-v1.md#blk-2-limits-on-bytes-and-work). The list is not optional, so a limit could stop the blocks. It stays short by itself: an amendment has at most 7,748 bytes, and in a strongly connected network no two get the same time T (`Slots.times_rise`). So for each minute that Z moves on, at most four can come in.

*What holds* in a strongly connected network, if at least one healthy validator of it voted for each block: no block misses a rule switch that is due, because T + W + D ≤ X means T ≤ Z (`Blocks.no_due_change_missed`). The signature of a new validator never counts for the block that admits it, or for an earlier one (`Replay.not_its_own_admission`). The same holds for one that was removed and comes back (`Replay.not_its_own_return`).

*When blocks stop.* If an accepted proposal stays undecided, or too many CHECKs are missing, Z stands still. Blocks go on until their time X passes Z + W + D. Then nobody may vote. The paper wants this, so that no two nodes run "different versions of a protocol" (paper 2). If no proposal is open, the CHECKs are empty, and Z and the blocks move on.

*Our own part.* The paper asks the protocol on top of Cobalt to agree on a time first, such as the close time of a ledger (paper 2). The field Z is how we do it.

**COB-18. A program that does not know the change.** If an amendment takes effect that a validator's program cannot apply, the validator stops voting on blocks and reports it. This is a reason not to vote. It never makes a block invalid.

**COB-19. Catching up.**

### Restart and storage

1. **After a pause with disk intact**, load your messages. Ask for missing ones (COB-5). Send skipped CHECKs (COB-14). Resume.
2. **Keep each slot's proof forever.** Preserve the signed messages that made you ratify (A, T). These are ACCEPT(A, k, T), FINISH(0) for every question before deciding round r, FINISH(1) for question r and FINISH((A, T), r). Keep the signers' Cobalt keys. Even after ratification or pruning, add matching ACCEPT and FINISH only from members of your own views, including any past view. In a strongly connected network every healthy validator that ratifies and keeps working eventually signs all these messages.
3. **When new or behind**, read blocks. Request proofs from those you listen to. Apply your own view as for late messages. Ratify in order. Send required ACCEPT and FINISH even for listed slots so newcomers get proofs (`Coin.ratifier_signs`, fixed views only). Block signatures cannot replace missing support. Report any old slot or listed amendment you cannot ratify. Report any block omitting a ratified amendment due by its Z (T ≤ Z). In either case withhold votes. For your first CHECK take the earliest T allowed by COB-21 strictly after both the last final Z and your greatest own CHECK time, including pruned CHECKs. Ignore missing bounds and peers' times.
4. **Pruning.** You may drop other slot messages once you have ratified, sent your proof messages and seen the amendment in a final block. In that write record the pruned slot, winning text, T and deciding round. Add only proof messages thereafter. Take no more steps for that slot. You may drop CHECKs for T once a final block names Z ≥ T. In that write preserve the greatest T of your own pruned CHECKs.
5. **Replay.** Whoever replays the blocks from the start gets the same validators, rules and settings at every height.
6. **Without a store**, require an explicit first start. Never restore an older copy under the same ID. Never reuse an ID after losing the store. You might contradict yourself. Return with a new Cobalt key and ID. Others add it to their views.

*Why:* Cobalt decides who makes the blocks, so its own safety must not rest on them (paper 1).

**COB-20. Floods.**

### Flood control

1. **Listeners.** Listeners may be untrusted (COB-1). Answer requests of types 20, 22 and 24 signed by the authenticated peer. Either side may request a key (type 26) unsigned, even in the first protected frame. Leave agreement state unchanged. Send no ECHO without operator approval.
2. **Repetitions.** Apply Appendix A's counts per sender. Drop excess messages.
3. **Points per connection.** Use the provisional defaults below. Subtract 128 points per second elapsed before charging, down to zero. Close on invalid or unsolicited answers. Close when the score exceeds the allowance (initially 512 points), with one exception. For members of your trust views resuming portions, pace answers separately on excess and let them continue. Raise the allowance with the number K of coin keys. One honest round can cost 2K points. The increase is to be measured and proposed by validator operators (part 10).
4. **Storage.** Limit messages to 67,108,864 bytes (64 MiB).
Across connections and portions keep messages at most 8 slots above the lowest unratified slot. Keep CHECKs at most 2 minutes ahead of your clock. Limit distinct future or unsupported signed plaintext to 64 MiB per original signer. Support means COB-3 support in the message's run regardless of operator approval.

Always admit one valid CHECK per signer and time within that time window, even for unknown pairs. There are at most 9 open slot numbers in the sender’s window. Several digests can name one slot. The u16 count allows 65,535 pairs. With the longest chain ID the signed maximum is 4,795 + 56 × 65,535 = 3,674,755 bytes (Appendix A). Exempt only these CHECKs, your own records and ratified proofs (COB-19). Count even FINISH, next-round INIT, SHARE, COIN and later rounds of the current slot.

Check limits before copying or saving. Bound indexes. Rebuild counts on restart. Drop excess without points once the original signature checks out. Fetch from the earliest gap as space frees (COB-5). Never evict proofs. Even at capacity admit a maximum frame. Stream a 64 MiB portion plus header. Proofs may span portions.

**How to charge.** For ordinary unsolicited traffic, charge one point on arrival. Add the applicable penalty below. Charge normally for frames dropped before checking the original signature. Drop coin messages you would not store before checking BLS shares or signatures.

| Event | Points |
| --- | ---: |
| Ordinary arrival | 1 |
| Duplicate | 16 extra |
| Malformed | 128 extra |
| Oversized | Close at the frame reader. The tracker’s 513-point weight is unused here |
| Bad signature | 256 extra |
| Valid requested answer or requested duplicate | 0 |
| Unsolicited duplicate SHARE or COIN | 1 (no extra duplicate penalty) |
| Answer of b wire bytes (including the 4-byte length and 16-byte tag), charged to asker | ceil(1000 × b / 262144) thousandths |

With the agreement engine present, defer the arrival point for unsolicited types 1–13 from a view member if the poll already collected a frame. Check for exact stored repeats first. Such a repeat costs only the duplicate penalty. Drop excess future gossip without the deferred point. Otherwise charge it before further processing. Charge a member’s request to resume a portion on the separate answer meter.

*Why:* the paper lets operators drop a spammer (paper 4.2.2).

## 6. What it guarantees

One order and full knowledge are in COB-15 and COB-16. Besides them (paper 2, 4.4.1):

| Property | Holds when | Proof |
| --- | --- | --- |
| **Agreement.** If a healthy validator in reach ratifies A with a time, all unblocked validators in reach eventually do so with the same time | the network is strongly connected | Lean, if runs of COB-10 end: `Slots.agreement` |
| **Democracy.** A majority of the honest members of one of your subsets supported A, in view of all changes before it | you are healthy and weakly connected | Lean: `Slots.democracy` |
| **Progress.** If all correct validators support some open amendment, some new amendment will be ratified | the network is strongly connected | Paper, theorem 37 |

## 7. Start

**COB-21. Start.** The **Cobalt start block C** is a handover after the [FastPay start block F](fastpay-v2.md#8-start-and-questions-to-validators). Require signatures from more than two thirds of the running validators.

1. **Content.** List W, D, the first validators with Cobalt, block and bridge keys, former ledger names, first trust views and one network address per validator. List the coin keys with each sharing subset once and one commitment per subset.
2. **Shares.** Before agreeing, check each coin key against every validator’s view. In at least one subset of that view require proofs from 2t + 1 or more members. Show that each share fits its commitment with a start SHARE (Appendix A). Sign it with the holder's Cobalt key. The dealer could sign with every share. On `postfiat-testnet-1` require all six for every key. Count a member losing its share before C as faulty. Operators should know of the loss before agreeing.
3. **Decision.** Use the parts and decision format in [BLK-6](chain-state-v1.md#blk-6-parts-of-the-cobalt-start). At inclusion require FastPay running. Require complete content matching that digest in the ledger. Perform these checks once, at inclusion.
    - Require one distinct [R1 address](networking-v1.md#r1-build-the-address-list) per member in the approved content. The approvals bind all addresses. Never fill a missing entry from a local file.
    - Match names and both committee keys to the 1–255 members in step 4. Require all keys to be nonzero and distinct within kind.
    - Check this chain in the content and every view. Require each validator's own view from slot 1. Check its numbers (COB-2). Verify its signature with the accompanying Cobalt key.
    - Require dealers and listed members to be start validators. Require at least one subset per coin key. Count at most 1,000 member occurrences across all subsets of all keys. Require each first view to contain a subset of each key. Check each subset's numbers. Require t + 1 commitment points starting with the key.
    - Require W and D to be positive multiples of 15 seconds. Require their sum below block time.
4. **Committee.** Apply the decision to the next committee still open to change (FPAY-24). Assign its members their Cobalt IDs. Record the digest beside that committee. The IDs enter the root. The digest stays outside it. Replace both on a newer start decision for that committee. If membership or either committee key changes, discard the digest. Restore [former IDs](fastpay-v2.md#8-start-and-questions-to-validators). Require a fresh decision.
5. **Block C** opens the epoch of a committee with that digest. Install the approved content without repeating checks. Use its addresses from C + 1. The old committee signs C. Name the new committee for C + 1 in the header. Later committees keep the IDs without the digest. Treat both IDs as one member for FPAY-4. From C carry each running member's last quote under its new ID. Leave other entries unchanged. For Z take the last multiple of 15 seconds at or before X_C − W, where X_C is block time.
6. Start at slot 1. Use the ID of block C, signed by the committee, as predecessor. Take the first multiple of 15 seconds after X_C as the first T.
7. Start `postfiat-testnet-1` with one subset of all six validators, t = 1 and q = 5.
8. From C change validators, rules and settings only through COB-17. Older decisions still ineffective at C lapse. Propose them anew.
9. From C use only the ledger committee for block validators. Ignore old emergency, link and council keys and old validator record proofs. From C + 1 carry every message between block validators inside a [session authenticated by both block keys](networking-v1.md#r5-identify-which-traffic-is-protected). Keep COB-5 identity proofs for Cobalt messages. Allow running, next and proposed members to catch up. Check earlier blocks under [BLK-3](block-rules-v1.md#blk-3-header-and-votes). Use Cobalt IDs for signing from C + 1.

*Why:* without the digest in the ledger, whoever proposes block C could put in Cobalt keys of its own.

## 8. Worked examples

More of them are on the [page with the checks](cobalt-v2-history.md#further-examples).

**A change of a price outside FastPay (hypothetical, after a switch adds it to Appendix B).** Six validators, one shared subset, t = 1, q = 5. All earlier switches are in force. Validator 1 proposes A for slot 7 at 12:00:03. Validators 1 to 5 support it at first. Validator 6 never does.

| Time | What happens |
| --- | --- |
| 12:00:03 | INIT(A). Validators 1 to 5 send ECHO. Validator 5's operator then takes back the yes. The ECHO stands |
| 12:00:04 | Everybody has five ECHO, which is strong support. All six send READY, also validator 6. Everybody has strong support and accepts |
| 12:00:15 | All send CHECK({(A, 7)}, 12:00:15). After five of them each sends ACCEPT(A, 7, 12:00:15). After five of these, (A, 12:00:15) is the valid value |
| 12:00:16 | ELECT, then FINISH(A). The yes-or-no run ends with 1. A is ratified for slot 7 |
| 12:02:15 | W is two minutes. The first block with Z at or after 12:00:15 lists A. Its header covers the time 12:00:15 with A. The price takes effect in that block |

**Blocks wait for Cobalt.** W is two minutes and D 15 minutes. Everybody is complete up to 12:00:00. The Cobalt messages of validators 5 and 6 get lost from 12:00:16 on, but both still sign blocks.

| Time | What happens |
| --- | --- |
| 12:00:15 | A is accepted for slot 7. All CHECKs name it, and (A, 12:00:15) is a valid value |
| 12:00:16 | ELECT arrives from only four, and q is 5. Slot 7 stays open |
| 12:02:00 | Blocks can name Z = 12:00:00 |
| 12:02:15 | A block could now name Z = 12:00:15, but nobody is complete up to there. Blocks go on with Z = 12:00:00 |
| 12:17:00 | X = Z + W + D. This is the last time a block may have. After it the blocks stop |
| 12:20:00 | The messages arrive, also the CHECKs of the time between. A is ratified for slot 7 |
| 12:20:05 | The next block names Z = 12:18:00 and lists A. If A is a rule switch, it was due at 12:17:15 and takes effect in this block. No block has missed it |

**One slot in two portions.** In slot 7 one member of the answerer's trust view has signed FINISH(0) for question 0 and FINISH(1) for the deciding question 1. The asker has the member's key and lists its ID in Other senders. The first portion ends with the lower digest in byte order. The answerer restarts and prunes slot 7. The asker sends Start 1, slot 7 and the last digest. The other FINISH still follows, even at the answerer's signer limit. Both belong to its ratified proof.

**Different views.** Take the 102 validators of part 1. Validators 1 to 51 trust 1 to 101, the others trust 2 to 102. With Cobalt, all of them can name the 100 common ones as an essential subset, with t = 33 and q = 67. These numbers are sound: 33 < 2 × 67 − 100 and 66 < 67. So any two of the 102 are linked as long as at most 33 of the 100 lie. Each can reach itself through its own list. Nobody has to switch sides as with XRP: everybody may support both proposals, and COB-10 picks one for all.

## 9. Rule, paper, reference, code, test, proof

Where the paper leaves a choice, we name a precedent or give our own rule. We know of no running chain that uses Cobalt itself. `R/` stands for `src/xrpld/` in [rippled](https://github.com/XRPLF/rippled) at `11de3ab`, `X/` for its `include/xrpl/`, `L/` for `src/` in [stellar-core](https://github.com/stellar/stellar-core) at `3c9814a`, and Sui is `mainnet-v1.49.2`. Our paths start under `crates/`. `C/` stands for `consensus_cobalt/src/`. All of it was read, not run.

"Base" means a function the new one is written from. Today's participant (`node/src/cobalt_shadow.rs`, `create_protocol_contribution`) is no base, because it signs all its messages at once. Every rule still needs a test on six validators.

*How the Lean model relates to this text.* A rule there is a condition under which an honest validator may take a step or send a message, and a theorem holds for every order of such steps and whatever liars send. Where the text is stricter than the model, what is proved for every run covers it too. For what happens "in the end" this does not follow, because a stricter rule could hold a validator up. The package's README lists what is assumed and what is left out, such as the limits of Appendix A, the checks of COB-11 and how messages are encoded.

The Lean theorems are in [`formal/lean/cobalt-v2`](https://github.com/postfiatorg/postfiatl1v2/tree/main/formal/lean/cobalt-v2) and build without `sorry`.

<!-- cobalt-rules v2 begin -->
| Rule | Paper | Reference | Ours | Test | Lean |
| --- | --- | --- | --- | --- | --- |
| COB-1 view | 2 | `R/app/misc/detail/ValidatorList.cpp` · `applyLists` (published lists), `updateTrusted` | Base: `C/trust_graph_governance.rs` · `build_trust_view` | `C/tests.rs` · `builds_nonuniform_trust_graph_and_linkage_report` | model: `Net` |
| COB-2 numbers | 2, (1) to (3) | `L/scp/QuorumSetUtils.cpp` · `checkSanity`. `R/app/misc/detail/ValidatorList.cpp` · `calculateQuorum` | `C/trust_graph_governance.rs` · `validate_essential_subset` | `C/tests.rs` · `validates_essential_subset_math_from_cobalt_paper` | `quorums_share_honest` |
| COB-3 support and reach | 4, lemmas 1, 2 and proposition 5. We require the starting validator to reach itself | `L/scp/LocalNode.cpp` · `isQuorum`, `isVBlocking` | `C/trust_graph_governance.rs` · `has_strong_support`, `has_weak_support` | `C/tests.rs` · `evaluates_strong_and_weak_support_against_local_view`, `linked_views_cannot_have_disjoint_strong_support_outside_fault_bound` | `linked_no_contradiction`, `Run.strong_gives_weak`, `Net.Reach` |
| COB-4 which view | Our rule, including CHECKs from older views | One view for each round: `R/app/misc/NetworkOPs.cpp` · `beginConsensus`. Check of links: `L/herder/QuorumIntersectionCheckerImpl.cpp` | Base: `C/trust_graph_governance.rs` · `analyze_trust_graph` | as COB-1 | `Changing.one_order`, `times_rise`, `nothing_missing`, `no_due_change_missed`, `same_rules`, `meets_of_overlap`, `two_of_six`, `newcomer_not_misled` |
| COB-5 sending | 2 for delivery. The handshake, time limits, dial rule, portions and key requests are ours | Session: `node/src/transport_session.rs` (R7). State on disk: `L/herder/HerderImpl.cpp` · `persistSCPState`, `restoreSCPState`. What goes on disk together and how to resume are our rules. Retries: `getMoreSCPState`. Rising slots: `sendSCPStateToPeer`. Missing nodes by ID: `R/app/ledger/detail/InboundLedger.cpp`. Asking again after 10 seconds: `L/herder/Herder.cpp` · `OUT_OF_SYNC_RECOVERY_TIMER` | To build | none | assumed: messages arrive. No transport timers, disk writes or restart losses modeled |
| COB-6 runs | 4.2.2, 4.3.2. Text requests and storage are ours | `L/overlay/ItemFetcher.cpp` | Base: message types in `C/core_types.rs` | none | Runs only. Requests are outside the model |
| COB-7 broadcast | 4.2, proposition 5, theorems 8, 10 | `L/scp/Slot.cpp` · `federatedAccept`, `federatedRatify` (a similar vote) | Base: `C/rbc_abba_mvba.rs` · `evaluate_rbc_echo_support_signed`, `rbc_ready_allowed_from_echo`, `rbc_accept_allowed_from_ready` | `C/tests.rs` · `evaluates_rbc_echo_and_ready_support_against_local_view` | `Broadcast.consistency`, `reliability`, `democracy`, `validity`, `censorship_resilience` |
| COB-8 yes or no | 4.3, theorem 24 | none | Base: `C/rbc_abba_mvba.rs` · `evaluate_abba_aux_support_signed` | `C/tests.rs` · `evaluates_abba_support_and_finish_consistency_against_local_view` | `Binary.consistency`, `validity`, `finish_same`. The end: by the paper |
| COB-9 coin | 4.1, appendix B, end of appendix A. Accepting dealers and holders outside the view is ours | Threshold signatures: Sui `crates/sui-core/src/epoch/randomness.rs` · `generate_randomness` | To build. `abba_common_coin` refuses live use | none | `Coin.same_coin`, `coin_agrees`, `rank_coin_agrees`, `gets_signature`, `keys_answer`, `start_key_answers`, `unblocked_gets_coin`, `Slots.same_below`, `Keys.book_same`, `removed_key_never_returns`, `last_key_stays`, `leaving_is_safe`. Assumes good shares combine. Assumes delivery within views only |
| COB-10 value | 4.4.2, proposition 29 and theorem 30 | Restoring `values` is our rule | To build. Replaces `build_mvba_valid_input_set` | none | `Value.consistency`, `validity`, `finish_same`. The end: by the paper |
| COB-11 amendments | 1, 2. The checks on membership and committee keys are ours | One validator at a time: `X/protocol` · `ttUNL_MODIFY`. List of names: `X/protocol/detail/features.macro` | Base: `types/src/shielded_bridge_governance.rs` · `GovernanceState` | none | none |
| COB-12 slots | 4.4.1 | none | Base: `C/dabc_registry.rs` · `ratify_dabc_amendment` | `C/tests.rs` · `ratifies_dabc_amendments_as_linear_parent_hash_chain` | `Slots.one_order` |
| COB-13 support | 4.2.4, 4.5.1. Taking back a yes is our rule | `R/app/misc/detail/AmendmentTable.cpp` · `AmendmentVote`, `persistVote` | To build | none | `Slots.ratified_context`, `no_replay`, `supported_with_yes`, `democracy`, `operators_decide` cover a past yes. Withdrawal is outside the model |
| COB-14 time stamp | 4.5.1, proposition 31. Clock confirmation and portions are ours | none | Base: `C/dabc_registry.rs` · `build_dabc_full_knowledge_check` | none | `Slots.valid_reaches_all`, `valid_finite` |
| COB-15 ratifying | 4.5.1, theorem 37 | W: `X/consensus/ConsensusParms.h` · `ledgerAbandonConsensus`. First record, then wait: `src/libxrpl/tx/transactors/system/Change.cpp` · `tfGotMajority`. D: `X/protocol/SystemParameters.h` · `kDefaultAmendmentMajorityTime`. At least 15 minutes: `R/core/detail/Config.cpp` | To build | none | `Slots.agreement`, `times_rise`, `Blocks.effect_in_order` |
| COB-16 complete | 4.5, lemma 33, propositions 35, 36 | none | To build. Base: `C/dabc_registry.rs` · `build_dabc_full_knowledge_checkpoint_signed` | none | `Slots.nothing_missing`, `Blocks.covers` |
| COB-17 blocks | 2, last paragraph on full knowledge. The header is ours (FPAY-20) | A change is written into the ledger: `X/protocol` · `ttAMENDMENT` | To build. Block time: `node/src/block_clock.rs` | none | `Blocks.no_due_change_missed`, `same_rules` (rule switches), `one_per_slot`, `slots_rise`, `voter_knows`, `not_before_wait`, `Blocks.all_judge_alike`, `vote_uses_only`, `Replay.not_its_own_admission`, `not_its_own_return` |
| COB-18 unknown change | left open | `R/app/misc/NetworkOPs.cpp` · `setAmendmentBlocked` | To build | none | none |
| COB-19 catching up | 2 (messages arrive). Recovery, first CHECK, late signatures and pruning are ours | `L/herder/HerderImpl.cpp` · `getMoreSCPState`, `sendSCPStateToPeer` | Base: `node/src/cobalt_shadow.rs` · `catch_up_signed_history` | `node/src/cobalt_shadow_tests.rs` · `signed_history_catch_up_refuses_gap_then_converges` | `Slots.proof_agrees`, `proof_suffices`, `Coin.ratifier_signs`, `Replay.went_along`, `replay_right`, `replay_right_voted`. No recovery clock |
| COB-20 floods | 4.2.2. Access, points and signer limits are ours | Points: `R/overlay/detail/PeerImp.cpp` · `charge`. `X/resource/Tuning.h` · `kDropThreshold`. 64 MiB per message: `R/overlay/Message.h` · `kMaximumMessageSize` | To build | none | CONT sets: `Floods.honest_conts_fit`, `honest_all_count`, `restart_fits`. No storage or point limits modeled |
| COB-21 start | appendix B, "decent initial setup". The decision, view checks, keys and access to blocks are ours | FPAY-27 handover | To build | none | Timing only: `Blocks.can_go_on`, `start_leaves_time` |
<!-- cobalt-rules v2 end -->

All rules together, with six validators and one liar: `Example.all_ratify`, `all_may_vote`, `liar_fails`. Not getting stuck, and the comparison with XRP: [`formal/lean/cobalt-not-stuck`](https://github.com/postfiatorg/postfiatl1v2/tree/main/formal/lean/cobalt-not-stuck), `Example9`.

## 10. Limits

- **Safety rests on the views.** Validators that share no sound subset, or only ones with more than t liars, can decide differently. COB-4 shows shared subsets and their limits.
- **A setting can wait up to two weeks,** also a pause for emergencies, if a rule switch of a lower slot is waiting (COB-15).
- **No new coin key for now** (COB-9 (a)). A new validator needs none, because it uses existing keys. But every coin needs all keys, and each key needs its dealer or t + 1 holders.
- **How many of the six may be lost.** At the start all six hold a share of every key, and t is 1. If no dealer is counted on, at least two of them must stay, work and be honest, and their shares must reach the others. So at most four may be lost for good, or three if one of the rest may fail. A holder that loses its disk is lost. This counts only the coin. With one subset of all six, only one may be missing (q = 5), and a new view waits for the open slot. So views have to be changed after each loss, before the next.
- **Changing views needs care.** The proofs cover it only under the two conditions of COB-4, which nobody can enforce. Two things are not proved for a change: that decisions also come to an end, and that nobody needs a holder of a coin key after it has gone by COB-9 (d).
- **A dead coin key is rare but final** (COB-9 (d)). If its dealer cannot sign either, operators have to agree on a new Cobalt start block. The paper has no other way.
- **Blocks can stop** (COB-17), also when so many validators are silent that some subset has fewer than q left.
- **Several validators in one hand count as several.** One operator runs all six of `postfiat-testnet-1` today. Cobalt protects against that operator only once others run validators and views name them.
- **A liar stays in the block committee** for at least W and until the next handover of FastPay.
- **Cobalt cannot replace a block committee that has stopped.** A handover needs a block signed by the old one. The paper's appendix A has a way around this, which is not included here.
- **A validator that sent CHECKs too far ahead** must wait for its clock to catch up, because it never sends two CHECKs for one T (COB-14). If that is too long, it comes back under a new ID.
- **Operators.** Keep each validator synchronized to independent time sources and alert on a five-second error in either direction or fewer than five timely CHECKs, before block votes or rule changes stall.
- **To measure:** COB-20 points and limits, including 64 MiB per signer, and whether 15 seconds and two minutes suit validators in different places.

## Appendix A. Formats

**How bytes are written.** As in [FastPay, Appendix A](fastpay-v2.md#appendix-a-formats): fixed widths, big-endian, lists with their length first, no optional fields, nothing left over. Lists have their length in a u16 here (type 9 uses u32), and names in a u8. The digest of an object is `SHA3-384(tag || 00 || bytes)`. A signature covers `tag || 00 || bytes`, with ML-DSA-87 and the context `postfiat.cobalt.v2`. **Chain** is the chain ID with its length (1 + at most 64), the genesis hash (48) and the protocol version (u32). The ID of a validator is the SHA3-256 digest of its Cobalt public key. Whoever has the key of an ID sends it on request (types 26 and 27), also one that it keeps with a proof (COB-19). The key with which it signs blocks is a separate one. Times are u64, in milliseconds. Each T, including the first T in GET-MESSAGES, is zero or a multiple of 15,000. COB-21 fixes the first CHECK time.

**Opening a Cobalt connection.** Cobalt uses the same building blocks as the node's [validator session (R7)](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/networking-v1.md#r7-establish-and-use-a-session), with ML-KEM-1024, HKDF-SHA384 and one AES-256-GCM key and counter per direction. For connections between block validators see COB-21. Apply R7's key checks. On receipt of a hello or reply, first derive the sender's ID from its Cobalt key. Close on your own ID or any failed check.

1. The dialer makes a fresh ML-KEM-1024 key pair and sends a signed hello with the encapsulation key.
2. The listener checks the hello signature and the key before encapsulating. It gets a 32-byte shared secret and sends a signed reply with the ciphertext.
3. A dialer that knows the expected ID closes if another ID answers. It checks the reply signature and ciphertext length before decapsulating.
4. Derive the keys below. Apply COB-5 (3) to the first protected frame.

**Hello and reply.** Each side sends its Cobalt public key (2,592), 32 fresh random bytes, the encapsulation key or ciphertext (1,568) and its raw signature (4,627), without a length prefix. Sign and digest the same fields under `postfiat.cobalt.handshake.v2` as above. In order the fields are Chain, role (u8, 0 for the dialer, 1 for the listener), sender ID (32), sender's random bytes (32), parent and the key or ciphertext (1,568). The hello has an empty parent. The reply's parent is the hello digest (48). Neither digest includes the signature.

**Session keys.** Use HKDF-SHA384 on the shared secret. The salt is SHA-384 of the reply digest as 96 lowercase ASCII hex digits. As in R7, expand 32 bytes per direction with the ASCII hello schema `postfiat-validator-session-mldsa-v2` followed directly by `initiator` for the dialer sending or `responder` for the listener sending.

**On the wire.** After the exchange send each message in its own frame. Send the plaintext length (u32), the AES-256-GCM ciphertext of that length and the authentication tag (16). The plaintext is the message below with its signature (4,627) when present. Refuse lengths above 67,108,864 before reading the ciphertext. A frame takes at most 4 + 67,108,864 + 16 = 67,108,884 bytes.

Use the sender's direction key. The associated data is the ASCII hello schema followed by the four length bytes. The nonce is implicit, four zero bytes followed by the direction's counter (u64, big-endian). Start each at zero. For each frame take the current counter and increment it once. Close on overflow or failed authentication before sending or accepting the frame.

Types 26 and 27 carry the sending peer's handshake ID in Sender. They need no ML-DSA signature because the digest of the key must match the requested ID. COB-20 says whose requests get an answer. A view is its bytes and the signature.

**View** `postfiat.cobalt.view.v2`: Chain. Owner (32). Number of the view (u64). First slot it counts for (u64, at least 1). Subsets: count (u16, at least 1), then for each the number of members (u16), t (u16), q (u16) and the member IDs in rising order. All subsets together may list at most 1,000 members, where a validator counts once for each subset it is in.

**Digest of a subset** `postfiat.cobalt.subset.v2`: Chain, then the subset as in the view.

**Amendment** `postfiat.cobalt.amendment.v2`: Chain. Slot (u64). Digest of the amendment before (48). Kind (u8). Content. Read the kind, then the action or name length and any address length below.

| Kind | Content |
| --- | --- |
| 1 one validator | Action (u8), ID (32). For 2 (replace keys, at least one changes), 3 (remove) and 4 (add) write block key (2,592) and bridge key (64), both zero for removal. For 5 (change address) omit both keys. For 4 and 5 finish with Address and the member’s signature (4,627) |
| 2 rule switch | Length of the name (u8), name in ASCII, u8: 0 off, 1 on |
| 3 setting | Length of the name (u8), name in ASCII, value (u64) |
| 4 coin key | u8: 2 remove (1 is kept free for the draft). Dealer (32), public key (96) |

**Address** is a u16 byte count from 1 to 256 followed by that many ASCII bytes in R1 form. For actions 4 and 5 sign the amendment from Chain through Address under the amendment tag and context above. Use the joining block key for 4 and the member’s block key after lower slots for 5. The signature binds the slot, predecessor and ID. Include the signature in the amendment digest. Action 1 is reserved.

Use [BLK-7](chain-state-v1.md#blk-7-extensions-to-the-amendment-list) for kinds 5 and 6.

**Message** `postfiat.cobalt.message.v2`: Chain. Sender (32). Slot (u64). Type (u8). Fields by type. A value is an amendment digest (48) and a time (u64). A run of COB-8 inside a slot is named by the round of COB-10 (u32).

| Type | Rule | Fields |
| --- | --- | --- |
| 1 INIT | COB-7 | The amendment. The sender is the proposer |
| 2 ECHO, 3 READY | COB-7 | Proposer (32). Amendment digest (48) |
| 4 CHECK | COB-14 | Time (u64). Pairs: count (u16), then slot (u64) and amendment digest (48) each, rising, no pair twice |
| 5 ACCEPT | COB-14 | Amendment digest (48). Time (u64) |
| 6 INIT, 7 ELECT, 8 FINISH | COB-10 | Round (u32). Value (56) |
| 9 CONT | COB-10 | Round (u32). Values: count (u32), then 56 each, rising |
| 10 INIT, 11 AUX, 12 FINISH | COB-8 | Round of COB-10 (u32). Round (u32). Bit (u8) |
| 13 CONF | COB-8 | Round of COB-10 (u32). Round (u32). Set (u8: 1 for {0}, 2 for {1}, 3 for both) |
| 15 SHARE | COB-9 | Tag of the coin (48). Public key (96). Digest of the subset (48). Place of the member (u16). Share of the signature (48) |
| 16 COIN | COB-9 | Tag of the coin (48). Public key (96). Signature (48) |
| 20 GET-VIEW | COB-4 | Owner (32) |
| 21 VIEW | COB-4 | The view with its signature |
| 22 GET-AMENDMENT | COB-6 | Amendment digest (48) |
| 23 AMENDMENT | COB-6 | The amendment |
| 24 GET-MESSAGES | COB-5, COB-19 | First slot (u64, at least 1). First T (u64). Other senders: count (u16), then IDs (32 each), strictly rising. Start (u8). Mark (48) |
| 25 DONT-HAVE | COB-5 | Type of the request (u8) and its fields |
| 26 GET-KEY | COB-5 | ID of a validator (32) |
| 27 KEY | COB-5 | Cobalt public key (2,592). The receiver compares its digest with the ID |
| 31 PORTION | COB-5 | Digest of GET-MESSAGES (48). Number of messages that follow (u32). More (u8, 0 no, 1 yes) |

Types 4, 20 to 27 and 31 have slot 0, and so has type 15 for the start (COB-21). Running validators ignore SHAREs for slot 0. The numbers 14, 17 to 19 and 28 to 30 are kept free for the draft.

**Single requests.** Allow at most 64 open requests of types 20, 22 and 26 combined per connection. Do not send a single request on a connection with an open portion if another can serve it. Answer or close. The asker closes after 10 unanswered seconds with no peer bytes; pause on bytes, restart after a portion.

**GET-MESSAGES.** In Other senders list only IDs whose Cobalt keys you hold. Fetch missing keys first with GET-KEY (type 26) so you can check each signature. Use the digest of the Message above, with its tag but without the length or signature. It covers the sender, slot, type and all fields, including any round numbers. From the store take messages of types 1 to 16 signed by the answerer or by a sender the asker named. For a pruned slot only proof messages remain. Take slots from the first slot on, then CHECKs from the first T on. Within each slot or T take distinct digests in rising byte order.

| Start | Where to begin |
| --- | --- |
| 0 | At the beginning of the requested range. The mark is 48 zero bytes |
| 1 | In the first slot, strictly after the marked digest. Then take later slots and CHECKs as usual |
| 2 | CHECKs only. In the first T take digests strictly after the mark, then all later T |

Refuse GET-MESSAGES if Start exceeds 2, Start is 0 with a nonzero Mark, First slot is 0, First T is not a multiple of 15,000 or Other senders are not strictly rising.

Send PORTION in its own frame, followed immediately by exactly the stated messages, each signed as stored in a fresh frame. Time each frame by its declared bytes (COB-5 (1)). Stop before the next would exceed 67,108,864 bytes (64 MiB) of plaintext in total. Exclude PORTION and the 20 extra bytes per message. Set More to 1 if messages remain, otherwise 0. For an empty answer send PORTION with count and More both zero.

The asker keeps only one GET-MESSAGES open per connection and accepts PORTION only for that request. Close the connection if any check fails.

- The answerer's signature on PORTION is valid and the digest matches the open request. More is 0 or 1. With More = 1 the count is positive.
- The stated messages follow in strict order within the requested range, past any mark. Each has an assigned type from 1 to 16 and a valid original signature from the answerer or a named sender.
- The sum of their length fields is at most 67,108,864 bytes.

Count a repeated message only once. For More = 1 keep the sender list and resume after the last checked message of the complete portion. For a slot message use Start 1 with that slot, the same First T and the message digest. For a CHECK use Start 2 with that T, the same First slot and the CHECK digest. If a portion breaks off, repeat its request without advancing the mark. Comparison needs no saved position and works even if the marked message has gone. A fresh request with Start 0 picks up messages that arrived before the mark in sort order.

**Coin keys.** BLS12-381 keys use G2, signatures G1. Require prime subgroup membership. Allow the neutral element for higher commitment points only, never for keys, public shares or signatures.

**Sharing.** The place i of a member is its position by rising ID, starting with 1. Place 0 is the secret and is refused.

**Curve.** Points are compressed, numbers big-endian. The 48 bytes of the coin's tag are hashed to G1 with the domain tag `BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_NUL_`. A signed share is that point times f(i). The commitment is the coefficients of f, from c_0 to c_t, each times the base point G of G2. So its first point is c_0 × G = p. The public share of member i is Σ_l i^l × (c_l × G), which is f(i) × G. From t + 1 signed shares the signature of p follows by Lagrange's formula for the value at 0. The SHARE for the start (COB-21) is a message of type 15 with slot 0. Its tag is the digest `postfiat.cobalt.start.v2` of Chain and the public key.

**Blocks** use [BLK-3](block-rules-v1.md#blk-3-header-and-votes). Each mandatory amendment list (COB-17) begins with its count (u16). Each entry gives T (u64) followed by the full amendment above, in slot order.

Use [BLK-6](chain-state-v1.md#blk-6-parts-of-the-cobalt-start) to put the following content on the ledger.

**Start content** `postfiat.cobalt.start-content.v2`: Chain, then

- the validators: count (u16, 1 to 255), then for each, by strictly rising Cobalt ID, its Cobalt public key (2,592), its block (2,592) and bridge (64) public keys, its name in the ledger so far (length u8, then ASCII, see FPAY-33 for the former ID), and its first view with the signature,
- the coin keys: count (u16, at least 1), then for each, by rising key, the dealer (32), the public key (96) and its subsets: count (u16, at least 1), then for each, by rising digest, the subset as in a view and the t + 1 points of its commitment (96 each), and
- W (u64) and D (u64).
- Append exactly one Address per validator in the same order, with no second count. Reject a missing or partial list and any trailing bytes.

This follows Sui’s [validator metadata](https://github.com/MystenLabs/sui/blob/62b9f371e37e618b7048417e2d232d6cd678c967/crates/sui-framework/packages/sui-system/sources/validator.move#L698-L710) and [epoch change](https://github.com/MystenLabs/sui/blob/62b9f371e37e618b7048417e2d232d6cd678c967/crates/sui-framework/packages/sui-system/sources/validator.move#L868-L879). Cobalt authorizes a named member’s request by slot. Only the validator transport needs a route here.

**How often (COB-20).** Per sender count one ECHO and one READY per broadcast run, one ACCEPT per amendment and time, one CHECK per T and one type 12 per COB-8 run. Per round count one each of types 7, 8, 11 and 13, and one each of types 6 and 10 per value. Count a type 9 set only if it contains or is contained in every set already counted from that sender this round. Honest sets fit in any order.

Per sender, coin and key count one COIN, and one SHARE for each subset C names for that key. Count only tags of runs and rounds reached in that slot and keys on its list (COB-9 (b)). For future slots store these messages only for keys from C. A message can be well formed even if its tag matches no round reached yet or the sender may not have applied a key removal. Once the sender's signature checks out, store it within the 64 MiB limit or drop it without points.

COB-5 (2) includes any FINISH of type 12 from COB-8 step 6 and the INIT of type 6 from COB-10 step 5 in the same write as the coin and `est`.

FINISH of type 12 is sent once in a run, with round 0. The tag of a coin is the digest, with `postfiat.cobalt.coin.v2`, of Chain, slot (u64), round of COB-10 (u32), and round of COB-8 (u32), or 4,294,967,295 for the coin of COB-10 itself. No round of COB-8 has this number.

**The coin** is the digest `postfiat.cobalt.coin-value.v2` of the tag (48), the number of keys (u16) and their signatures (48 each) in the order of the keys. COB-8 uses the lowest bit of its last byte.

The sizes of the messages are on the [page with the checks](cobalt-v2-history.md#programs-that-check-the-numbers).

## Appendix B. Settings and switches

**Support under COB-11.** Match these ASCII names byte for byte. Kind 3 carries a u64. Check the range before narrowing to the type shown. Kind 2 carries a u8. Refuse support for unknown names, wrong kinds, no change or a failed joint check after applying every lower slot. Use COB-15 and COB-17 for effect. A range limits a vote. It changes no fee, balance, transfer amount or number of users.

The list follows the [XRP Ledger feature list](https://github.com/XRPLF/rippled/blob/11de3ab5c29e4b5a985922738f21adea3ff0c312/include/xrpl/protocol/detail/features.macro) and Sui’s [typed protocol configuration](https://github.com/MystenLabs/sui/blob/62b9f371e37e618b7048417e2d232d6cd678c967/crates/sui-protocol-config/src/lib.rs#L833-L850). **Initial** gives the published starting values. At C read the actual FastPay settings from the opening epoch and, only if active at C − 1, the effective private quotas. Empty change maps in [tag 67](chain-state-v1.md#appendix-a-state-rows) mean no overrides. The reference price comes from FPAY-4. It has no setting. Below, `M32` is 4,294,967,295. Both ends are inclusive.

| Exact ASCII name | Kind and type | Initial | Minimum | Maximum | Owner | Joint check |
| --- | --- | ---: | ---: | ---: | --- | --- |
| `storage_price` | 3 u64 | F decision | 0 | 209,622,091,746,699,450 | FastPay FPAY-14 | 88 times price fits u64. Compute refund in u128 |
| `load_limit` | 3 u32 | 300 | 1 | M32 | FastPay FPAY-13 | V certificates per validator. One setting |
| `max_bytes` | 3 u32 | 2,000,000 | B | M32 | Block rules BLK-2 | Both block limits must fit |
| `max_work` | 3 u32 | 4,096 | Wk | M32 | Block rules BLK-2 | Both block limits must fit |
| `order_min_fee` | 3 u32 | 25 | 0 | M32 | FastPay FPAY-4 | Base units a |
| `fee_bytes_per_unit` | 3 u32 | 512 | 1 | M32 | FastPay FPAY-4, 31 | Divisor b for orders and deposits |
| `order_ml_dsa_87_fee` | 3 u32 | 16 | 0 | M32 | FastPay FPAY-4 | Units c per quorum vote |
| `order_slh_dsa_fee` | 3 u32 | 128 | 0 | M32 | FastPay FPAY-4 | Extra units d for an SLH owner |
| `deposit_min_fee` | 3 u32 | 22 | 0 | M32 | FastPay FPAY-31 | Floor in atoms |
| `deposit_new_coin_fee` | 3 u32 | 10 | 0 | M32 | FastPay FPAY-31 | Add once per new coin |
| `deposit_ml_dsa_87_fee` | 3 u32 | 10 | 0 | M32 | FastPay FPAY-31 | Per ML signature, including guard |
| `deposit_slh_dsa_fee` | 3 u32 | 128 | 0 | M32 | FastPay FPAY-31 | Per SLH signature, including guard |
| `accepted_signature_kinds` | Derived list of u8 | [1, 2] less retirements | 1 | 2 | FastPay FPAY-23, Appendix A | Nonempty. Bounds per element. Strictly increasing. No kind-3 value |
| `pq_max_proofs_per_block_v1` | 3 u32 | 4 | 1 | 16 | PQ quota B.3.4 | P. Check steps, U_cap and max_bytes |
| `pq_max_verify_units_per_block_v1` | 3 u32 | 1,024 | 256 | 4,096 | PQ quota B.3.4 | U_cap ≥ 255 × P |
| `retire_ml_dsa_87` | 2 u8 | 0 | 0 | 1 | COB-17(4), FastPay FPAY-23 | Once on, remove owner kind 1 permanently |
| `retire_slh_dsa_shake_256s` | 2 u8 | 0 | 0 | 1 | COB-17(4), FastPay FPAY-23 | Once on, remove owner kind 2 permanently |
| `key_registry_v1` | 2 u8 | 0 | 0 | 0 | Key registry KEY-12 | Off only. See switch prerequisites below |
| `pq_series_exit_freeze_v2` | Reserved 2 u8 | 0 | 0 | 0 | Chain state BLK-7, PFSH04 §5.5 | Disabled. No vote enables kind 5 yet |

**FastPay.** [FPAY-23](fastpay-v2.md#6-the-epoch-and-its-end) fixes settings within an epoch. `V` is notation only. Refuse it as a new wire name. Apply the eight fee rows in order to the two formulas. Recompute the [incoming price bound](fastpay-v2.md#3-orders-and-coins) with the first four. For Ready, cap the member’s own quote or, if unset, the running price at that bound. For a silent member apply FPAY-4 to the calculation alone. Fee votes leave signature work weights unchanged. For a deposit take the greater of its floor and the sum of rounded-up byte units, new coin fee and both applicable signature charges. Never multiply that sum by the reference price.

**Voting floors.** A new member can join before a larger budget takes effect. Always size for 255 members (q = 171). While SLH owner signatures are accepted require at least 824,830 bytes and 299 work units. Once only ML remains, require 799,665 bytes and 172 units. For each dimension take the greater of that floor and the largest published bridge piece including outer signatures. Until publication use the same figures as for the largest certificate. B and Wk are these minima, subject also to the quota check below. Refuse support for anything smaller even on a small committee. Keep the [BLK-2](block-rules-v1.md#blk-2-limits-on-bytes-and-work) route checks.

**Private quotas.** If quotas were inactive at C − 1, omit both rows from the catalog. Otherwise inherit the pair then in force. Pending changes lapse under COB-21(8). Activation heights stay outside this list. Use one parameter per slot and COB-15 timing. Require U_cap ≥ 255 × P and, for P above 4, `max_bytes` ≥ 208,515 × P, including on budget cuts. Check each step against the value in force. A pending raise cannot qualify another vote. For increases above four allow only 4 → 8 and 8 → 16. Keep [B.3.4](pq-proof-block-quota-v1.md#b34-signed-governance-and-historical-execution) qualification and BLK-2 fee and work checks. Archive bytes follow 160,000 × P.

**Switches.** Zero means off, one on. Retirement is one-way, covers only FastPay owner kinds and cannot restore an earlier retirement. Use the list at F less all effective retirements under FPAY-23. Never retire the last accepted owner kind. Refuse support for retirement of an absent kind. A vote cannot write a second copy as a mask. Keep `key_registry_v1` at 0 until `key-registry-v1.md` is on main and its implementation is gated by that switch. Widen the range only under COB-11. The [BLK-7 freeze](chain-state-v1.md#blk-7-extensions-to-the-amendment-list) stays unavailable until its implementation and enabling rule are approved.

### Founder choices still open

- **Fees and storage.** The bounds above enforce arithmetic only. Propose keeping the eight launch values and the storage price approved at F until the cost measurements in FastPay part 11 justify narrower voting bands. The example price of 100 is illustrative.
- **Capacity.** Propose retaining the launch budgets and V until full blocks and closing queues have been measured for the target committee. The u32 ceiling gives no assurance a machine can handle that load.
