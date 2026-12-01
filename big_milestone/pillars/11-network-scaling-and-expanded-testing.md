# Network scaling and expanded testing

> **Status:** open. Nothing on this list is done unless it is ticked. Written 30 November 2026 from Domagoj's [30 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/handoffs/2026-11-30___dravlic__outside_follower_path_read_servers_and_import_fix.md) and issues [#356](https://github.com/postfiatorg/postfiatl1v2/issues/356) and [#357](https://github.com/postfiatorg/postfiatl1v2/issues/357). The detail behind sections 1 and 2 is in [Validator timing: two problems](03-validator-uptime-timing-problem.md).

## Why this milestone exists

The chain works with our six validators when all six are up and close together. Domagoj's tests show it is not ready for more validators, or for validators run by other people:

- One validator going down stops the chain.
- A healthy validator that answers a moment late is scored as offline.
- Above ten validators the chain could not be created at all. This one is fixed.
- Every test so far ran on one machine. Nobody has measured validators in different places.

The proposal is to start the new chain with our own six validators. That is a safe place to start, but it does not remove the first two problems. Both exist at six.

## Decisions made (30 November 2026)

The founder made these. They are settled; the to-do items below are the work to carry them out.

| # | Question | Decision |
| --- | --- | --- |
| 1 | When may a proposer start the next block? | Once a quorum has the last one. A quorum is two thirds plus one: 5 of 6, 11 of 16. It keeps sending to the rest in the background. |
| 2 | Who drives the chain? | The validators. Each runs its own block loop and its own timer to skip a dead proposer. The wallet proxy only forwards transactions. |
| 3 | When are blocks made? | Whenever transactions are waiting, many per block. When idle, an empty heartbeat block every 5 minutes. |
| 4 | How are late votes counted? | On chain. The next block carries the signed votes that arrived after the last certificate closed. |
| 5 | What if one observer goes quiet? | Two fresh observers that agree are enough. The stale one is ignored. |
| 6 | How many validators at the start? | Six, all ours. |
| 7 | What size is proven before an outsider gets a vote? | 16, on separate machines. |
| 8 | What machine does a validator need? | 4 processors, 8 GB of memory, 200 GB of disk. Provisional until the live timing is explained and growth is measured. Our own six move to it. |
| 9 | How does an outside validator connect? | The validator link gets its own encryption, and each validator has a public address. No private network of ours. |
| 10 | Where is a validator's signing key kept? | With a separate signer process, not in the node's folder. Required. Our own six move to it first. |
| 11 | What happens to #323, #324 and tasknode #460? | Closed. Decision 4 replaces them. |
| 12 | How long after a block may a late vote still count? | The block carrying it is stamped at most 30 seconds after the block it votes for, or it is the very next block. |
| 13 | Does a validator that is always late count as present? | Yes. Its on-time share is published beside its present share. No second threshold for now. |
| 16 | How is the wallet proxy problem fixed? | Properly: validators make blocks and skip a dead proposer themselves, and the proxy only forwards. The small fix inside the proxy is not enough. Decided 1 December. |
| 14 | Two counted observers and the dates? | They must also agree on the first-active and recovery dates, or that validator gets no row. Built and merged in #363. |

Items marked **(mine)** are my suggestions, not something the founder or Domagoj asked for.

## Order of work

This order is **(mine)**. Each step lists what it waits on. No owner is assigned to any step yet; that is the one thing still open. Steps carry no dates by standing rule.

| Step | Work | Sections | Waits on |
| --- | --- | --- | --- |
| STEP 1 | Close what is exposed today: the private security item, the fast payment key rotation, the first part of the stall alarm, a signed release from `main`, free disk on the validators. | 1 (alarm), 5, 6, 7.9 | Nothing. |
| STEP 2 | Make the chain run itself: decisions 1, 2 and 3, the block clock, late votes on chain, and catch-up for a returning validator. One build. | 1, 2, 7.1, 7.2, 7.3, 7.7, 7.8 | Nothing. Starts alongside STEP 1. |
| STEP 3 | Prove it on separate machines at 6, then 16. Explain the nine seconds. Run the switch-off tests. | 3, 4, 7.4, 7.5 | STEP 2. |
| STEP 4 | Open the door: encrypted validator link with public addresses, the separate signer, adding and removing a validator live, the rehearsal as a stranger. | 5, 6, 7.6, 7.10, 7.11 | STEP 2 for the link; STEP 3 for the rehearsal. |
| STEP 5 | Start the new chain with six. Seat outside voters. | 6 | Every box in section 6. |

