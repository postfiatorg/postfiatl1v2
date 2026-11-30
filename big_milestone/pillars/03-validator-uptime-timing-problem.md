# Validator timing: two problems

> **Status:** decided 30 November 2026. Problem A: a proposer moves on once 5 of 6 have the last block, and validators drive the chain themselves. Problem B: late votes are recorded on chain; two fresh observers are enough; #323, #324 and tasknode #460 are closed. The work is listed in [Network scaling and expanded testing](11-network-scaling-and-expanded-testing.md). Nothing is built yet. The analysis below is as written on 30 November from Domagoj's [30 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/handoffs/2026-11-30___dravlic__outside_follower_path_read_servers_and_import_fix.md), issue [#357](https://github.com/postfiatorg/postfiatl1v2/issues/357) and the code on `main` at `cade001b2`.

# Problem A. One validator down stops the chain — urgent

## In one paragraph

The chain is built to keep going with one of six validators down: five votes make a block. In practice it stops. Domagoj switched off one validator, the one whose turn was next, and the chain made at most one more block in ten minutes. It started again within a second of the validator coming back. This is true on `main` and on the six live validators today. Starting the new chain with our own six does not avoid it.

## What Domagoj measured ([#357](https://github.com/postfiatorg/postfiatl1v2/issues/357))

- 10 runs, at 6, 10 and 12 validators. In all 10 the chain stalled for the full ten minutes.
- In 7 runs one transfer got through first, in under two seconds. In the other 3, none did.
- On return, the next block came 0.46 to 0.81 seconds after the validator was ready.
- Nothing alarms. Only the stuck proposer's own log shows errors. The other validators and the proxy log nothing about a stall.

## Why it stops: three separate causes

