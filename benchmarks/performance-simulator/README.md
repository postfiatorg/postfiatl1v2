# Performance simulator

The standing performance tool of the Post Fiat L1. One command makes a new test
chain of N validators, loads it with each transaction type that has a sender,
measures it and writes one result file. Run it again after any change (a new
signature type, a new vote format) and compare the files.

Spec: [`docs/specs/performance-simulator-v1.md`](../../docs/specs/performance-simulator-v1.md).
The benchmark it runs is defined in
[`docs/specs/network-benchmark-v1.md`](../../docs/specs/network-benchmark-v1.md).

## The one command

From a clean checkout of the commit you want to measure, on Linux, with the
repository's Rust toolchain and Python 3.10 or newer:

```bash
scripts/performance-simulation run --build
```

It builds `postfiat-node` and `postfiat-rpc-sdk` in release mode, starts six
validators as processes on this machine (template `local-6`), runs the steps,
stops everything and prints `RESULT PASS` or `RESULT FAIL` with the checks that
failed. It takes about twenty minutes after the build on a shared machine
(19.5 to 19.8 minutes in the current `local-6` samples below). It needs about
2 GB of memory and, while it runs, about 4 GB of disk; it writes only below `runs/`.

The record of the run is `runs/<run id>/`:

| File | What it holds |
| --- | --- |
| `result.json` | the binary that ran, the template and every number: the file to keep and to compare |
| `summary.md` | the same numbers as tables |
| `tx.jsonl` | one line per transaction |
| `manifest.json`, `validators/`, `blocks/` | the settings, each validator's event log and samples, one whole block per step |
| `run-state.json` | what `stop` needs to end the run's services |

What a run refuses, and why:

- **Binaries that are not proven to be the checkout's build.** The run asks the
  node which revision it was built from, and it reads the record that `--build`
  left beside both binaries (the checkout's commit, whether it was clean, and
  the SHA-256 of each file). The node's answer alone is not enough: a binary
  built from a modified checkout of the same commit would pass once the
  checkout is clean again, and the SDK, which signs the asset and offer
  transactions, reports nothing about itself. So the run stops when the revision
  is not the checkout's commit, when the checkout has uncommitted changes, or
  when no record proves both binaries. Build with `--build`. Binaries built by
  hand need `--allow-mismatch`; the result then says so in its first line and
  `compare` refuses it.
- **A template made for another mode.** `default-25` is for MACHINES mode; it
  does not start 25 validators on this machine unless you pass
  `--force-template`.

## How a run ends

Ctrl-C, `kill`, a closed terminal and an error all end a run the same way: every
process it started is stopped, the records are fetched, and a result is written
that says `interrupted` or carries the error. If the command itself is killed
with `kill -9`, nothing can clean up; then

```bash
scripts/performance-simulation stop runs/<run id>
```

stops the run's services from its folder alone. Every stop, signal, tunnel close,
and folder removal checks the saved identity tokens written when the run started
(`owner_token`, host `boot_id`, saved PID/start time/session, environment owner
tags, and `.perfsim-owner`), and reports `stopped` only after confirming every
service is gone; otherwise it reports failure, preserves state entries and logs,
and never deletes a remote folder or pre-existing parent folder. Left alone,
each service also ends by itself at a time limit set from the template.

After a run the chain's keys and the wallet seeds are deleted from the run
folder. A passing run also deletes the validators' data folders; a failed run
keeps them (several GB for `local-6`) until you delete the folder.

## After a change: is it slower, bigger, heavier?

A time on a shared machine moves between two runs of the same code, so one run
before and one after cannot judge a time. Make two runs of the old code, then
one of the new:

```bash
git checkout main      && scripts/performance-simulation run --build    # before, 1
                          scripts/performance-simulation run            # before, 2
git checkout my-branch && scripts/performance-simulation run --build    # after
scripts/performance-simulation compare runs/<after> runs/<before 1> --old-repeat runs/<before 2>
```

