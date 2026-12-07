# 16, 25 and 35 validators on separate machines, 4 December 2026

**Question.** What does each added validator cost in confirmation time, block size,
network traffic and proposer work, and does the chain keep making blocks at 35?

**Answer.** With the stop repair of #492, the chain made blocks at 16, 25 and 35
validators without a stop or a view change. From 25 to 35 one transfer at a time
confirmed 17 % slower at the median, 20 senders 32 % slower, and the network sent
89 % more bytes per block.

## What was measured

- **Code:** #492 at `076cf7ab1`, with `main` at `b55e4f0a2` merged in. ML-DSA-65
  signatures and the vote format of that commit.
- **Machines:** one validator per machine on 35 rented machines with 2 vCPUs each
  (31 with shared and 4 with dedicated CPUs; 20 in Europe, 9 in North America, 6 in
  Asia-Pacific). Sizes 16 and 25 used the first 16 and 25 of the same machines. The
  load driver and `main`'s wallet proxy ran on a separate client machine.
- **Load:** a new chain per size, one sender for 240 s, then 20 senders up to 1,000
  transfers or 600 s. Each size ran once, for 14 to 18 minutes.

## Numbers

| Measure | 16 | 25 | 35 |
| --- | --- | --- | --- |
| Blocks made; view changes | 202; 0 | 185; 0 | 168; 0 |
| One transfer at a time, submit to confirmed, median / 95th | 3.31 / 4.78 s | 4.22 / 6.87 s | 4.95 / 6.96 s |
| 20 senders, median / 95th / 99th | 6.14 / 8.54 / 10.45 s | 7.29 / 10.71 / 12.00 s | 9.63 / 12.68 / 14.24 s |
| Stored block with one transfer | 346,547 B | 527,559 B | 738,617 B |
| Bytes the whole network sends per block, 20 senders | 33.0 MB | 72.4 MB | 138.0 MB |
| Proposer's round per block, 20 senders, median | 2.12 s | 2.77 s | 3.89 s |

The block grows in a straight line with the validator count. Network traffic, the
proposer's work and the time under load grow faster. The full table, with CPU,
memory and transport threads, is Section 2.1 of the validator set size spec.

## How to repeat

There is no single command yet. The runs used a set of scripts kept outside this
repository, and the run record of 4 December is not published. Bringing the
scripts in as `scripts/network-benchmark` is repair R5 of the network benchmark
plan (Section 9 there gives the command it will have).

## Not measured

- Machines with more than 2 vCPUs.
- ML-DSA-87 signatures and the compact vote format.
- Worst cases: a proposer switched off, a validator restarted, a full block.
- More than one run per size, and 12 validators.

## Links

- [Validator Set Size v1](../../specs/validator-set-size-v1.md), Section 2.1: the
  full table and the limits it supports.
- [Network Benchmark v1](../../specs/network-benchmark-v1.md): the plan for repeated
  runs, and repair R5.
- [#504](https://github.com/postfiatorg/postfiatl1v2/pull/504): the pull request that
  added both specs.
- [#492](https://github.com/postfiatorg/postfiatl1v2/pull/492): the stop repair the
  runs used.
- [Handoff of 4 December 2026](../../handoffs/2026-12-04___dravlic__the_slowdown_measured_35_validators_without_a_stop_and_the_compact_vote_merged.md),
  point 2.