Following without voting (section 5) waits only on the signed release in STEP 1.

## Work in progress

Started 30 November 2026. Each piece is on its own branch and ends in a pull request. A box in the sections below is ticked only when the work is merged and its test has passed. An independent read comes before every merge.

| Branch | What it builds | Sections | State |
| --- | --- | --- | --- |
| `scale/quorum-delivery` | Proposer moves on at quorum; a returning validator pulls missed blocks; a bad delivery job stops blocking. | 1, 7.7, 7.8 | Building |
| `scale/validator-loop` | Validators make blocks and skip a dead proposer themselves; many transactions per block; the 5-minute heartbeat. | 1, 7.1, 7.2 | Building |
| `scale/block-clock-late-votes` | A time in every block; late votes carried in the next block; observers count from the chain. | 2, 7.3 | Building |
| `scale/uptime-two-fresh-observers` | Two fresh observers that agree are enough. | 2 | **Merged** ([#363](https://github.com/postfiatorg/postfiatl1v2/pull/363)) |
| `scale/validator-link-encryption` | The validator link gets its own encryption and public addresses. | 7.6 | Building |
| `scale/fastpay-committee-any-size` | Fast payment signing set at any size, following the validator set; the runbook for the validator-5 rotation. | 7.9 | Building |
| `scale/signer-required-and-big-chain-test` | The separate signer as the default; the two "unsafe" switches; a release test at 11, 12, 16 and 25 validators. | 3, 7.10 | Building |
| `scale/stall-alarm` | Stall alarm, part 1: alert when a validator does not answer or validators are on different blocks. | 1 | **Merged** ([#362](https://github.com/postfiatorg/postfiatl1v2/pull/362)). Running on the operator machine. The alert message itself has not been fired. |
| (private) | The security item in section 6. | 6 | Done on the live validators 30 November. Two follow-up decisions remain; see the private page. |

## 1. The chain must survive one validator going down — urgent

- [ ] Build decision 1: a proposer starts the next block once a quorum has the last one (5 of 6, 11 of 16), and keeps sending to the rest in the background. Today it waits for all of them ([`transport_runtime.rs:3661`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/transport_runtime.rs#L3661)).
- [ ] Have that change read independently. It is on the consensus path.
- [ ] Build decision 2: each validator runs its own block loop and skips a dead proposer on its own timer. Today the wallet proxy does both.
- [ ] Build decision 3 in the same loop: a block whenever transactions are waiting, many per block, and an empty heartbeat block every 5 minutes when idle.
- [ ] A validator that was down pulls the blocks it missed when it returns. Without this, decision 1 only delays the stall: each proposer's list of blocks owed to the absent validator is capped at 1,024 jobs and errors past that (see 7.7).
- [ ] Reduce the wallet proxy to forwarding transactions. Its proposer logic goes away ([`rpc-routing.js:804`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/wallet-proxy/rpc-routing.js#L804) and [`:911`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/wallet-proxy/rpc-routing.js#L911)).
- [ ] A stall alarm, in two parts (part 1 merged 30 November, [#362](https://github.com/postfiatorg/postfiatl1v2/pull/362), and running; part 2 waits on the heartbeat). Now, on the live chain: an alert when any validator is unreachable, or when a submitted transaction is not final within 60 seconds. After the heartbeat exists: an alert when no block has been made for 10 minutes (two missed heartbeats), shown by stopping the block loop on a test network. The 60 seconds and the 10 minutes are **(mine)**. Nothing reports a stall today.
- [ ] Rerun Domagoj's test from #357. Pass means: one validator off, the chain keeps making blocks, in 10 of 10 runs.
- [ ] Long-absence test. Pass means: one validator off for more than 2,000 blocks, the chain never stops, and the validator is back in step within one heartbeat of returning.

## 1a. The chain runs without the wallet proxy — placeholder, must be done properly

**Decided 1 December 2026: the proper fix, not the small one.**

**The problem.** No validator makes a block by itself. The wallet proxy, a web service we run, picks whose turn it is and hands that validator the transaction. When that validator is off, the proxy is the one that must ask the others to skip it. In the common case it reports an error and stops. On six real machines the chain stalled 12 times out of 12 when the proxy had been idle for more than 10 seconds. On the quiet live chain that is always.

**Why the small fix is not enough.** Teaching the proxy to ask for the skip would stop that stall. But the chain would still depend on one web service: if the proxy is down, no blocks are made, however healthy the validators are. And outside operators would have to give our proxy private access to their machines.

**The proper fix.** Each validator makes blocks and skips a dead proposer by itself. The proxy only forwards transactions, and any validator can take one.

**Where it stands.**

- The validator block loop is merged ([#374](https://github.com/postfiatorg/postfiatl1v2/pull/374)). **On real machines it kept the chain going in only 1 run of 4 with one validator off.** It is not ready to rely on.
- Removing the proxy's proposer logic is open ([#415](https://github.com/postfiatorg/postfiatl1v2/pull/415)).
- Nothing on the live validators uses the loop yet. They still run the old two services.

**What Domagoj found on real machines, to be fixed** (written on #374):

- [ ] The loop can die while the process keeps serving. The validator then looks healthy and makes no blocks.
- [ ] With one validator off, the first block came 49 to 283 seconds later, or not at all.
- [ ] The validator the proxy talks to hit `storage_writer_busy` while its read service was holding submissions that were waiting to become final.
- [ ] The proxy's 30-second timeout is the same as the first skip timeout, so a submission gives up at the moment the skip starts.
- [ ] One sender's 16 transfers went into 16 blocks, not one.
- [ ] A transfer takes 4.5 seconds through the proxy against 2.0 for the round itself.
- [ ] Vote request files are never deleted.
- [ ] Private actions never become final while the loop runs.
- [ ] The size limit on a block is applied only by the proposer.

**Done when,** on six machines in different places, with the loop running and the proxy only forwarding:

- [ ] One validator switched off: the chain keeps making blocks, 10 runs of 10, with the chain idle beforehand.
- [ ] The proxy switched off: the chain keeps its heartbeat, and a transaction sent straight to any validator becomes final.
- [ ] The proxy holds no list of validators and has no access to any validator beyond a public submit address.
- [ ] Many transactions from one sender land in one block.
- [ ] A transfer through the proxy takes about as long as one round.
- [ ] The same at 16 validators.
- [ ] The live six are moved to the loop, with a written way back.

**Order.** This comes before the reset. The new chain must not start life depending on the proxy.

## 2. Uptime must be measured fairly

- [ ] Build decision 4: the next block carries the signed votes that arrived after the last certificate closed. Observers count from the chain only.
- [x] Build decision 5 (merged 30 November, [#363](https://github.com/postfiatorg/postfiatl1v2/pull/363), read twice by an independent agent): a result is accepted when two fresh observers agree. When only two are counted they must also agree on the first-active and recovery dates, or that validator gets no row. Not yet in Task Node (tasknode#487 open) and not in a release. Today the whole result is refused once one statement is an hour old.
- [ ] Pass means: with all validators healthy, every one scores above 95% from all three observers.
- [x] Close pull requests [#323](https://github.com/postfiatorg/postfiatl1v2/pull/323), [#324](https://github.com/postfiatorg/postfiatl1v2/pull/324) and [tasknode#460](https://github.com/postfiatorg/tasknode/pull/460) (decision 11). Closed 30 November. #324 also carried rollback and replica-readiness changes; any part still wanted goes into a new, smaller pull request.
- [ ] Put the third observer at a third hosting company. Today there are two companies and one operator.

## 3. More than six validators

Fixed already:

- [x] Chain creation above ten validators ([#353](https://github.com/postfiatorg/postfiatl1v2/pull/353), merged). Names were sorted as text, so `validator-10` came before `validator-2`.

What Domagoj measured, all on one machine ([#356](https://github.com/postfiatorg/postfiatl1v2/issues/356)):

| Validators | Votes needed | Block time (median) | Block size |
| ---: | ---: | ---: | ---: |
| 6 | 5 | 0.44 s | 196 KB |
| 12 | 9 | 0.68 s | 376 KB |
| 16 | 11 | 0.86 s | 497 KB |
| 25 | 17 | 1.40 s | 768 KB |

Data sent per block grows with the square of the validator count: 2.2 MB at 6, 29.7 MB at 25.

- [ ] The new chain starts with our six validators (decision 6).
- [ ] Prove the chain at 16 validators on separate machines before any outsider gets a vote (decision 7).
- [ ] Measure 6, 12, 16 and 25 with validators in different places. The one-machine numbers leave out network distance, which adds about three round trips per block.
- [ ] Check block size and data use at that size against what an ordinary validator machine and connection can carry.
- [ ] **(mine)** Add a test that creates a chain at 11, 12, 16 and 25 validators on every release, so the sorting fault cannot come back.

## 4. Expanded testing

These are the tests the chain has not had. Each one runs on a test network with validators in different places, not on one machine. This list is **(mine)**; add or cut as you see fit.

- [ ] Switch off the validator whose turn it is. The chain keeps going.
- [ ] Switch off a validator whose turn it is not. The chain keeps going.
- [ ] Switch off two of six. The chain stops, loses nothing, and starts again when one returns.
- [ ] Restart all validators one at a time, as in an upgrade. No stall.
- [ ] Slow one validator down on purpose. Under decision 4 a vote counts if it reaches the proposer of the next block in time to be carried in it. Pass means: a validator delayed by less than that keeps a score above 95%, and one delayed past it falls below.
- [ ] Cut one validator off from half the others. Pass means: no two validators ever hold different blocks at the same height, and the chain keeps making blocks.
- [ ] Run for several days under steady load with no restart. No stall, no growth that fills the disk or memory.
- [ ] Switch off one observer, then two. One off: result accepted. Two off: no result, and nobody loses access.
- [ ] Leave one validator off for more than 2,000 blocks, then bring it back. It catches up by itself (section 1).
- [ ] Break one delivery between two validators on purpose. The proposer recovers with no hand repair (7.8).
- [ ] Replay the chain from its first block on every release (built in [#354](https://github.com/postfiatorg/postfiatl1v2/pull/354); confirm it runs on the next release).

## 5. An outsider can follow the chain

- [ ] A signed release from `main`. The current release cannot import the public copy of the chain; the fix is merged ([#350](https://github.com/postfiatorg/postfiatl1v2/pull/350)) but not released.
- [ ] Run the real outside test with that release: three empty machines at three hosting companies, using only what is on postfiat.org, in step for 24 hours.
- [ ] Publish the guide section "Follow the test chain" and the snapshot publisher key.
- [ ] A third hosting company for the test. Domagoj needs a machine for this.
- [ ] Fix the clash where `top` on a follower briefly blocks catch-up (`storage_writer_busy`).

## 6. The bar before anyone who is not us runs a validator

The test for every item: would an outside operator hit this, or could an outside operator cause it?

**Safe to open early: following without voting.** A machine that only follows the chain cannot stop it or split it. This needs section 5 and nothing else.

**Must be true before an outsider gets a vote:**

- [ ] **No single operator can stop the chain,** by going offline or on purpose. Sections 1, 7.1 and 7.7.
- [ ] **A healthy operator is never scored as offline.** Section 2. Their pay and access depend on it.
- [ ] **An operator can join without giving us access to their machine** and without joining our private network. Sections 7.1 and 7.6.
- [ ] **The guide works from an empty machine.** We have followed it ourselves, start to finish, on machines we do not otherwise control. Sections 5 and 7.11.
- [ ] **We have told them what machine to buy, and it holds up.** Processor, memory, and disk that does not fill. Sections 7.4 and 7.5.
- [ ] **Their signing key is not a plain file on an internet-facing machine,** or we have said plainly that it is. Section 7.10.
- [ ] **One operator going down does not stop fast payments.** Section 7.9, both items.
- [ ] **A validator can be added and removed while the chain runs.** Section 7.6.
- [ ] **We find out about a stall before they do.** The alarm in section 1.
- [x] **One security item is closed** on the live validators (30 November). It is tracked privately, not in this repository.

**The rehearsal.** Before any stranger: we run the extra validators ourselves, on rented machines at other hosting companies, with no private access to them, using only the public guide. Then we break them on purpose with the tests in section 4. This is **(mine)**.

**Not a separate wait.** The heartbeat block (decision 3) and the block clock (7.3) are needed for the uptime rule to be checked at all, so they are built with section 1, before any outsider votes. Many transactions per block comes in the same build.

## 7. Structural issues found by reading the code

I read the code on `main` at `cade001b2` and looked at the six live validators, read-only, on 30 November. Domagoj's findings hold up. These are further issues he did not list. Each is a reading or a live observation, not a test.

**How I checked his findings**

| His finding | Result |
| --- | --- |
| One validator down stops the chain | Confirmed in code: the refusal at [`transport_runtime.rs:3661`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/transport_runtime.rs#L3661), and the job check behind it at [`transport_cli.rs:2513`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/transport_cli.rs#L2513). Not rerun. |
| The proxy does not skip a dead proposer | Confirmed in code. |
| Late votes are left out of the certificate | Confirmed in code. |
| More than ten validators | Fix is merged. Not retested by me. |
| The release cannot import the public copy | Not checked by me. |
| Block time of 0.44 s at six validators | True on one machine. The live chain is about twenty times slower. See 7.4. |

**7.1 The wallet proxy runs the chain.** No validator starts a block on its own. The wallet proxy picks the proposer, hands it the transaction, and, when a proposer is dead, collects the "skip" votes and carries them to the next one ([`finality_view_recovery.rs:1`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/finality_view_recovery.rs#L1), [`rpc-routing.js:958`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/wallet-proxy/rpc-routing.js#L958)). It needs private access to every validator to do this, and its validator list is a fixed setting. With outside validators, either each one gives our proxy that access or the chain cannot use their turn.

Decision 2 settles this. The work items are in section 1.

**7.2 One transaction per block, and no blocks without a transaction.** The wallet path builds a block around a single transaction ([`rpc_cli.rs:3409`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/rpc_cli.rs#L3409), `max_transactions: 1`). The live validators run no service that makes blocks on a timer. The chain has made 2,059 blocks since July. So the chain's speed is one transaction per block round, each transaction costs a full block of signatures, and on a quiet day there is nothing to measure uptime on.

Decision 3 settles this. The work item is in section 1.

**7.3 A block has no clock.** The block header carries no time ([`core_chain.rs:697`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/types/src/core_chain.rs#L697)). With blocks made only on demand, counting blocks is not a measure of time. The founder's side already holds this item ("the clock in every block" in the [30 November brief](../HANDOFF-2026-11-30.md)). It also blocks the 25-day and 14-day uptime rules from being checked on chain.

- [ ] Every block carries a time, and validators refuse a block whose time is out of bounds. Built with section 1.

**7.4 The live chain is far slower than the lab numbers.** The last 40 block rounds started on validator-0 took a median of 9.3 seconds, from 6.7 to 21.1. The one-machine figure for six validators is 0.44. The live validators have 2 processors and 4 GB of memory; the test machine had 16 processors. At 25 validators the proposer alone used 2.6 processor-seconds per block on that test machine.

- [ ] Find where the nine seconds go on the live chain before trusting any size above six.
- [ ] Put the provisional minimum in the guide: 4 processors, 8 GB, 200 GB (decision 8). Confirm it once the timing is explained.
- [ ] Move our own six validators to that size.

**7.5 Storage grows by about half a megabyte per block.** The state store on validator-0 is 1,043 MB at block 2,059. Most of a block is signatures. Validator-0's disk is 85% full with 11 GB free. Under decision 3 an idle day is 288 heartbeat blocks, about 150 MB. A busy chain is the risk: at one block every three seconds the same rate would be about 14 GB a day, which fills a 200 GB disk in two weeks. Both are rough straight-line figures. Trimming old history exists only as a debug command.

- [ ] Measure growth per block under load. Pass means: a number for megabytes per block at 16 validators, and a 200 GB disk that lasts at least a year at the expected load, with trimming if needed.

**7.6 Validators can only reach each other over our private network.** The validator link is plain TCP with signed messages and no encryption of its own. Today it runs inside a private WireGuard network that we operate. The list of peers is a file shipped with each release, so adding a validator means a new file on every machine and a restart.

- [ ] Build decision 9: the validator link gets its own encryption, and each validator has a public address. Pass means: two validators with no private network between them finish a block, and a machine that is not in the validator set cannot make a validator do work on that port.
- [ ] Add and remove a validator on a running test network without stopping it.

**7.7 A validator that was down has no way to fetch what it missed.** Each proposer pushes its blocks to each peer and keeps a list of what it still owes. That list is capped at 1,024 jobs ([`transport_cli.rs:36`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/transport_cli.rs#L36)); past the cap the proposer errors. Once section 1 is fixed and the chain keeps going with one validator down, this list grows for as long as that validator is away. This is my reading; nobody has tested a long absence.

The work item and its test are in section 1.

**7.8 One failed delivery can remove a proposer for good.** On 11 November a single lost acknowledgement took validator-2 out of block production. It was repaired by hand with the scripts in [`ops/devnet-2`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/ops/devnet-2/README.md). The code now treats that case as success; I did not test that. A delivery job that has been set aside as bad still counts as owed, so the proposer stays blocked until someone repairs it.

- [ ] A delivery job that is set aside as bad stops counting as owed once a quorum has the block. The test is in section 4.

**7.9 Fast payments have no spare validator today.** The fast payment signing set is validators 0 to 4, because validator-5's new key was never added. Five signatures are needed. So any one of those five going down stops fast payments. The tool that prepares a new signing set accepts only "5 of 6" ([`fastpay_committee_prepare.rs:7`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/fastpay_committee_prepare.rs#L7)), and the signing set is a separate list from the validator set: changing a validator's key does not carry over.

- [x] The fast payment committee rotation that adds validator-5's new key. It was already installed on the live chain at block 1123, signed by all six, and takes effect at block 10,001 (read from the public snapshot at block 2062 on 30 November). Until block 10,001 validators 0 to 4 must all be up for fast payments. The next signing set must be installed by block 19,990.
- [ ] The signing set follows the validator set at any size, without a separate step.

**7.10 The validators run with two "unsafe devnet" switches on.** One says the validator's signing key is a plain file. The code's own message is "production remote-signer/HSM custody is not implemented"; a separate signer process exists as an option and is not in use. The other is `--unsafe-devnet-json-storage`. The live store is the newer database, and I did not work out what that switch still changes there.

- [ ] Carry out decision 10: prove the separate signer process, move our own six to it, and write it into the guide as required.
- [ ] Remove both switches from the validator's start command, or state what each still does.

**7.11 Our validator machines are not clean validators.** Each data folder holds hundreds of leftover files from past operations. Other programs run on the same machines. The validator program asks outside operators for a machine that does only consensus; ours do not meet that. A memory leak in the read service on validator-5 was recorded as unfixed on 11 November; I did not recheck it.

- [ ] One of our validators rebuilt from nothing, using only the public guide, as the pattern for outside operators.

**7.12 The node can only create a chain with 1,000 PFT.** The supply is a fixed number in the code, 1,000,000,000 atoms at a million atoms per PFT, and chain creation refuses any other value ([`core_chain.rs:10`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/types/src/core_chain.rs#L10), [`:421`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/types/src/core_chain.rs#L421)). The test chain has that placeholder. The real chain needs 100 billion PFT, as the [transition plan](03-validator-transition-plan.md) says. Found 30 November while fixing a stuck NFT migration.

- [ ] Make the supply a first-block setting, and prove a chain created with 100 billion PFT: every balance, fee, cap and total stays exact and nothing overflows (100 billion PFT is 10^17 atoms; the 64-bit limit is about 1.8 x 10^19).
- [ ] Check every place that assumes the placeholder supply: faucet sizes, lane and bridge supply checks, wallet displays.

**7.13 One validator can change any governance setting.** A governance change is accepted with whatever number of signatures it declares for itself. An independent reviewer showed it by test on 30 November: one validator alone scheduled an activation point, another moved it earlier, and one replaced another validator's registered key with a key it had made. Repeated, that lets one validator take over a quorum. Every change on the live chain so far was signed by five or six, so nothing has been abused. Tracked in [#382](https://github.com/postfiatorg/postfiatl1v2/issues/382).

- [ ] Every governance change needs signatures from a quorum of the current validators, checked by every voter, behind its own activation point and on from block 1 of a new chain.

**7.14 Removing or suspending any validator stops the chain.** The consensus code builds its validator list from the names the chain started with and fails on every node once one is missing. A validator admitted later never joins the list. Shown by test on 30 November. Until this is fixed, do not remove or suspend a validator on the test chain.

- [ ] The validator list is the current set recorded on chain, for removal, suspension, admission and key change. This is also the "add and remove a validator on a running network" item in 7.6.

**7.15 An honest validator can sign two conflicting fast payments across a change of signing set.** Its record of what it has signed is kept per signing set, so the same funds can be signed once under the old set and once under the new one. Shown by test on 30 November. The live chain's next change of signing set is at block 10,001.

- [ ] One record of signed funds across signing sets.

## Not checked

- I did not rerun any of Domagoj's measurements.
- The fixes in section 1 are my reading of the code. Nobody has built or tested them.
- Section 7 is from reading code and from read-only looks at the live validators. I ran no test network and switched nothing off.
- The live timing in 7.4 is from one validator's own records of 40 rounds, most recent on 28 November.