`compare` answers with one of four verdicts (its exit code in brackets):

| Verdict | Meaning |
| --- | --- |
| PASS (0) | every number was judged (including times against a measured spread) and none is worse |
| FAIL (1) | a regression: a number is worse or missing, the new run sent another workload, or the new run itself did not pass |
| NOT DECIDED (3) | no regression, but not enough evidence to judge every number (or the new run had only undecidable own checks). Not a pass, and not a failure: the report says which numbers and why |
| NOT COMPARABLE (4) | different template, size, machine or mode; a failed earlier run; a candidate given as its own reference or one file given twice; a result that does not prove its binaries |

What is judged, and when:

- Block sizes at 1 %, at a vote tuple that every run has (each run's smallest
  block may have kept other votes). Memory at 5 %. A step must have sent the
  same number of transactions in every run.
- A time or a rate only with enough evidence: two or more separate earlier
  runs, at least 40 observations behind the number in every run, and earlier
  runs that agree closely enough (the limit comes to 50 % or less; it is four
  times their spread, read over all their numbers, and at least 10 %).
- Without that evidence a small change is "not enough evidence": the comparison
  is NOT DECIDED and never FAIL or PASS. Only a gross change is a regression
  there: for a median, more than twice the worst earlier median with the new
  run's lower quartile slower than that median; for a p95, more than twice the
  worst earlier p95 with the new run's median slower than that p95; for a rate,
  at or below half the lowest earlier rate.
- A step of several senders has a one-transaction block by chance. Its size is
  judged when every run has one and listed only when not, so it never keeps a
  comparison from PASS. In a step with one sender the block is always there.
- Under ten observations a time is never judged, not even for a gross change:
  its median is one or two observations, and between two runs of one code it
  moves as far as a regression would.

So a comparison of the quick template `local-4-smoke` (2 to 26 observations in
a step) is NOT DECIDED on its times when the code is unchanged, and still
fails on a chain three times slower, a bigger block and a heavier validator.

In `local-6`, every step produces at least 60 transactions, 60 blocks and 59
block gaps, so every time and rate clears the 40-observation minimum and PASS
is structurally reachable (spec, Sections 3, 6.3 and 8.2). `default-25` still
has 10 transactions in its NAV step (from Network Benchmark v1), and
`local-4-smoke` has every step under 40. The headline of a comparison says
how many numbers were judged, how many rows were only listed, and why each
number that could not be judged was not.

A number the earlier runs have and the new one lacks fails. Result loading is
strict: every field comparison reads (build provenance, embedded template,
checks, validators, memory summaries, workloads, counts, and series) is required
and cross-checked on load; anything missing, duplicated, or inconsistent refuses
with a non-zero exit (never PASS), and repeats must be distinct real runs
(distinct `run_id`, `started_utc`, `chain.chain_id`, and `genesis_hash`).

`run --against runs/<before 1> --against runs/<before 2>` makes the comparison
at the end of the run, attaches `comparison` and the final `outcome` to
`result.json` before writing it once atomically, and exits with the comparison
code, so a view that reads result files never observes an intermediate raw PASS.

## How a second person repeats a run

1. Check out the commit named in the earlier result (`build.commit`) and build.
2. Run the same template: `scripts/performance-simulation run --build`.
3. A LOCAL number depends on the machine, so `compare` refuses results from
   another machine. On your own machine make your own earlier runs (the block
   above), then compare those.

## Templates

`scripts/performance-simulation templates` lists them.

| Template | Validators | Mode |
| --- | --- | --- |
| `local-6` | 6 | LOCAL; the default of `run` |
| `local-4-smoke` | 4 | LOCAL; one to two minutes; checks the tool, not the chain |
| `local-4-json-control` | 4 | LOCAL; ten minutes; expected to FAIL: it shows the long-run check catching a slowdown that is known to be there |
| `default-25` | 25 | MACHINES; the default of `run --mode machines` |
| `validators-20`, `validators-30` | 20, 30 | MACHINES |

