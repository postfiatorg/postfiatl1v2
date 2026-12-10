# Research

> **Internal engineering record.** Each file here records one result: what was
> measured or worked out, on which commit and machines, and how to repeat it.
> A record describes the code as it was at the commit it names. It is not live
> network state and not a promise of performance.

## What belongs here

A spec says what the system must do. A research record says what was measured
or found, so that the result can be found later and repeated. Before this folder,
such results lived only in pull requests and handoffs.

Put a record here when work produced numbers or a finding that a spec, a decision
or later work relies on: a benchmark run, a profile, a size count from a published
table, a comparison of options.

These do not belong here:

- Specs and designs: `docs/specs/`.
- Review records of a part: `superstructure/<part>/audits/`, with reports in
  `docs/review/`.
- Raw data, harnesses and checksum-bound packets: `benchmarks/<topic>/`. A record
  here points to its packet there.
- The generated summary of a counted network benchmark run:
  `docs/reports/benchmarks/` (Network Benchmark v1, Section 9). A record here
  states the result and links to that summary.
- The running network's state: `docs/status/`.

## Layout

```
docs/research/
  README.md
  <topic>/
    <YYYY-MM-DD>-<slug>.md    one record per file
```

`<topic>` names the question area in lowercase words joined by hyphens, for
example `validator-set-size`. Later records on the same topic go in the same
folder. The date is the day of the measurement. A record is not rewritten when
the code changes: a new run gets a new file, and the old file stays as history.

## The form of one record

1. **Question.** One sentence.
2. **Answer.** Two sentences at most.
3. **What was measured.** The commit, the machines, the load, how many runs. If
   the result is arithmetic and not a measurement, say so here.
4. **Numbers.** A short table. Every number either comes from the run or names
   its source.
5. **How to repeat.** The exact command. If no command exists yet, say so and say
   what is missing.
6. **Not measured.** What the result does not cover.
7. **Links.** The pull requests, specs and packets it came from and fed into.

Keep a record short. The full data stays in its packet or pull request.

## Records

| Topic | Record | Map parts |
| --- | --- | --- |
| Validator set size | [16, 25 and 35 validators on separate machines, 4 December 2026](validator-set-size/2026-12-04-16-25-35-validators-on-separate-machines.md) | consensus, networking |
| Ledger growth | [Why block work grows with the ledger, 4 December 2026](ledger-growth/2026-12-04-block-work-grows-with-the-ledger.md) | ledger-state, execution-and-state |
| FastPay committee size | [Validators that fit in one FastPay certificate, 7 December 2026](fastpay-committee-size/2026-12-07-validators-per-fastpay-certificate.md) | fastpay, consensus |
| FastPay committee size | [What a FastPay recovery filing holds, and a format that fits 25 validators, 7 and 8 December 2026](fastpay-committee-size/2026-12-07-recovery-filing-size.md) | fastpay |
| Validator round time | [Round time of the root-key validator profile and where it goes, 7 December 2026](validator-round-time/2026-12-07-root-key-profile-round-time.md) | consensus, networking |
| Validator round time | [The ML-KEM-1024 link handshake between validators, 7 December 2026](validator-round-time/2026-12-07-ml-kem-1024-link-handshake.md) | networking |
| Validator round time | [Six validators on their own loop, on separate machines, 8 December 2026](validator-round-time/2026-12-08-six-validators-on-six-machines.md) | consensus, networking |
| Validator round time | [Validator links kept open across rounds, on six machines, 9 December 2026](validator-round-time/2026-12-09-validator-links-kept-open.md) | consensus, networking |
| Validator round time | [The round after Wave 4A/4B, with a CPU profile, on six and on 25 machines, 10 December 2026](validator-round-time/2026-12-10-round-after-wave-4.md) | consensus, networking |
| Full-chain literature | [Comprehensive Research Request Report — Post Fiat L1v2, 9 December 2026](comprehensive-research-request-report.md) | whitepaper (all components) |

## On the map

A record shows on a part of the map when that part's
`superstructure/<part>/component.toml` lists it:

```toml
[[docs]]
path = "docs/research/<topic>/<YYYY-MM-DD>-<slug>.md"
```

The map reads the `superstructure/manifests` branch, so a new record and its
`[[docs]]` entry go in one pull request against that branch. Run
`scripts/check-superstructure` before pushing: it fails when a listed path does
not exist.