| # | Cause | Where |
| --- | --- | --- |
| 1 | **A proposer will not start a block while it still owes an earlier block to any peer.** A dead peer can never receive it, so the debt never clears. Each attempt is refused with "certified delivery outbox still has 1 pending job(s); refusing a new proposal". | [`transport_runtime.rs:3661`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/transport_runtime.rs#L3661) |
| 2 | **The wallet proxy gives up instead of skipping the dead proposer.** When the proposer whose turn it is is not among the healthy majority, it returns an error and never asks the next one. | [`rpc-routing.js:804`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/wallet-proxy/rpc-routing.js#L804) |
| 3 | **The proxy does not treat cause 1 as a reason to move on.** Its list of errors that allow skipping a proposer does not include the outbox refusal. | [`rpc-routing.js:911`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/wallet-proxy/rpc-routing.js#L911) |

The turn order is `(height + view) mod n` over the validator names ([`ordering_fast/src/lib.rs:355`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/ordering_fast/src/lib.rs#L355)). So the validator that takes over a missed turn is also first in line for the next height. It makes one block, owes it to the dead peer, and is stuck by cause 1.

## What I read beyond his issue

These are my readings of the code, not test results.

- **Cause 1 is the deep one.** Fixing only the proxy would let each remaining validator make one block and then get stuck the same way. With five left, the chain would stop after a handful of blocks.
- **Skipping a dead proposer is driven from outside.** A validator signs a "skip this turn" vote only when asked ([`block_finality.rs:3339`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/block_finality.rs#L3339)). I found no timer inside the validator that does it on its own. Today the wallet proxy does the asking. If that holds, the chain's ability to recover depends on a web service we run.
- **The rule in cause 1 is stricter than the chain's safety needs.** A block is final with five votes. Requiring delivery to all six before the next proposal turns "one may be down" into "none may be down".

## What it touches

- **Every user action:** transfers, swaps, NAVCoin, NFT moves, bridge deposits and withdrawals. All wait until the validator returns.
- **The transition plan:** the ready list for Stage 2 says "a missed proposer turn no longer stalls the chain". That item is not met.
- **Outside validators:** today all six are ours, so a stall lasts as long as it takes us to restart a machine. With outside operators, any one of them going offline stops the chain until they come back. Any one operator could also stop it on purpose.
- **Upgrades:** restarting validators one at a time stalls the chain for each restart.

## What needs review

1. **Should a proposer wait on delivery to a dead peer at all?** The natural rule is: propose once a quorum has the earlier block, and keep retrying the rest in the background. This is a consensus-path change and needs the careful read.
2. **Should validators skip a dead proposer on their own timer,** not only when the proxy asks?
3. **The proxy fixes (causes 2 and 3)** are small, but worth little until cause 1 is settled.
4. **A stall alarm.** Nothing reports a stopped chain today.

Not measured by anyone: validators in different places (his test ran on one machine), and the live proxy's settings if they differ from the defaults.

## The related fault that is fixed

Above ten validators, chain creation failed: names were made in number order and checked in text order, where `validator-10` sorts before `validator-2`. Domagoj fixed it in [#353](https://github.com/postfiatorg/postfiatl1v2/pull/353) (merged). Chains of up to ten, including the live one, are byte-identical before and after.

# Problem B. A slightly slow validator looks offline

## The problem in one paragraph

A validator must vote on 95% of blocks to keep its access and its pay. Three observers count the votes. The only signed proof of a vote is the block's certificate, and a certificate closes the moment enough votes are in. A healthy validator that answers a moment later is left out, for good. So the certificate measures who is fastest, not who is online. On the test chain, with all six validators healthy, the three slowest score 83% to 95%.

## What Domagoj measured

His three observers read the chain through the public read servers. Blocks 1660 to 2059:

| Validator | Score from certificates | Score from its proposers' own records |
| --- | ---: | ---: |
| validator-0 | 88.50% | 99 to 100% |
| validator-2 | 94.75% | 99 to 100% |
| validator-5 | 83.00% | 99 to 100% |

His finding: after 25 observed days, two observers would mark three healthy validators as lapsed.

## The logic in the code

| What | Where |
| --- | --- |
| Quorum is two thirds plus one: 5 of 6. | [`ordering_fast/src/lib.rs:345`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/ordering_fast/src/lib.rs#L345) |
| The proposer stops collecting at quorum. Late validators get the block afterwards. | [`transport_runtime.rs:3070`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/transport_runtime.rs#L3070) |
| Votes that arrive later go into a side file, the "vote record". It is not signed and consensus never reads it. | [`block_vote_records.rs:1`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/block_vote_records.rs#L1) |
| The 95% rule, the 25-day minimum and the 14 days of grace. | [`validator-uptime-feed-v1.md`, sections 2.3 and 5](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/docs/specs/validator-uptime-feed-v1.md) |
| The observer counts a vote from either certificate or from the vote record, including one marked `late_after_deadline`. | [`validator-uptime-observer.py:65`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/scripts/validator-uptime-observer.py#L65) |

## Both existing answers loosen the rule

**On `main` today (#330, merged 28 November).** Count the proposer's vote record as well. Three weaknesses:

- The record is the proposer's unsigned word. An observer must fetch it from that proposer's own machine.
- Validators have no public address, so an outside observer cannot fetch it. It falls back to certificates and gets the table above.
- A vote of any lateness counts, as long as it arrived before the record was written.

**In the open pull requests ([#323](https://github.com/postfiatorg/postfiatl1v2/pull/323), [#324](https://github.com/postfiatorg/postfiatl1v2/pull/324), [tasknode#460](https://github.com/postfiatorg/tasknode/pull/460)).** Count certificates only. When a validator falls below 95% on a full day, the observer leaves its row out, and the reader keeps its access and holds new grants. Nobody healthy is punished. Nobody slow or half-dead is either: the 95% rule stops acting on its own.

Neither one fixes the measurement. The first trusts an unsigned file. The second stops enforcing.

## It gets worse with more validators

This part is my own reading, not a measurement. Quorum at 25 validators is 17. Every block can leave out the eight slowest. The same validators are slowest every time, because distance and hardware do not change. The transition plan seats more than six, so certificate-only scores will fall further.

## What Problem B touches

- **Access:** Finance Hub and research API keys (lapse, then revoked after 14 days).
- **Pay:** the monthly Task Node credit, and the validator pay in the transition plan, which promises three observers.
- **Removal:** a revoked validator can be put up for removal.
- **Screens:** the warning in `postfiat-node top`, the Task Node validator dashboard, the public validator directory.
- **Task Node code:** `server/l1-uptime-feed.js`, `l1-validator-uptime.js`, `l1-validator-rewards.js` on `main`; #460 changes access and rewards.

## The choices

1. **Give every validator a read-only public address** so observers can fetch the vote records. Domagoj's lean. It keeps the unsigned record, and it puts a public door on voting machines, which the validator program spec says to avoid ("Consensus isolation").
2. **Merge #323, #324 and #460.** Honest about what certificates prove. Automatic uptime enforcement is off in practice.
3. **Put late votes on chain.** My suggestion, not built. The next block carries the signed votes that arrived after the previous certificate closed. Then every vote is signed, every observer reads the same thing from any read server, and the 95% rule means what it says. It is a consensus change, and the new chain is the natural place for it.
4. **Keep certificates and change the bar.** Not built. It would need a rule for how late is too late, which is yours to set.

## Second finding, same area

A bundle made before one observer went quiet is refused whole once that observer's statement is an hour old, even though the other two are fresh and agree. The spec says one bad observer must not stop the feed (section 4, step 2), but the byte-for-byte check in step 5 does stop it. Code: [`validator_uptime.rs:882`](https://github.com/postfiatorg/postfiatl1v2/blob/cade001b2/crates/node/src/validator_uptime.rs#L882). Domagoj asks how this should be handled.

## Not checked

- I did not rerun his counts.
- The 25-validator effect is reasoned from the quorum formula. His capacity test in [#356](https://github.com/postfiatorg/postfiatl1v2/issues/356) ran on one host, where no validator is far away.
- I did not test #323 or #324. Domagoj notes #323 alone would refuse today's live feed.
