# The Post Fiat Validator Transition Plan

> **Status:** Draft blog post, private. Not published. Four decisions are settled (29 November). Seven smaller ones are still open at the end.

*Draft of 29 November 2026. Written for the people who run validators on the current Post Fiat test network.*

Post Fiat is moving to a new chain, `postfiatl1v2`. The people who validated the old network built its record, and they come first. This post says what they are owed, how they move, and how the validator list moves with them.

## The short version

1. **Back pay.** Every existing validator operator gets a **$20 Task Node credit for every month they validated**. It is paid for the whole history of the network, back to its start on 6 February 2026.
2. **A choice.** Take the back pay as Task Node credit, or convert all of it into a NAVCoin holding that is locked for one year.
3. **First seats.** The first outside seats on the new chain go to existing validators, in the order of their current scores. Nobody new is admitted ahead of them.
4. **Same scoring.** The score formula you already know carries over unchanged. The validator list stops being a file the Foundation signs. It becomes a record on the chain that the validators themselves approve.
5. **Rewards continue.** Finance Hub access and the $20 monthly credit keep running through the move, as long as you take the steps below.

## Where things stand

**The old network** (`postfiatd`, the XRP-derived test network):

- 65 validators report to the public history service today. 25 are on the trusted validator list (the UNL).
- Every week a scoring round ranks every validator and publishes a new signed list. Round 33 ran on 24 November. 60 of 65 validators passed the minimum score.
- This network started on 6 February 2026, when the test network was reset with fresh validators. Daily records for every validator go back to that day. Weekly scoring rounds go back to May 2026.

**The new chain** (`postfiatl1v2`):

