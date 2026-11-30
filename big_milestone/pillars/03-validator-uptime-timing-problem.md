# Validator uptime: a slightly slow validator looks offline

> **Status:** open decision for the founder. Written 30 November 2026 from Domagoj's [30 November handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/handoffs/2026-11-30___dravlic__outside_follower_path_read_servers_and_import_fix.md) (Job 3, three uptime observers) and the code on `main` at `cade001b2`.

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

## What it touches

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
