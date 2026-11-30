# Network scaling and expanded testing

> **Status:** open. Nothing on this list is done unless it is ticked. Written 30 November 2026 from Domagoj's [30 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/handoffs/2026-11-30___dravlic__outside_follower_path_read_servers_and_import_fix.md) and issues [#356](https://github.com/postfiatorg/postfiatl1v2/issues/356) and [#357](https://github.com/postfiatorg/postfiatl1v2/issues/357). The detail behind sections 1 and 2 is in [Validator timing: two problems](03-validator-uptime-timing-problem.md).

## Why this milestone exists

The chain works with our six validators when all six are up and close together. Domagoj's tests show it is not ready for more validators, or for validators run by other people:

- One validator going down stops the chain.
- A healthy validator that answers a moment late is scored as offline.
- Above ten validators the chain could not be created at all. This one is fixed.
- Every test so far ran on one machine. Nobody has measured validators in different places.

The proposal is to start the new chain with our own six validators. That is a safe place to start, but it does not remove the first two problems. Both exist at six.

Items marked **(decision)** are yours. Items marked **(mine)** are my suggestions, not something you or Domagoj asked for.

## 1. The chain must survive one validator going down — urgent

- [ ] **(decision)** Agree the rule: a proposer may start the next block once enough validators have the last one, and keeps sending to the rest in the background. Today it waits for all of them ([`transport_runtime.rs:3661`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/transport_runtime.rs#L3661)).
- [ ] Build that change and have it read independently. It is on the consensus path.
- [ ] Validators skip a dead proposer on their own timer. Today the wallet proxy has to ask them.
- [ ] Fix the wallet proxy so it moves to the next proposer ([`rpc-routing.js:804`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/wallet-proxy/rpc-routing.js#L804) and [`:911`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/wallet-proxy/rpc-routing.js#L911)).
- [ ] An alarm when the chain makes no block for a set time. Nothing reports a stall today.
- [ ] Rerun Domagoj's test from #357. Pass means: one validator off, the chain keeps making blocks, in 10 of 10 runs.

## 2. Uptime must be measured fairly

- [ ] **(decision)** Choose how late votes are counted. The four choices are in the [timing page](03-validator-uptime-timing-problem.md#the-choices).
- [ ] **(decision)** Choose what happens when one observer goes quiet. Today the whole result is refused after an hour, even when the other two agree.
- [ ] Build the choice. Pass means: with all validators healthy, every one scores above 95% from all three observers.
- [ ] Decide on pull requests [#323](https://github.com/postfiatorg/postfiatl1v2/pull/323), [#324](https://github.com/postfiatorg/postfiatl1v2/pull/324) and [tasknode#460](https://github.com/postfiatorg/tasknode/pull/460): merge, rework or close. Domagoj notes #323 must not merge alone.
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

- [ ] **(decision)** Confirm the new chain starts with our six validators.
- [ ] **(decision)** Set the size the chain must be proven at before outside validators are seated (12, 16 or 25).
- [ ] Measure 6, 12, 16 and 25 with validators in different places. The one-machine numbers leave out network distance, which adds about three round trips per block.
- [ ] Check block size and data use at that size against what an ordinary validator machine and connection can carry.
- [ ] **(mine)** Add a test that creates a chain at 11, 12, 16 and 25 validators on every release, so the sorting fault cannot come back.

## 4. Expanded testing

These are the tests the chain has not had. Each one runs on a test network with validators in different places, not on one machine. This list is **(mine)**; add or cut as you see fit.

- [ ] Switch off the validator whose turn it is. The chain keeps going.
- [ ] Switch off a validator whose turn it is not. The chain keeps going.
- [ ] Switch off two of six. The chain stops, loses nothing, and starts again when one returns.
- [ ] Restart all validators one at a time, as in an upgrade. No stall.
- [ ] Slow one validator down on purpose. Its score falls only when it is truly too slow under the rule chosen in section 2.
- [ ] Cut one validator off from half the others. The chain stays in one piece.
- [ ] Run for several days under steady load with no restart. No stall, no growth that fills the disk or memory.
- [ ] Switch off one observer, then two. One off: result accepted. Two off: no result, and nobody loses access.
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
- [ ] **One operator going down does not stop fast payments.** Section 7.9.
- [ ] **A validator can be added and removed while the chain runs.** Section 7.6.
- [ ] **We find out about a stall before they do.** The alarm in section 1.
- [ ] **One security item is closed.** It is tracked privately, not in this repository.

**The rehearsal.** Before any stranger: we run the extra validators ourselves, on rented machines at other hosting companies, with no private access to them, using only the public guide. Then we break them on purpose with the tests in section 4. This is **(mine)**.

**Can wait.** Many transactions per block (7.2) and the block clock (7.3) do not embarrass us in front of an operator on day one. They do limit how pay rules can be checked, so they cannot wait long.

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

- [ ] **(decision)** Validators make blocks and skip dead proposers themselves, with no outside coordinator. This is the larger form of the item in section 1.

**7.2 One transaction per block, and no blocks without a transaction.** The wallet path builds a block around a single transaction ([`rpc_cli.rs:3409`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/rpc_cli.rs#L3409), `max_transactions: 1`). The live validators run no service that makes blocks on a timer. The chain has made 2,059 blocks since July. So the chain's speed is one transaction per block round, each transaction costs a full block of signatures, and on a quiet day there is nothing to measure uptime on.

- [ ] **(decision)** Blocks on a steady beat, each carrying many transactions.

**7.3 A block has no clock.** The block header carries no time ([`core_chain.rs:697`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/types/src/core_chain.rs#L697)). With blocks made only on demand, counting blocks is not a measure of time. This is already on your list; it also blocks the 25-day and 14-day uptime rules from being checked on chain.

**7.4 The live chain is far slower than the lab numbers.** The last 40 block rounds started on validator-0 took a median of 9.3 seconds, from 6.7 to 21.1. The one-machine figure for six validators is 0.44. The live validators have 2 processors and 4 GB of memory; the test machine had 16 processors. At 25 validators the proposer alone used 2.6 processor-seconds per block on that test machine.

- [ ] Find where the nine seconds go on the live chain before trusting any size above six.
- [ ] **(decision)** Set the minimum machine for a validator.

**7.5 Storage grows by about half a megabyte per block.** The state store on validator-0 is 1,043 MB at block 2,059. Most of a block is signatures. Validator-0's disk is 85% full with 11 GB free. At one block every three seconds that rate would be about 14 GB a day; this is a rough straight-line figure. Trimming old history exists only as a debug command.

- [ ] Measure growth per block under load, and decide what a validator may delete.

**7.6 Validators can only reach each other over our private network.** The validator link is plain TCP with signed messages and no encryption of its own. Today it runs inside a private WireGuard network that we operate. The list of peers is a file shipped with each release, so adding a validator means a new file on every machine and a restart.

- [ ] **(decision)** How an outside validator connects: join our private network, or give the validator link its own encryption and a public address.
- [ ] Add and remove a validator on a running test network without stopping it.

**7.7 A validator that was down has no way to fetch what it missed.** Each proposer pushes its blocks to each peer and keeps a list of what it still owes. That list is capped at 1,024 jobs ([`transport_cli.rs:36`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/transport_cli.rs#L36)); past the cap the proposer errors. Once section 1 is fixed and the chain keeps going with one validator down, this list grows for as long as that validator is away. This is my reading; nobody has tested a long absence.

- [ ] The fix in section 1 includes a way for a returning validator to pull missed blocks.

**7.8 One failed delivery can remove a proposer for good.** On 11 November a single lost acknowledgement took validator-2 out of block production. It was repaired by hand with the scripts in [`ops/devnet-2`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/ops/devnet-2/README.md). The code now treats that case as success; I did not test that. A delivery job that has been set aside as bad still counts as owed, so the proposer stays blocked until someone repairs it.

- [ ] Test: break one delivery on purpose. The proposer recovers with no hand repair.

**7.9 Fast payments have no spare validator today.** The fast payment signing set is validators 0 to 4, because validator-5's new key was never added. Five signatures are needed. So any one of those five going down stops fast payments. The tool that prepares a new signing set accepts only "5 of 6" ([`fastpay_committee_prepare.rs:7`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/fastpay_committee_prepare.rs#L7)), and the signing set is a separate list from the validator set: changing a validator's key does not carry over.

- [ ] Run the key rotation for validator-5 (already in section 6).
- [ ] The signing set follows the validator set at any size, without a separate step.

**7.10 The validators run with two "unsafe devnet" switches on.** One says the validator's signing key is a plain file. The code's own message is "production remote-signer/HSM custody is not implemented"; a separate signer process exists as an option and is not in use. The other is `--unsafe-devnet-json-storage`. The live store is the newer database, and I did not work out what that switch still changes there.

- [ ] **(decision)** Where an outside validator's key must be kept.
- [ ] Remove both switches from the validator's start command, or state what each still does.

**7.11 Our validator machines are not clean validators.** Each data folder holds hundreds of leftover files from past operations. Other programs run on the same machines. The validator program asks outside operators for a machine that does only consensus; ours do not meet that. A memory leak in the read service on validator-5 was recorded as unfixed on 11 November; I did not recheck it.

- [ ] One of our validators rebuilt from nothing, using only the public guide, as the pattern for outside operators.

## Not checked

- I did not rerun any of Domagoj's measurements.
- The fixes in section 1 are my reading of the code. Nobody has built or tested them.
- Section 7 is from reading code and from read-only looks at the live validators. I ran no test network and switched nothing off.
- The live timing in 7.4 is from one validator's own records of 40 rounds, most recent on 28 November.