- Six validators run it. The Foundation runs all six.
- It carries the things the old network could not: post-quantum signatures, private payments, NAVCoins backed by real reserves, USDC deposits.
- The validator software has a signed release (`v0.5.0-devnet2`), a one-command upgrade, a status screen, and a guide at [postfiat.org/validators](https://postfiat.org/validators/).
- Outside validators cannot vote on it yet. This plan is how that changes.

## What you are owed: back pay

**The rule.** One $20 Task Node credit for each month you ran a validator on the old network. It is paid per operator, not per validator. A person who runs six validators is paid for one.

**How far back.** All the way to the start of this network, 6 February 2026.

**What counts as a month.** Two records cover the history, so there are two tests:

- **February to April 2026.** There were no scoring rounds yet. The public history service kept a daily record of each validator. A month counts when your validator was online and validating on at least half of its days.
- **May 2026 onward.** A month counts when your validator passed the weekly scoring round (score of 40 or more) in at least half of that month's rounds. That is the same bar the validator list uses.

**Who is one operator.** One Task Node account is one operator. Validators that share a verified domain are one operator. A validator key can be claimed by one account only.

**What the record shows.** I read every daily record from February and all 27 published scoring rounds:

| | Per validator key | Per operator |
| --- | --- | --- |
| Validators or operators that qualify | 77 | 64 |
| Months that qualify, February to November 2026 | 434 | 370 |
| Back pay at $20 a month | $8,680 | **$7,400** |

The per-operator column is the one that is paid. It leaves out the Foundation's three validators. It groups validators by their verified domain: two domains host six validators each.

Two limits on that number:

- 20 validators have no domain. Each is counted as its own operator. If some share an owner, the real figure is lower.
- For February to April, the history service only lists validators it still knows today. One that ran then and left before May is missing. Its operator can still claim by signing with the old key.

**Before February 2026.** An earlier test network ran from at least August 2025. It was replaced in the reset. Its published list held five validators, and I found no public record of who else ran one. Those months are not in the table. See the open decisions.

**How you claim it.**

```mermaid
flowchart LR
    A["Connect your old validator key<br/>to your Task Node account"] --> B["Task Node reads the public<br/>scoring record for that key"]
    B --> C["Your statement:<br/>months validated x $20"]
    C --> D{"Your choice,<br/>once, all or nothing"}
    D -->|"Spend it"| E["Task Node credit<br/>usable right away"]
    D -->|"Lock it"| F["NAVCoin of the same dollar value<br/>locked for one year<br/>on the new chain"]
```

Task Node can already tie an old validator key to an account. A month is never paid twice: each credit is keyed to one validator and one month, so a month that was already paid as a monthly reward is skipped.

## The one-year NAVCoin option

You can turn all of your back pay into a NAVCoin holding instead of Task Node credit.

**Why you might.** Task Node credit can only be spent on Task Node. A NAVCoin is an asset on the new chain that tracks a proven pool of reserves. After the lock ends it is yours to hold, swap or redeem.

**How the lock works.**

```mermaid
flowchart TB
    A["You choose the lock<br/>and give your new-chain address"] --> B["Foundation buys NAVCoin<br/>at the proven price<br/>for your full dollar amount"]
    B --> C["NAVCoin goes into an escrow<br/>on the new chain"]
    C --> D["Escrow names you as the receiver.<br/>The Foundation cannot take it back."]
    D --> E["One year later:<br/>you release it to your own account"]
    C -.-> F["Anyone can read the escrow<br/>on the chain at any time"]
```

- **It is all or nothing, and you choose once.** No partial conversions.
- **The Foundation funds it.** It buys the NAVCoin at its proven net asset value on the day of conversion.
- **It sits in an on-chain escrow in your name.** Only you can receive it. The Foundation cannot cancel it.
- **It counts toward NAVCoin value locked** from the first day, and it is visible to everyone.

**The rules of the lock.**

- The Foundation pays for it with real dollars. It adds USDC to the NAVCoin's reserves and receives new NAVCoin at the proven price. Task Node credit costs the Foundation service. The lock costs it cash.
- The escrow names you as the receiver. It has no cancel date, and the chain refuses to cancel an escrow without one. Only you can release it, and only after the year.
- During the year the holding moves in value with the NAVCoin. It cannot be sent, swapped or redeemed.
- There is no early exit. If you lose your key, the holding is lost.
- If the NAVCoin is closed down during the year, the lock opens so you can redeem.

**What has to be built.** The chain already has the escrow, and it already works the way the lock needs: one party funds it, the receiver releases it, and it cannot be cancelled. One thing is missing, and it is bigger than I first wrote: **the chain has no clock.**

- Blocks on the new chain carry no time. The escrow can only wait for a block number.
- The chain only makes a block when there is activity. It made about 1,000 blocks in the last three months. A block number cannot stand for "one year".
- So each block needs a time stamp. The validator proposing the block sets it. The others accept it only if it is later than the block before and within 30 seconds of their own clocks.
- Then the escrow gets one new rule: "cannot be released before this date".

This work now sits in the fees milestone ([Pillar 7](07-navcoin-fees.md#4-navcoin-lock-and-chain-clock)). The fee work needs the same clock: it counts a year as a fixed number of blocks, which on this chain would make a seven-day notice last longer than a century.

## How the validator list moves

### What changes

On the old network, each node trusts a list. The Foundation scores every validator each week, with help from an AI model, signs a new list, and publishes it.

On the new chain there is no list file. The validator set is a record on the chain itself. A change to it only takes effect when the current validators sign it. The rule is: **the old set approves the new set.** No Foundation key can edit it.

### What carries over

```mermaid
flowchart LR
    subgraph OLD["Old network"]
        O1["Your validator key"]
        O2["Your weekly score<br/>and rank"]
        O3["Score formula"]
        O4["AI model reads evidence"]
        O5["Uptime measured from<br/>old-network agreement"]
        O6["List signed by the Foundation"]
    end
    subgraph NEW["New chain"]
        N1["A new post-quantum key,<br/>tied to the old one by a receipt<br/>signed with both"]
        N2["Your place in the queue<br/>for a seat"]
        N3["The same formula, unchanged"]
        N4["AI model flags suspect identities only.<br/>It scores nobody."]
        N5["Uptime measured from<br/>your votes on the new chain"]
        N6["Set approved by the<br/>current validators, on chain"]
    end
    O1 --> N1
    O2 --> N2
    O3 --> N3
    O4 --> N4
    O5 --> N5
    O6 --> N6
```

- **Your identity.** You make a new key for the new chain. You sign one short receipt with both your old key and your new key. That proves the same operator holds both. Nobody can claim your record.
- **Your rank.** Your final score in one named scoring round on the old network sets your place in the queue.
- **The formula.** Unchanged: consensus 50, reliability 20, software 10, diversity 10, identity 10, with a minimum score of 40. Anyone can recompute it on an ordinary computer.
- **The AI model.** On the old network the model produces the five part-scores. On the new chain it has one narrower job: reading an operator's identity evidence and flagging one that looks fabricated. A flag never removes anyone. It sends that operator through stricter checks.
- **Uptime.** Once you hold a seat, your consensus and reliability scores come from your recorded votes on the new chain.

### The steps

```mermaid
flowchart TB
    S1["STEP 1 · Announce<br/>Back pay claims open"] --> S2["STEP 2 · Follow<br/>Install the new software as a non-voting node.<br/>Make your new key. Sign your receipt."]
    S2 --> S3["STEP 3 · Transition round<br/>One named weekly scoring round is frozen.<br/>It sets the queue."]
    S3 --> S4["STEP 4 · Seats, in small batches<br/>Top of the queue first.<br/>Current validators approve each batch."]
    S4 --> S5["STEP 5 · Foundation steps down<br/>from six seats to two"]
    S5 --> S6["STEP 6 · Weekly rounds on the new chain<br/>Scores come from new-chain votes.<br/>The waiting list fills open seats."]
    S6 --> S7["STEP 7 · Old network retires<br/>Final list published. Guide archived."]
```

**STEP 1. Announce.** This post goes out. Back pay claims open on Task Node.

**STEP 2. Follow.** You install `postfiat-node` next to your old validator and run it as a follower. It copies the chain and checks every block, but does not vote. You make your new key, sign your receipt, and connect the node to your Task Node account. Your old validator keeps running.

**STEP 3. The transition round.** One weekly scoring round on the old network is named in advance and frozen. To be in the queue you need three things:

- a score of 40 or more in that round;
- a valid receipt;
- a follower node that is in step with the chain.

The queue is ordered by score. No more than two seats go to validators that share an owner, a host account or a key holder.

**STEP 4. Seats, in small batches.** First a rehearsal: the Foundation adds one extra validator of its own to the live chain and removes it again. Then validators are added a few at a time, from the top of the queue. Each batch is one change to the on-chain set, signed by the validators already seated. The next batch waits until every new validator in the last one is voting on at least 95% of blocks.

**STEP 5. The Foundation steps down.** Once ten outside validators are seated and voting, the Foundation removes four of its six.

| Stage | Foundation seats | Outside seats | Total | Votes needed to finalize a block |
| --- | --- | --- | --- | --- |
| Today | 6 | 0 | 6 | 5 |
| After batch 1 | 6 | 3 | 9 | 7 |
| After batch 2 | 6 | 6 | 12 | 9 |
| After batch 3 | 6 | 10 | 16 | 11 |
| Foundation steps down | 2 | 10 | 12 | 9 |
| Later batches | 2 | up to the seat limit | | two thirds, plus one |

Until the step-down, outside validators cannot finalize a block without the Foundation. After it, the Foundation cannot finalize or block one alone.

**STEP 6. Weekly rounds on the new chain.** The weekly round now runs against the new chain. Validators who passed the transition round but have no seat yet form the waiting list. A challenger takes a seat only by beating the weakest seated validator by three points or more, the same rule as today. Every change is signed by the seated validators.

**STEP 7. The old network retires.** A final validator list is published. The old setup guide is archived. Monthly credit on the old network ends, and credit on the new chain is the only one.

### Why small batches

A validator that is offline when its turn to propose comes slows the chain down. Adding twenty new validators at once would bet the chain on all twenty being ready. Running as a follower first, then joining three or four at a time, means a problem shows up while it is still small.

## Why this chain, and not a fresh one

The design written in August had the new validators start a fresh chain together. This plan keeps the chain that runs today and hands its seats over. That is the safer choice.

**What a fresh chain would cost.** Everything of value is tied to this chain by name and by its validator keys:

- the NAVCoins and the proofs of their reserves;
- USDC deposits, and the contracts on Arbitrum and Solana that release them;
- the Uniswap pool that prices against the chain's proven value.

A fresh chain would mean moving each of these, with real money in them, and every holder trusting the move.

**What keeping this chain costs.**

- **The Foundation started it alone.** Outside validators do not sign the first block. They get control by receiving seats, and it is complete when the Foundation drops to two of twelve. Until then the Foundation can block any change.
- **The chain keeps its name,** `postfiat-wan-devnet-2`. The name is part of every signature, so it cannot be changed without a restart.
- **New validators copy the existing history** instead of starting from zero. The tool that gives them a short, checked copy is not finished.
- **Adding a seat to the live chain has not been done yet.** The rule exists and is tested in code. The rehearsal in STEP 4 proves it on the real chain first.

None of these is a reason to restart.

## Rewards during and after the move

| Where you are | $20 monthly credit | Finance Hub and research keys |
| --- | --- | --- |
| Old validator, not started | Old-network rule, until STEP 7 | Yes, until STEP 7 |
| Old validator plus a healthy follower (STEP 2) | Yes | Yes |
| Seated on the new chain | Yes, with 95% of votes over 25 of 30 days | Yes |
| Passed the round, on the waiting list, follower healthy | Yes | Yes |
| Dropped below 95% or left the set | 14 days to recover, then paused | 14 days to recover, then off |

One credit per operator per month, whichever network it is earned on. Nobody is paid twice for the same month, and nobody loses a month because they were in the middle of moving.

## What is built and what is not

**Built and running:**

- The new validator software, its signed release, the upgrade command and the status screen.
- Vote records on the new chain, which uptime is measured from.
- Connecting an old validator key, or a new one, to a Task Node account.
- The $20 monthly credit and Finance Hub access rules in Task Node.
- The weekly scoring round and its public record on the old network.
- The escrow on the new chain, without a release by date.

**Not built yet:**

- The back pay statement and the one-time claim in Task Node.
- A clock on the chain, the escrow release by date, and the conversion into NAVCoin. These are in the fees milestone.
- The two-key receipt tool.
- The tool that lets seated validators check and sign a change to the set.
- Three independent machines that measure uptime. One host does it today.
- A measured limit on how many validators the chain can seat.

## Decisions

**Settled on 29 November 2026:**

1. **Keep the current chain.** No fresh chain. NAVCoins stay where they are.
2. **Back pay covers the full history.**
3. **Back pay is per operator.**
4. **The lock is designed and built as part of the fees milestone.**

**Still open.** These are choices I made to write a complete plan. Each one is the founder's to confirm or change.

1. **Months before the February 2026 reset.** The earlier test network has no public record of outside validators that I could find. The plan does not pay those months. Paying them needs a source of proof.
2. **The test for February to April.** I used "online on at least half the days of the month". The monthly reward today uses a stricter test: 25 days and 95% agreement. Under the stricter test those three months fall from 69 validator-months to 51.
3. **Which NAVCoin the lock uses.** Three exist on the new chain: A666, BMNRC and B24. The plan does not pick one.
4. **A bonus for choosing the lock.** The plan converts dollar for dollar, with no bonus.
5. **How many seats in total.** The old list holds 25. The new chain's signatures are much larger, so the limit should come from a measured test with twelve or more validators. That test has not been run.
6. **The waiting list after the old network retires.** The plan keeps paying the monthly credit to waiting validators with a healthy follower. The current rule pays only seated validators.
7. **Three rules of the lock.** No early exit. No recovery of a lost key. The lock opens if the NAVCoin is closed down. These are mine, and they are listed in the fees milestone.

The AI model's role follows the direction recorded in September: the formula decides, and the model only flags suspect identities. On the old network the model still produces the part-scores today.

## Not checked

- Whether the old-network monthly credit is already switched on in the live Task Node, and how many months it has paid. The claim skips paid months either way.
- How many separate people stand behind the 20 validators that have no domain.
- Whether the open fees code can take the clock without rework. I read its constants, not all of it.
- How the chain behaves when an outside validator misses its turn to propose. On the six Foundation validators a block waits for the proposer. This must be measured before STEP 4.