`--validators N` runs any template at another size.

## Transaction types

Sent: the normal payment (transfer) and the order-book swap. Sent without its
proof check: the NAVCoin reserve proof (on the `ledger-transparent` profile).
Stubbed, each with its reason in every result: the fast payment, governance, the
Solana bridge in and out, and the private payment. They cannot reach a chain
whose validators run the block loop until the loop proposes governance and
shielded batches. Every result and every comparison says in its head how many of
the eight rows were measured.

## MACHINES mode

```bash
scripts/performance-simulation plan --inventory my-hosts.json            # prints every command, contacts nothing
scripts/performance-simulation run --mode machines --inventory my-hosts.json --build
```

The inventory is an ordered list of hosts, one validator per host;
[`inventory.example.json`](inventory.example.json) shows the format. Each host
needs its public SSH host key in `host_key` (what
`ssh-keyscan -t ed25519 <address>` prints after the address); the run pins it
and refuses a machine that answers with another key. The pin is the only place
a key is trusted: the ssh, scp and forward clients read no configuration file,
no system-wide known-hosts file and no connection made outside the run. Before
anything is copied, a read-only preflight checks that every host is reachable,
is a different machine from the others, runs no `postfiat-node` already, and
has the tools, disk and free ports a run needs; every probe must answer, and a
refused host costs no change on any machine. The machines must accept SSH from this one with
a key from your agent, allow the p2p ports between each other, and be throwaway
machines: the run starts a new test chain on them and deletes its folder
afterwards.

**MACHINES mode is written and unit-tested and has not been run on machines.**
Treat its first run as a rehearsal of the tool.

## The samples

[`samples/`](samples/) holds results of LOCAL runs on one machine. They show the
format and are that machine's local reference. They are not the 25-machine
baseline. The spec's Section 8 reads them.

Four runs of the current `local-6` template (60 tx on L0, 60 blocks on L1,
600 blocks on long-run) are in [`samples/local-6-e6f6b7d0/`](samples/local-6-e6f6b7d0/):
three unchanged runs (`ref-1`, `ref-2`, `run-3`, all passing C1–C9 including C6)
and one real injected-slowdown control (`+220 ms/round`, failing comparison
against `[ref-1, ref-2]` across 40 deciding regression rows). Every step meets
the 40-observation floor; demonstrating an unchanged-code PASS remains pending
a quiet-host calibration run (spec, Section 8.2).

Five earlier `local-6` runs (`42e73bcf`, prior step counts): two passed, and
three failed C6 on a late rise of the apply time (8 to 13 % over 600 blocks,
under the step limit of 20 %, with a trend above its limit of 20 % per 1,000
blocks). The sixth file is the JSON-storage positive control, which is meant to
fail C6.

Three runs of `local-4-smoke` of one binary are in
[`samples/smoke/`](samples/smoke/): comparing the third with the first two ends
NOT DECIDED, as the spec's Section 8.1 says.

Four diagnostics, not samples, are in
[`samples/diagnostics/`](samples/diagnostics/). With a new account on every
transfer the apply time climbs by about a tenth per 1,000 blocks over 1,800
blocks; paying existing addresses, it stays flat. The time to make a block
climbs in both long runs: one phase of the proposer's round, the outbox
resume, goes from about 55 ms to about 150 ms at block 1,200. C6 held in all
four. The spec's Section 8.3 reads them.
[`tools/round-phases`](tools/round-phases) prints the median of each phase of
the proposer's round, window by window, for a run folder; its table of the two
long diagnostics is committed beside them.

## Tests

```bash
PYTHONPATH=python python3 -m pytest python/tests/test_performance_simulator.py
```

172 tests, about a minute. No test needs a chain or a remote machine; one
starts an sshd of its own on a loopback port to try a wrong host key against
the real ssh client, and is skipped where the user cannot start one.
