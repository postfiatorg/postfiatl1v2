# Cobalt

## 1. What it does

**Cobalt lets validators change the rules, and the list of validators, together. Each validator decides for itself whom it trusts.** One of them proposes a change, and the others support it or not. With enough support the change is ratified and gets a time. All validators ratify the same changes, in the same order, with the same times.

This is the protocol of the paper [Cobalt: BFT Governance in Open Networks](https://arxiv.org/abs/1802.07240v1) by Ethan MacBrough, written down for the Post Fiat ledger. That ledger runs today as the test network `postfiat-testnet-1` with six validators ("this chain"). A block committee orders its payments, or settles them before any block by [FastPay](fastpay-v2.md). Cobalt decides who is in that committee and under which rules it works.

**Why Cobalt.** If everybody follows one list, its publisher controls the network. If the lists differ, a protocol made for one list can fail. XRP's own protocol needs about 90% common members against forks. Its authors show 102 validators with 99% common lists and no liar that are stuck for ever: half are on one ledger, half on another, and nobody may switch until people step in ([Chase and MacBrough](https://arxiv.org/abs/1802.07242), example 9). Cobalt needs a little more than 60%. For the same 102 validators we have proved in Lean that XRP's rules stay stuck whatever happens later, and that Cobalt always has a way on to a decision, the same one for all. That needs messages to arrive and the coin to work (part 10).

| Question | Answer |
| --- | --- |
| Who can stop a change? | Enough of the validators you trust, simply by not supporting it. Silence counts as no. |
| Do all have to trust the same list? | No. Two validators that share one sound group of trusted validators never decide differently. |
| Do payments wait for Cobalt? | Normally not. Blocks stop only if an accepted proposal stays undecided, or too many validators send no CHECK, for longer than the longest waiting time of a change. That is two weeks and two minutes, and 17 minutes on `postfiat-testnet-1` (COB-17). |

**How a change becomes a rule.** It passes five steps.

| Step | What happens | Rules |
| --- | --- | --- |
| 1. Propose | A validator sends a change to all who listen to it. Those whose operators said yes support it | COB-7, 11 to 13 |
| 2. Date | Every 15 seconds, validators report which accepted proposals still have no time. This gives them one | COB-14 |
| 3. Choose | One proposal with one time wins the slot, also if several compete | COB-8 to 10, 15 |
| 4. Wait | The change waits until everybody can know about it. A change of the coin keys does not wait | COB-9, 15, 16 |
| 5. Apply | A block lists the change. A validator or a setting takes effect there, a rule switch after the time for installing. Changes for the block committee and FastPay are carried out at a handover | COB-15, 17 |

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

- *Proved in Lean.* These proofs are about the protocol, not about code. Linked validators never decide differently, and every result had real support (COB-2, 3, 7, 8 and 10). Validators ratify in one order, with the same times, and only on a yes given for that very place (COB-12 to 15). No rule switch that is due is missed, and after the start there is always a next block that can be made (COB-16, 17 and 21). Linked validators get the same coins (COB-9). Whoever replays the blocks gets the same validators, rules and settings (COB-19).
- *Proved in Lean, on not getting stuck.* In a strongly connected network, from every state that COB-8 and COB-10 can reach, there is a way on in which every unblocked validator gets a result.
- *Not proved.* How long that takes, and the sharing of a key itself (COB-9, step a), which its authors have proved.
- *Taken from the paper.* Decisions end with probability 1 (theorems 24 and 30). Proposition 35 and theorem 37 rest on this.
- *Assumed.* Signatures and digests are safe, trust views stay fixed or change as COB-4 describes (what happens "in the end" is proved for fixed views only), messages between working validators arrive, and the coin's building blocks hold: a key has only one valid signature on a tag, any t + 1 good shares give it, and if an honest member has its share of a key, every working member of that subset gets one too.

**How to read this.** "Paper 4.2" is a section of the paper, and theorems are the paper's. "Part 5" is a part of this document. Part 9 names what was taken from other chains. [Earlier documents, tests and checks](cobalt-v2-history.md) have their own page.

## 2. Trust and faults

**COB-1. Trust view.** Every validator has its own **trust view**: a list of **essential subsets**. An essential subset S is a set of n validators with two numbers. t is the number of members that may lie, and q is the number that must take part. The **trusted list** of a validator is the union of its subsets. It listens to these validators and to nobody else. Two subsets with the same members but different numbers are different subsets. Operators choose the views of their own validators.

**COB-2. Sound numbers.** A validator refuses a view unless it has at least one subset and every subset satisfies (paper 2):

```text
0 ≤ t, q ≤ n      t < 2q − n      2t < q
```

*Why:* by the second condition, any two groups of q members share an honest one. Without the third, nothing could be decided even if everybody were honest. If n ≥ 3t + 1 and q = n − t, all conditions hold. This chain has n = 6, t = 1 and q = 5.

**COB-3. Support.** A validator has

- **strong support** for a message when it has received it from at least q members of **every** one of its subsets,
- **weak support** when it has received it from at least t + 1 members of **some** subset.

If the validator is a member itself, its own message counts.

*Why:* two facts carry everything else. **Linked validators never have strong support for two contradicting messages** (lemma 2, `linked_no_contradiction`). **If one of two fully linked validators has strong support for a message, the other will get weak support for it** (lemma 1, `Run.strong_gives_weak`). The first holds no matter whom the others trust, so a badly chosen view harms only its owner.

**Kinds of validators**

- A validator **lies** if it sends a message that the rules do not allow. One that has only stopped is faulty but still honest.
- A validator is **healthy** if liars cannot mislead it. To find the healthy ones, start with the set of all liars. Add every validator that has, in one of its subsets, more than min(t, n − q) members of this set. Repeat until the set stops growing. Everybody outside it is healthy.
- A validator is **unblocked** if, in addition, the faulty ones cannot hold it up. The search is the same, but it starts with all validators that are unhealthy or not working.

**How two validators are connected**

- They are **linked** if they share a subset in which at most t members lie. (The paper writes "fewer than t" but proves it for "at most t".)
- They are **fully linked** if, in addition, at least q members of that subset work correctly, and t ≤ n − q.
- A validator can **reach** everybody on its trusted list, everybody on the lists of the honest ones among them, and so on.
- A validator is **weakly connected** if it is fully linked with every healthy validator it can reach.
- A validator is **strongly connected** if all healthy validators it can reach are fully linked with each other. Where this document says "in a strongly connected network", it means one strongly connected validator and all those it can reach.

*Example:* on this chain all six share one subset with t = 1 and q = 5. If one of them lies and the other five work, these five are healthy, unblocked and strongly connected. If two lie, nobody is healthy.

**Time.** Messages may take any time to arrive. Clocks matter only for sending CHECK (COB-14), and a wrong clock never makes a decision wrong. Up to n − q wrong clocks in each subset do no harm. If more are slow, proposals wait longer for their time. If those clocks fall further behind the blocks than the longest waiting time (W + D, COB-15), the blocks wait too. If more are fast, a proposal waits until the other clocks have caught up with them, and gets that later time. If they are ahead by more than W + D, the blocks wait in the meantime too.

**COB-4. Which view counts.**

1. Everything that belongs to slot k (part 5) uses the validator's view for slot k. This includes the test in step 2 of COB-14 for a pair (A, k).
2. CHECK belongs to no slot. It counts with the view for the lowest slot not ratified yet. If this view names somebody new, the validator asks for the stored CHECKs of that member.
3. A new view starts with a slot for which the validator has not sent any message yet.
4. Every validator hands out its signed view on request. Before an operator confirms a new view, the program lists every validator it can reach. For each it says, for the old and the new view, which subsets they share and how many of their members may lie or fail before the link is lost. Lost links come first, with a warning.

*Why:* every run belongs to one slot and needs one fixed view for each validator. Order, times, full knowledge and the blocks also hold over changes of views (`Changing.one_order` and others, proved in Lean) if two things are true:

- In every slot, the healthy validators cannot be misled, and any two of them are linked.
- From one slot to the next, their subsets overlap enough. With the same n and t, and q = n − t, at most n − 3t − 1 members may be replaced at a time. For six validators with t = 1 that is two.

Nobody can enforce this, because every operator chooses alone. The proof follows one fixed group of validators. If all members are replaced step by step, it does not cover a newcomer that shares no subset with the first group for the old slots.

*How to change safely:* two validators with one subset each that change it in different slots are not linked in between. So either both change in the same slot, or each keeps the old subset beside the new one until the other has changed too.

## 3. Messages

**COB-5. Sending.**

1. Every message is signed and goes to everybody who listens to the sender. All get the same message, except for the secret shares in COB-9.
2. A validator writes a message to disk before sending it. After a restart it loads its messages and carries on. It never sends a message that contradicts one on disk.
3. A receiver asks with GET-MESSAGES when it connects, and every 10 seconds while it is waiting for something. It names the lowest slot it has not ratified and the first T for which it is not complete (COB-16). This also confirms everything before.
4. The answer is all stored messages from there on as they were signed, also those of other senders that the receiver names. They are kept until COB-19 lets them go.

*Why:* a message that has reached one working validator must reach the others even if its sender has stopped (paper 2).

**COB-6. Runs.**

1. Every message names its slot and its run. Only messages of the same run are counted together, and "if it has not sent one yet" means in this run.
2. All rules of a run stay active until it ends. A later step does not switch off an earlier one. "It waits for X" means that this step is done as soon as X holds. Everything else goes on meanwhile.
3. A message for a round that the receiver has not reached is stored and counts once it gets there.
4. Messages name an amendment by its digest. A validator that does not have the text asks the sender for it.

## 4. The building blocks

### 4.1 Broadcast of a proposal

**COB-7. Democratic reliable broadcast** (paper 4.2.2, 4.2.4). A proposer sends INIT(M). Every validator, including the proposer, follows these rules:

1. When INIT(M) arrives from the proposer: if the validator **supports** M and has not sent an ECHO yet, it sends ECHO(M).
2. On weak support for ECHO(M): the same as in step 1.
3. On strong support for ECHO(M): it sends READY(M), if it has not sent a READY yet.
4. On weak support for READY(M): the same as in step 3. This applies even if the validator does not support M.
5. On strong support for READY(M): it **accepts** M.

*What holds, proved in Lean:* linked validators accept the same M (`Broadcast.consistency`). In a strongly connected network, if one healthy validator accepts M, every unblocked one does in the end (`Broadcast.reliability`). For a healthy, weakly connected validator, a majority of the honest members of one of its own subsets supported what it accepts (`Broadcast.democracy`).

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
6. It looks at `values` as it is when the coin arrives. If `values` holds both bits, `est` becomes s. If it holds a single bit v, `est` becomes v. If that v equals s, the validator also sends FINISH(v), unless it has already sent a FINISH.
7. It starts round r + 1 with step 1.

*What holds, proved in Lean for any coin whatever:* linked validators never get different results (`Binary.consistency`), and the result is a bit that some unblocked validator put in (`Binary.validity`). The run ends with probability 1 (theorem 24). A coin that somebody can predict costs time, never safety.

### 4.3 The coin

**COB-9. The coin** (paper 4.1 and appendix B). A coin is a random number. Everybody gets the same one, and nobody knows it before an honest validator has asked for it. It is made from the signatures of all **coin keys**. Each validator may get one coin key, once for its ID, and is then its **dealer**. Other validators, the **holders**, keep shares of the secret, so the key works without its dealer.

The life of a coin key has six steps, (a) to (f).

**(a) Dealing.** The dealer draws a secret with a public key p. It shares the secret out in each of its subsets with n ≥ 3t + 1, with new random coefficients for each. Any t + 1 shares are enough to sign. The protocol is AVSS of [Cachin and others (2002)](https://eprint.iacr.org/2002/134) in the form of [Kate and Goldberg (2009)](https://cypherpunks.ca/~iang/pubs/DKG.pdf), figure 1:

1. The dealer chooses a random symmetric polynomial f in two variables, of degree t in each, with the secret as f(0, 0). The commitment C holds every coefficient times the base point, so C(0, 0) is p. Member i gets C and the polynomial f(i, y) in a DEAL.
2. Member i answers only the first DEAL for the same dealer, key and subset. It finds the subset in the dealer's signed view. It goes on only if C is symmetric, that is C(j, l) = C(l, j) for all j and l, the polynomial fits C, and the dealer has paid (COB-20). Then it sends each member m an ECHO with C and the point f(i, m).
3. From each sender a member counts the first ECHO and the first READY, whatever C they name, and it counts them for each symmetric C separately. This holds also if its own DEAL named another C or never came. After ⌈(n + t + 1) / 2⌉ ECHOs with the same C and correct points, or t + 1 such READYs, it computes its polynomial from these points. It sends each member m a READY with C and the point for m, if it has not sent a READY for this sharing yet.
4. After 2t + 1 such READYs, its share is f(i, 0). C also fixes the public share of every member (Appendix A), so all members can check each other's signatures later.

*Why:* if one honest member gets a share, all working ones do, as long as q members work. Of the 2t + 1 READYs, t + 1 come from honest members and so reach everybody. Then every working member sends a READY too. The number 2t + 1 is Cachin's. Figure 1 waits for n − t, which can be more than q. No two C can both get enough ECHOs, because every honest member sends only one. The Cobalt paper names Cachin's scheme and demands that the shares belong to p. Kate and Goldberg's form of it shows that to every member.

**(b) Vouching.** A member that has its share vouches in every slot anew. For its lowest slot k that it has not ratified, it sends ALLOW(d, p) if

1. the subset is one of its **own** essential subsets in its view for slot k, with the same members, t and q,
2. the key is not void (see (c)) and not on the list, and
3. it has never sent ALLOW for another key of d.

*Why:* an unblocked validator must be able to get the signature from its own subset (paper, appendix B). Otherwise two liars could deal to themselves and one honest member, get p added, and then withhold their shares. Vouching ends with the slot, because holders may leave. An old ALLOW could otherwise bring a key onto the list long after most of its holders are gone.

**(c) Adding.** A new coin key is a **pseudo-amendment**: nobody proposes it.

1. On weak support for ALLOW(d, p) of slot k, a validator supports the amendment "add p for d" for slot k. It sends ECHO for it without an INIT.
2. **One key for each ID, once.** As soon as some slot has ratified a key for d, every other key of d is **void** for good, also if d's key is removed later. If p has ever been on the list, p is void for every other dealer. A void key is never supported.
3. Once "add p for d" has become a valid value in some slot (COB-14), it is **pending** until it has been ratified or is void. While anything is pending, the validator supports all pending keys and nothing else.

*Why:* step 3 is the paper's rule against censorship (end of appendix A). Appendix B speaks of one secret for each validator. That it can never be replaced is our addition. So each ID can hold up other changes only once, even if it deals many keys. An honest dealer deals one key, and nobody else can deal that key without its secret, so it never becomes void.

**(d) Which keys count.** For slot k, the coin keys are those of the start block, changed by the coin-key amendments ratified in the slots below k. A validator takes a coin for slot k only after it has ratified all slots below k.

*Why:* linked validators then use the same keys, whatever their clocks say.

**(e) Signing.** Each coin has a tag that names its run and round.

1. When a member takes the coin itself, it signs the tag with its shares. The dealer, which knows the secret, sends the whole signature.
2. The members of the subset check each signed share against the public share of its sender and drop wrong ones. Any t + 1 good ones give the signature of p on the tag. Anybody can check this signature with p alone, and whoever has it passes it on.
3. The coin is the digest of the tag and the signatures of **all** coin keys, in rising order of the bytes of the keys. COB-8 uses its lowest bit.

*Why:* a single safe key is enough to keep the coin secret. If a coin could be made from only some of the keys, two validators could get different coins.

**(f) Retiring.**

1. An amendment that operators approve removes the key. The last key cannot be removed. A removed key never comes back, and its dealer gets no other. A validator that needs a new coin key comes back under a new ID, as after losing its disk (COB-19).
2. The holders keep answering for that slot and the slots below it until a final block lists the amendment. Then they may go. A holder may also have shares of keys that are not on the list. It goes only when final blocks list every slot for which the view of another validator still names it, and when none of these keys is pending.
3. When a dealer changes its view, the old holders keep their shares and keep answering. The dealer can deal the same secret to its new subsets as well.

*What can go wrong:* every run of COB-8 needs a coin, even if all inputs are equal (paper 4.3.2). A key is **dead for a validator** if, going only through unblocked validators, it reaches neither one that listens to the working dealer nor one that has t + 1 unblocked holders in one of its own subsets. Then this validator can decide nothing any more, not even the removal of the key. While the network and the views stay as they are, no key added by (b) and (c) can die (proved: `Coin.keys_answer`). The danger begins when validators leave or change their views. So a key has to be retired before its holders leave.

*Is one key enough?* A stolen secret is no emergency: the coin stays secret as long as one other key is safe. If holders change, the dealer deals the same secret to the new ones.

The signatures are BLS12-381 threshold signatures. A quantum computer could predict such coins and hold decisions up, but not make them wrong. All other signatures are ML-DSA-87.

### 4.4 One of several values

**COB-10. Agreement on a value** (paper 4.4.2). Validators start with several possible values and end with the same one. Each validator keeps:

| Name | Meaning |
| --- | --- |
| valid values | The values that may win. COB-14 delivers them, and more may come during the run. In the end all have the same ones |
| r | The round, starting with 0 |
| `values` | The values still in the race in round r. In round 0 these are the valid values. In later rounds the set starts empty and step 7 fills it |
| question r | One run of COB-8 for each round, which asks: can we stop with round r? 1 means yes |
| rank | The rank of A in round r is the SHA3-384 digest of the 56 bytes of A (amendment digest, then time), followed by the 48 bytes of the coin s of this round. Ranks are compared as big-endian numbers |
| `est` | The value with the lowest rank in `values` |

1. **Vote.** As soon as `values` holds some A, the validator sends ELECT(A, r), once in each round.
2. **Is it clear?** It looks for q members in every subset whose ELECT of this round names something in `values`. Once it has them, it sends FINISH(A, r) if A is the only entry in `values`. Otherwise it sends CONT(`values`, r).
3. **Answer question r.** It puts in 1 on strong support for FINISH(A, r). It puts in 0 if it instead receives a CONT(C, r) from anybody, where C has at least two entries and all of them are in `values`. Before putting in 0 it sends CONT(`values`, r).
4. **If question r is answered with 1,** the validator sends FINISH(A, r) once it has weak support for that message, if it has not sent a FINISH in this round. The result is A, and the run ends, as soon as three things hold:
   - it has strong support for FINISH(A, r),
   - A is one of its valid values, and
   - it has the answers to the questions of all earlier rounds, and each of them was 0.
5. **If question r is answered with 0,** the validator does the following, one after the other:
   - It waits for a CONT(C, r) as in step 3 and sends CONT(`values`, r). It sends it again whenever `values` grows. After a restart it sends a CONT only if its set contains the last one it sent in this round.
   - It waits until some set C, whose entries are all in `values`, has strong support for CONT(C, r).
   - It takes the coin s, computes `est` and sends INIT(`est`, r + 1).
6. **Pass on.** It also sends INIT(A, r + 1) on weak support for that message, or when a value A with a lower rank than `est` joins `values`. It sends each such message once.
7. **Next round.** On strong support for INIT(A, r + 1), it adds A to the `values` of round r + 1 and starts that round with step 1. It may do so before question r is answered. This is safe, because only the first round answered with 1 gives the result (step 4).

*What holds, proved in Lean:* linked validators never get different results (`Value.consistency`), and every result is a valid value (`Value.validity`). The run ends with probability 1 (theorem 30). The expected number of rounds grows with the logarithm of the number of values (paper, appendix C).

## 5. From a proposal to a rule

**COB-11. Amendments.** An amendment changes one thing. It

1. adds, replaces or removes one validator that makes blocks,
2. sets a rule switch or a setting, or
3. adds or removes a coin key.

It also names its slot k and the digest of the amendment ratified for slot k − 1. So the digest of an amendment stands for one change in one place.

The program has a list of all switches and settings with their smallest and largest values. A new name or a wider range comes with a rule switch. A validator does not support an amendment (COB-13), whatever its operator has said, if the name is not on the list in force, the value is out of range, or nothing would change. The list in force is that of the last final block. So a setting that a rule switch brings can be proposed only once the switch has taken effect. All other steps of COB-7 to COB-17 run as usual, also for a change that the validator does not know or support. Nobody can make such a change in any other way, and undoing one takes a new amendment.

*Why:* the paper is about "a set of protocol rules that evolves over time" (paper 2), and changes to the block committee "are executed as amendments through Cobalt" (paper 1). It offers both the slot and the digest of the amendment before (paper 4.4.1). We use both.

**COB-12. Slots.** Amendments are ratified one after another, in **slots** 1, 2, 3 and so on. A validator ratifies slot k only after all slots below k. Any validator can propose. Those that listen to the proposer see the INIT, and others join once they have weak support for ECHO. Every pair of proposer and amendment has its own broadcast run.

**COB-13. Support.** A validator supports a proposal for slot k only if

1. it has ratified an amendment for every slot below k, and the proposal names the last one,
2. its program knows this change (COB-11) and can apply it on top of those earlier amendments, and
3. its operator has said yes to exactly this digest.

Without a decision by the operator, the answer is no. A later yes is possible, and the validator then sends its ECHO. When a slot is ratified, every other yes for it is void. A change that is still wanted is proposed for the next slot, and the operators are asked again. The one exception is an amendment that adds a coin key, where ALLOW decides (COB-9).

*Why:* a yes counts "in the context of the amendments ratified before" (paper 4.4.1). Otherwise an old yes could bring back a change that has been undone.

**COB-14. The time stamp** (paper 4.5.1). Each validator keeps a set P of the proposals (A, k) that it has accepted by COB-7 and that have no time yet. Whenever its clock reaches a multiple T of 15 seconds, it does the following for T:

1. It sends CHECK(P, T), even if P is empty. There is exactly one CHECK for each T, with rising times.
2. If at least q members of every subset have named (A, k) in their CHECK for T, it sends ACCEPT(A, k, T). It may do this for several pairs.
3. On weak support for ACCEPT(A, k, T), it sends the same message, if it has not done so.
4. On strong support for ACCEPT(A, k, T), the pair (A, T) becomes a valid value of slot k. The validator removes all pairs of slot k from P and adds no more of them.

Steps 2 to 4 stay active for a slot until the validator has ratified it, has sent ACCEPT for the ratified amendment and time, **and** a final block lists the amendment. For an amendment that adds a coin key, steps 3 and 4 stay active longer, and its ACCEPTs are kept, until the key has been ratified or is void (COB-9 (c)). *Why:* otherwise a late validator might never learn that the key is pending. It would then support other things than the rest, and one silent liar could stop everything.

*No T is left out, and none is used twice.* T is always the next multiple after the last one on disk. After a pause, a restart or a jump of the clock, the validator sends a CHECK for each T it has skipped, in rising order, with P as it is now. Times that a final block already covers (Z in COB-17) may be left out. If the clock was set back, the validator sends no CHECK until the clock has passed the last T on disk.

*Why:* if the proposer named the time, somebody could hold the proposal back until it had passed. In a strongly connected network, all unblocked validators get the same valid values (proved: `Slots.valid_reaches_all`).

**COB-15. Ratifying.** Each slot has one run of COB-10 on the valid values of COB-14. Its result (A, T) **ratifies** amendment A for this slot, once all slots below are ratified. When A takes effect depends on its kind:

| Kind | Takes effect |
| --- | --- |
| Validator or setting | In the block that lists it (COB-17), so at T + W at the earliest |
| Rule switch | In the first block with a time of T + W + D or later |
| Coin key | From the next slot on (COB-9) |

W and D are fixed at the start:

- **W, for finding out,** is two minutes. It is the paper's τ_adv, "the expected maximum amount of time that DABC should take to ratify some slot" (paper 4.5.1).
- **D, for installing,** is two weeks, and 15 minutes on `postfiat-testnet-1`. In this time operators install a program that knows the new rule. The paper does not have it. Other changes need no new program, so a bad validator can go quickly.

*What holds:* linked validators ratify the same amendments in the same order (proved: `Slots.one_order`). In a strongly connected network, times rise with the slots (`Slots.times_rise`). Two amendments to the same thing are of the same kind and wait equally long, so they take effect in the order of their slots.

**COB-16. Knowing that nothing is missing** (paper 4.5.1). A validator is **complete up to time Z** if it has done the following for every multiple T of 15 seconds with T ≤ Z. In every subset it has found q members that sent a CHECK for T, and for every pair (A, k) in these messages it has ratified an amendment for slot k. It may choose the q members, and so leave out a liar. Times before the first T (COB-21) need no CHECKs. Neither do times up to the Z of the last final block, once it has ratified everything that the blocks list (COB-19).

*What holds:* a healthy, weakly connected validator has then ratified every amendment that it will ever ratify with a time T ≤ Z (proposition 36, `Slots.nothing_missing`; for times that a final block covers, `Blocks.covers` and `Blocks.voter_knows`). In a strongly connected network an unblocked validator does not wait for ever (proposition 35).

**COB-17. Into the blocks.** Every block has its own time X. It also names a time Z, a multiple of 15 seconds, up to which the changes are known.

1. X is later than in the block before. Z is not lower than in the block before, and X − W − D ≤ Z ≤ X − W.
2. The block lists, with their full text and in the order of their slots, all amendments with T ≤ Z that no earlier block lists.
3. A validator votes for the block only if it is complete up to Z and has the same list. A proposer names the latest Z that step 1 allows and up to which it is complete itself.
4. A block applies the changes that take effect in it by COB-15.
5. A change of the block committee, of a block key or of a FastPay setting is then carried out at the next handover that can still take it. The old committee signs up to the handover, and the new one after it. No height belongs to both ([FastPay](fastpay-v2.md), FPAY-23, 24 and 27).

*What holds* in a strongly connected network, if at least one healthy validator of it voted for each block: no block misses a rule switch that is due, because T + W + D ≤ X means T ≤ Z (`Blocks.no_due_change_missed`). The other changes follow from the blocks alone. Two competing blocks can differ in them until one is final. The signature of a new validator never counts for the block that admits it, or for an earlier one (`Replay.not_its_own_admission`). The same holds for one that was removed and comes back (`Replay.not_its_own_return`).

*When blocks stop.* If an accepted proposal stays undecided, or too many CHECKs are missing, Z stands still. Blocks go on until their time X passes Z + W + D. Then nobody may vote. The paper wants this wait, so that no two nodes run "different versions of a protocol" (paper 2). If governance is stuck but no proposal is open, the CHECKs are empty, and Z and the blocks move on.

*Our own part.* The paper asks the protocol on top of Cobalt to agree on a time first, such as the close time of a ledger (paper 2). The field Z is how we do it.

**COB-18. A program that does not know the change.** If an amendment takes effect that a validator's program cannot apply, the validator stops voting on blocks and reports it. It continues once the program is updated.

**COB-19. Catching up.**

1. **After a pause,** a validator whose disk is intact loads its messages, asks for what it has missed (COB-5), sends the CHECKs it has skipped (COB-14), and continues.
2. **What to keep for ever:** the **proof** of each slot. It consists of the signed messages that made the validator ratify (A, T): ACCEPT(A, k, T), the FINISH messages of the questions 0 to r, and FINISH((A, T), r), where r is the round that decided. In a strongly connected network, every healthy validator that ratifies and keeps working also signs all these messages itself in the end.
3. **A new or slow validator** reads the blocks and asks those it listens to for the proofs. It checks them with the rules and its **own** view, as if they were late messages, and so ratifies slot after slot. On the way it sends the ACCEPT and FINISH messages that the rules ask for, even for slots that a final block already lists. So later newcomers can get the proofs from it too. The signatures of the blocks are not enough. If it ratifies an amendment with T ≤ Z that the blocks do not list, or the blocks list one that it cannot ratify, it does not vote and reports it. Its first CHECK is for the first T after the last final Z.
4. **What can go.** The other messages of slot k once a final block lists its amendment, except the ACCEPTs for coin keys that COB-14 keeps, and the CHECKs for T once a final block names a Z ≥ T.
5. **Replay.** Whoever replays the blocks from the start gets the same validators, rules and settings at every height.
6. **After losing its disk,** a validator must not continue under its old ID, because it might contradict itself. It comes back with a new Cobalt key and so with a new ID, which others add to their views.

*Why:* Cobalt decides who makes the blocks, so its own safety must not rest on them (paper 1).

**COB-20. Floods.**

1. A validator listens only to those on its trusted list. A proposal that no operator has approved leads to no message from anybody else.
2. From each sender it counts only as many messages as Appendix A allows, and drops the others.
3. A member takes part in dealing a coin key only if the dealer is on its own trusted list and has paid. For each subset it deals to, the dealer first sends an ordinary PFT payment. The memo names the deal. The receiver and the amount do not matter, because only the memo and the burned fee count. The fee contains, on top of the payment's own cost, F for every started 512 bytes of each of the n DEAL messages, counted with the signature but without the 4 bytes of the length. Members take part once the payment is in a final block. F is a setting (COB-11) and starts at the chain's ordinary price for 512 bytes.
4. Each message costs its sender points, which fade within seconds. Too many of them end the connection. No message may be larger than 64 MB.

*Why:* the paper lets nodes charge "a modest fee" (paper 2) and operators drop a spammer (paper 4.2.2).

## 6. What it guarantees

One order and full knowledge are in COB-15 and COB-16. Besides them (paper 2, 4.4.1):

| Property | Holds when | Proof |
| --- | --- | --- |
| **Agreement.** If one healthy validator ratifies A with a time, all unblocked ones do in the end, with the same time | the network is strongly connected | Lean, if runs of COB-10 end: `Slots.agreement` |
| **Democracy.** A majority of the honest members of one of your subsets supported A, in view of all changes before it | you are healthy and weakly connected | Lean: `Slots.democracy` |
| **Progress.** If all correct validators support some open amendment, some new amendment will be ratified | the network is strongly connected | Paper, theorem 37 |

## 7. Start

**COB-21. Start.** A block at height C starts Cobalt. The governance in force until then decides on it.

1. The block holds the first trust view of every validator, the first list of coin keys, W, D and F. The shares of these coin keys have been dealt and checked beforehand.
2. The first slot is 1. In its place for the amendment before stands the digest of block C. The first T is the first multiple of 15 seconds after X_C, the time of block C. Block C names as Z the last multiple of 15 seconds that is not later than X_C − W.
3. The six validators of `postfiat-testnet-1` start with one subset of all six, with t = 1 and q = 5.
4. From C on, validators, rules and settings change only through COB-17. The key that decided before has no effect any more.

## 8. Worked examples

**A change of a price.** Six validators, one shared subset, t = 1, q = 5. Validator 1 proposes A for slot 7 at 12:00:03. All but validator 6 support it.

| Time | What happens |
| --- | --- |
| 12:00:03 | INIT(A). Validators 1 to 5 send ECHO |
| 12:00:04 | Everybody has five ECHO, which is strong support. All six send READY, also validator 6. Everybody has strong support and accepts |
| 12:00:15 | All send CHECK({(A, 7)}, 12:00:15). After five of them each sends ACCEPT(A, 7, 12:00:15). After five of these, (A, 12:00:15) is the valid value |
| 12:00:16 | ELECT, then FINISH(A). The yes-or-no run ends with 1. A is ratified for slot 7 |
| 12:02:15 | W is two minutes. From now on a block may name Z = 12:00:15. The first one that does lists A, and A takes effect in it. If A were a rule switch, it would take effect from 12:17:15 on, because D is 15 minutes |

**The start.** Block C has the time 12:00:07. Two minutes earlier is 11:58:07, so it names Z = 11:58:00. The first T is 12:00:15. A block at 12:00:10 needs a Z from 11:58:00 to 11:58:10 and names 11:58:00 again. No amendment can have such an early time. From 12:02:15 on, a block can name Z = 12:00:15.

**Two good proposals.** A and B are both proposed for slot 7, and all support both. Some send ELECT(A), others ELECT(B), so all send CONT({A, B}), and question 0 ends with 0. All take the coin, rank both values and enter round 1 with the one that ranks lower, say B. B is ratified for slot 7. A can be proposed again for slot 8, and the operators are asked again.

**A coin of the six.** Validator 1 deals a key with t = 1. Its polynomial is a line, and validator i holds the point at i. For a coin, validators 2 and 5 sign the tag with their shares. From these two signatures anybody in the subset computes σ = (5σ₂ − 2σ₅) / 3, the signature of the key. If validator 1 is gone, nothing changes. The key is dead only if at most one other member is left as well.

**Different views.** Take the 102 validators of part 1. Validators 1 to 51 trust 1 to 101, the others trust 2 to 102. With Cobalt, all of them can name the 100 common ones as an essential subset, with t = 33 and q = 67. These numbers are sound: 33 < 2 × 67 − 100 and 66 < 67. So any two of the 102 are linked as long as at most 33 of the 100 lie. In XRP's case each half holds on to its own ledger. Here nobody has to switch: everybody may support both proposals, both become valid values, and COB-10 picks one for all.

## 9. Rule, paper, reference, code, test, proof

What the paper leaves open, and the numbers, are taken from large running chains. We know of none that runs Cobalt itself. `R/` stands for `src/xrpld/` in [rippled](https://github.com/XRPLF/rippled) at `11de3ab`, `X/` for its `include/xrpl/`, `L/` for `src/` in [stellar-core](https://github.com/stellar/stellar-core) at `3c9814a`, and Sui is `mainnet-v1.49.2`. Ours is under `crates/` at `d49f5f1b0`, `C/` stands for `consensus_cobalt/src/`. All of it was read, not run.

"Base" means a function the new one is written from. Today's participant (`node/src/cobalt_shadow.rs`, `create_protocol_contribution`) is no base, because it signs all its messages at once. Every rule still needs a test on six validators.

The Lean theorems are in [`formal/lean/cobalt-v2`](https://github.com/postfiatorg/postfiatl1v2/tree/main/formal/lean/cobalt-v2) and build without `sorry`.

<!-- cobalt-rules v2 begin -->
| Rule | Paper | Reference | Ours | Test | Lean |
| --- | --- | --- | --- | --- | --- |
| COB-1 view | 2 | `R/app/misc/detail/ValidatorList.cpp` · `applyLists` (published lists), `updateTrusted` | Base: `C/trust_graph_governance.rs` · `build_trust_view` | `C/tests.rs` · `builds_nonuniform_trust_graph_and_linkage_report` | model: `Net` |
| COB-2 numbers | 2, (1) to (3) | `L/scp/QuorumSetUtils.cpp` · `checkSanity`. `R/app/misc/detail/ValidatorList.cpp` · `calculateQuorum` | `C/trust_graph_governance.rs` · `validate_essential_subset` | `C/tests.rs` · `validates_essential_subset_math_from_cobalt_paper` | `quorums_share_honest` |
| COB-3 support | 4, lemmas 1, 2 | `L/scp/LocalNode.cpp` · `isQuorum`, `isVBlocking` | `C/trust_graph_governance.rs` · `has_strong_support`, `has_weak_support` | `C/tests.rs` · `evaluates_strong_and_weak_support_against_local_view`, `linked_views_cannot_have_disjoint_strong_support_outside_fault_bound` | `linked_no_contradiction`, `Run.strong_gives_weak` |
| COB-4 which view | left open | One view for each round: `R/app/misc/NetworkOPs.cpp` · `beginConsensus`. Check of links: `L/herder/QuorumIntersectionCheckerImpl.cpp` | Base: `C/trust_graph_governance.rs` · `analyze_trust_graph` | as COB-1 | `Changing.one_order`, `times_rise`, `nothing_missing`, `no_due_change_missed`, `same_rules`, `meets_of_overlap`, `two_of_six` |
| COB-5 sending | 2 | State on disk: `L/herder/HerderImpl.cpp` · `persistSCPState`, `restoreSCPState`. Asking again: `getMoreSCPState`. 10 seconds: `L/herder/Herder.cpp` · `OUT_OF_SYNC_RECOVERY_TIMER` | To build | none | assumed: messages arrive |
| COB-6 runs | 4.2.2, 4.3.2 | `L/overlay/ItemFetcher.cpp` | Base: message types in `C/core_types.rs` | none | in the model |
| COB-7 broadcast | 4.2, theorems 8, 10 | `L/scp/Slot.cpp` · `federatedAccept`, `federatedRatify` (a similar vote) | Base: `C/rbc_abba_mvba.rs` · `evaluate_rbc_echo_support_signed`, `rbc_ready_allowed_from_echo`, `rbc_accept_allowed_from_ready` | `C/tests.rs` · `evaluates_rbc_echo_and_ready_support_against_local_view` | `Broadcast.consistency`, `reliability`, `democracy`, `validity`, `censorship_resilience` |
| COB-8 yes or no | 4.3, theorem 24 | none | Base: `C/rbc_abba_mvba.rs` · `evaluate_abba_aux_support_signed` | `C/tests.rs` · `evaluates_abba_support_and_finish_consistency_against_local_view` | `Binary.consistency`, `validity`, `finish_same`. The end: by the paper |
| COB-9 coin | 4.1, appendix B, end of appendix A. Cachin and others, 3.2. Kate and Goldberg, figure 1 | Threshold signatures: Sui `crates/sui-core/src/epoch/randomness.rs` · `generate_randomness` | To build. `abba_common_coin` refuses live use | none | `Coin.same_coin`, `coin_agrees`, `rank_coin_agrees`, `gets_signature`, `keys_answer`, `unblocked_gets_coin`, `Slots.key_vouched`, `same_below`. The sharing is assumed |
| COB-10 value | 4.4.2, theorem 30 | none | To build. Replaces `build_mvba_valid_input_set` | none | `Value.consistency`, `validity`, `finish_same`. The end: by the paper |
| COB-11 amendments | 1, 2 | One validator at a time: `X/protocol` · `ttUNL_MODIFY`. List of names: `X/protocol/detail/features.macro` | Base: `types/src/shielded_bridge_governance.rs` · `GovernanceState` | none | none |
| COB-12 slots | 4.4.1 | none | Base: `C/dabc_registry.rs` · `ratify_dabc_amendment` | `C/tests.rs` · `ratifies_dabc_amendments_as_linear_parent_hash_chain` | `Slots.one_order` |
| COB-13 support | 4.2.4, 4.5.1 | `R/app/misc/detail/AmendmentTable.cpp` · `AmendmentVote`, `persistVote` | To build | none | `Slots.ratified_context`, `no_replay`, `supported_with_yes`, `democracy`, `operators_decide` |
| COB-14 time stamp | 4.5.1, proposition 31 | none | Base: `C/dabc_registry.rs` · `build_dabc_full_knowledge_check` | none | `Slots.valid_reaches_all`, `valid_finite` |
| COB-15 ratifying | 4.5.1, theorem 37 | W: `X/consensus/ConsensusParms.h` · `ledgerAbandonConsensus`. First record, then wait: `src/libxrpl/tx/transactors/system/Change.cpp` · `tfGotMajority`. D: `X/protocol/SystemParameters.h` · `kDefaultAmendmentMajorityTime`. At least 15 minutes: `R/core/detail/Config.cpp` | To build | none | `Slots.agreement`, `times_rise`, `Blocks.effect_in_order` |
| COB-16 complete | 4.5, lemma 33, propositions 35, 36 | none | To build. Base: `C/dabc_registry.rs` · `build_dabc_full_knowledge_checkpoint_signed` | none | `Slots.nothing_missing`, `Blocks.covers` |
| COB-17 blocks | 2, last paragraph on full knowledge | A change is written into the ledger: `X/protocol` · `ttAMENDMENT` | To build. Block time: `node/src/block_clock.rs` | none | `Blocks.no_due_change_missed`, `same_rules` (rule switches), `one_per_slot`, `slots_rise`, `voter_knows`, `not_before_wait`, `Replay.not_its_own_admission`, `not_its_own_return` |
| COB-18 unknown change | left open | `R/app/misc/NetworkOPs.cpp` · `setAmendmentBlocked` | To build | none | none |
| COB-19 catching up | 2 (messages arrive) | `L/herder/HerderImpl.cpp` · `getMoreSCPState`, `sendSCPStateToPeer` | Base: `node/src/cobalt_shadow.rs` · `catch_up_signed_history` | `node/src/cobalt_shadow_tests.rs` · `signed_history_catch_up_refuses_gap_then_converges` | `Slots.proof_agrees`, `proof_suffices`, `Coin.ratifier_signs`, `Replay.went_along`, `replay_right`, `replay_right_voted` |
| COB-20 floods | 2, 4.2.2, appendix B | Points: `R/overlay/detail/PeerImp.cpp` · `charge`. `X/resource/Tuning.h` · `kDropThreshold`. 64 MB: `R/overlay/Message.h` · `kMaximumMessageSize` | To build | none | CONT sets: `Floods.honest_conts_fit`, `honest_all_count`, `restart_fits` |
| COB-21 start | appendix B, "decent initial setup" | none | To build | none | `Blocks.can_go_on`, `start_leaves_time` |
<!-- cobalt-rules v2 end -->

All rules together, with six validators and one liar: `Example.all_ratify`, `all_may_vote`, `liar_fails`. Not getting stuck, and the comparison with XRP: [`formal/lean/cobalt-not-stuck`](https://github.com/postfiatorg/postfiatl1v2/tree/main/formal/lean/cobalt-not-stuck), `Example9`.

## 10. Limits

- **Safety rests on the views.** Validators that share no sound subset, or only ones with more than t liars, can decide differently. COB-4 only shows the links.
- **Changing views needs care.** The proofs cover it only under the two conditions of COB-4, which nobody can enforce. That decisions also come to an end during a change is not proved.
- **A dead coin key is rare but final.** It can only come about when validators leave or change their views before the key is retired. A dealer can sign alone or deal again. If neither helps, operators have to agree on a new start block. The paper has no other way.
- **The secret sharing** is proved by its authors only against attackers who choose at the start which members to control.
- **Blocks can stop** (COB-17), also when so many validators are silent that some subset has fewer than q left.
- **Several validators in one hand count as several.** One operator runs all six of `postfiat-testnet-1` today. Cobalt protects against that operator only once others run validators and views name them.
- **A liar stays in the block committee** for at least W and until the next handover of FastPay.
- **Cobalt cannot replace a block committee that has stopped.** A new committee starts at a handover, and that needs a block signed by the old one. The paper's appendix A solves this: Cobalt also checks the blocks and can switch to a new committee alone. It is an addition to the protocol and not included here. So the safety of blocks, and restarting them, rest on the block consensus.
- **A clock that jumps far ahead silences its validator** until the time it has reached, because it never sends two CHECKs for one T (COB-14). If that is too long, it comes back under a new ID.
- **To be measured:** the point values of COB-20, and whether 15 seconds and two minutes suit validators in different places.

## Appendix A. Formats

**How bytes are written.** As in [FastPay, Appendix A](fastpay-v2.md#appendix-a-formats): fixed widths, big-endian, lists with their length first, no optional fields, nothing left over. Lists have their length in a u16 here, and names in a u8. The digest of an object is `SHA3-384(tag || 00 || bytes)`. A signature covers `tag || 00 || bytes`, with ML-DSA-87 and the context `postfiat.cobalt.v2`. **Chain** is the chain ID with its length (1 + at most 64), the genesis hash (48) and the protocol version (u32). The ID of a validator is the SHA3-256 digest of its Cobalt public key, which it sends on request (types 26 and 27). The key with which it signs blocks is a separate one. Times are u64, in milliseconds.

**On the wire** a message is its length (u32), its bytes as below, and the signature (4,627). The length counts the bytes and the signature, but not its own 4 bytes. A view is its bytes and the signature.

**View** `postfiat.cobalt.view.v2`: Chain. Owner (32). Number of the view (u64). First slot it counts for (u64). Subsets: count (u16, at least 1), then for each the number of members (u16), t (u16), q (u16) and the member IDs in rising order. All subsets together may list at most 1,000 members, where a validator counts once for each subset it is in.

**Digest of a subset** `postfiat.cobalt.subset.v2`: Chain, then the subset as in the view.

**Amendment** `postfiat.cobalt.amendment.v2`: Chain. Slot (u64). Digest of the amendment before (48). Kind (u8). Content. The kind and the length of the name fix the length of the content.

| Kind | Content |
| --- | --- |
| 1 one validator | u8: 1 add, 2 replace the block key, 3 remove. ID (32). Public key for blocks (2,592), zeros for a removal |
| 2 rule switch | Length of the name (u8), name in ASCII, u8: 0 off, 1 on |
| 3 setting | Length of the name (u8), name in ASCII, value (u64) |
| 4 coin key | u8: 1 add, 2 remove. Dealer (32), public key (96) |

**Message** `postfiat.cobalt.message.v2`: Chain. Sender (32). Slot (u64). Type (u8). Fields by type. A value is an amendment digest (48) and a time (u64). A run of COB-8 inside a slot is named by the round of COB-10 (u32).

| Type | Rule | Fields |
| --- | --- | --- |
| 1 INIT | COB-7 | The amendment. The sender is the proposer |
| 2 ECHO, 3 READY | COB-7 | Proposer (32), zeros for a coin key by COB-9. Amendment digest (48) |
| 4 CHECK | COB-14 | Time (u64). Pairs: count (u16), then slot (u64) and amendment digest (48) each, rising, no pair twice |
| 5 ACCEPT | COB-14 | Amendment digest (48). Time (u64) |
| 6 INIT, 7 ELECT, 8 FINISH | COB-10 | Round (u32). Value (56) |
| 9 CONT | COB-10 | Round (u32). Values: count (u16), then 56 each, rising |
| 10 INIT, 11 AUX, 12 FINISH | COB-8 | Round of COB-10 (u32). Round (u32). Bit (u8) |
| 13 CONF | COB-8 | Round of COB-10 (u32). Round (u32). Set (u8: 1 for {0}, 2 for {1}, 3 for both) |
| 14 ALLOW | COB-9 | Dealer (32). Public key (96) |
| 15 SHARE | COB-9 | Tag of the coin (48). Dealer (32). Public key (96). Digest of the subset (48). Place of the member (u16). Share of the signature (48) |
| 16 COIN | COB-9 | Tag of the coin (48). Public key (96). Signature (48) |
| 17 DEAL | COB-9 | Digest of the subset (48). C: k × k points (96 each) with k = t + 1, row by row, where C(0, 0) is the public key. f(i, y): k numbers (32 each) |
| 18 DEAL-ECHO, 19 DEAL-READY | COB-9 | Dealer (32). Digest of the subset (48). C as in type 17. The point f(i, m) (32) |
| 20 GET-VIEW | COB-4 | Owner (32) |
| 21 VIEW | COB-4 | The view with its signature |
| 22 GET-AMENDMENT | COB-6 | Amendment digest (48) |
| 23 AMENDMENT | COB-6 | The amendment |
| 24 GET-MESSAGES | COB-5, COB-19 | First slot (u64). First time T (u64). Senders: count (u16), then 32 each, rising |
| 25 DONT-HAVE | COB-5 | Type of the request (u8) and its fields |
| 26 GET-KEY | COB-5 | ID of a validator (32) |
| 27 KEY | COB-5 | Cobalt public key (2,592). The receiver compares its digest with the ID |

Types 4 and 17 to 27 have slot 0. The answer to type 24 is the stored messages of types 1 to 16 as they were signed: those from the first slot on (for old slots the proofs of COB-19), the ACCEPTs for coin keys of any slot that are still kept (COB-14), and the CHECKs from T on. Each is sent on its own, framed like any other message. There is no end mark: a receiver that still misses something asks again after 10 seconds (COB-5). Types 17 to 19 carry secrets. Only their own sender sends them, to one member each, over an encrypted connection. C holds the coefficients of f times the base point of the group G2 of BLS12-381. Keys are points in G2, signatures points in G1. A receiver refuses a point that is not in the group of prime order, and a public key that is the neutral element.

**Sharing.** The place i of a member is its position by rising ID, starting with 1. Place 0 is the secret and is refused. With n < 3t + 1 nothing is dealt. A validator that has only such subsets has no coin key and vouches for none. It still uses the finished coins of others.

**Curve.** Points are compressed, numbers big-endian. The 48 bytes of the coin's tag are hashed to G1 with the domain tag `BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_NUL_`. A signed share is that point times f(i, 0). The polynomial a(y) of member i, with coefficients a_l, fits C if a_l × G = Σ_j i^j × C(j, l) for every l. A point α from member m is correct for member i if α × G = Σ_j Σ_l m^j × i^l × C(j, l). The public share of member i is Σ_j i^j × C(j, 0). Here G is the base point of G2, and j and l run from 0 to t.

**The block** gets one new field, Z (u64), and the list of amendments: count (u16), then the amendments one after the other. **Block C** (COB-21) has instead: the views, count (u16), then each with its signature, by rising owner; the coin keys, count (u16), then dealer (32) and public key (96) each, by rising key; W (u64), D (u64) and F (u64); and Z.

The memo of a dealer's payment is the digest, with `postfiat.cobalt.deal.v2`, of Chain, dealer (32), public key (96) and digest of the subset (48). It stands in the data field of the memo. Type and format stay empty.

**How often (COB-20).** From each sender the receiver counts one ECHO and one READY in each broadcast run, and one ACCEPT for each amendment and time. In each round it counts one of types 7, 8, 11 and 13, and one of types 6 and 10 for each value. Of type 9 it counts a set only if, compared with every set already counted from this sender in this round, one contains the other. It drops the rest. The sets of an honest sender always fit, in whatever order they arrive. There is one of type 12 for each run of COB-8, one CHECK for each T, one of type 14 for each slot and dealer, one of type 15 for each coin, dealer, key and subset, one of type 16 for each coin and key, and the first of each of types 17 to 19 for each dealer, key and subset, whatever C it names. So there are never more different C than members.

FINISH of type 12 is sent once in a run, with round 0. The tag of a coin is the digest, with `postfiat.cobalt.coin.v2`, of Chain, slot (u64), round of COB-10 (u32), and round of COB-8 (u32), or 4,294,967,295 for the coin of COB-10 itself.

**The coin** is the digest `postfiat.cobalt.coin-value.v2` of the tag (48), the number of keys (u16) and their signatures (48 each) in the order of the keys. COB-8 uses the lowest bit of its last byte.

The sizes of the messages are on the [page with the checks](cobalt-v2-history.md#programs-that-check-the-numbers).
