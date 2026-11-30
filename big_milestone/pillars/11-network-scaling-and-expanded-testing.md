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

## 6. Before any outside validator is seated

- [ ] Every item in section 1 is ticked.
- [ ] The uptime rule in section 2 is chosen and built.
- [ ] The chain is proven at the size chosen in section 3.
- [ ] One security item is closed. It is tracked privately, not in this repository.
- [ ] The FastPay committee rotation that brings validator-5's new key back into the signing set (open since 28 November).

## Not checked

- I did not rerun any of Domagoj's measurements.
- The fixes in section 1 are my reading of the code. Nobody has built or tested them.
