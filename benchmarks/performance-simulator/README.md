# Performance simulator

The standing performance tool of the Post Fiat L1. One command makes a new test
chain of N validators, loads it with each transaction type that has a sender,
measures it and writes one result file. Run it again after any change (a new
signature type, a new vote format) and compare the two files.

Spec: [`docs/specs/performance-simulator-v1.md`](../../docs/specs/performance-simulator-v1.md).
The benchmark it runs is defined in
[`docs/specs/network-benchmark-v1.md`](../../docs/specs/network-benchmark-v1.md).

## The one command

From a checkout of the commit you want to measure, on Linux, with the
repository's Rust toolchain and Python 3.10 or newer:

```bash
scripts/performance-simulation run --template local-6 --build
```

It builds `postfiat-node` and `postfiat-rpc-sdk` in release mode, starts six
validators as processes on this machine, runs the steps of the template, stops
everything and prints `RESULT PASS` or `RESULT FAIL`. It takes ten to
twenty minutes after the build, depending on the machine. It needs about
2 GB of memory and, while it runs, about 4 GB of disk; it writes only below
`runs/`, and after a passing run it deletes the validators' data folders and
keeps the record (a few megabytes).

The record of the run is `runs/<run id>/`:

| File | What it holds |
| --- | --- |
| `result.json` | the build, the template and every number: the file to keep and to compare |
| `summary.md` | the same numbers as tables |
| `tx.jsonl` | one line per transaction |
| `manifest.json`, `validators/`, `blocks/` | the settings, each validator's event log and samples, one whole block per step |

## How a second person repeats a run

1. Check out the commit named in the earlier result (`build.commit`).
2. Run the same template: `scripts/performance-simulation run --template local-6 --build`.
3. Compare: `scripts/performance-simulation compare runs/<your run> <the earlier result.json>`.

`compare` lists every number of both runs with its change in percent. Block
sizes and memory decide its result; in LOCAL mode times are listed and marked
but decide only with `--gate-times`, for two runs on an idle machine. It refuses
two runs of different templates or sizes, and two LOCAL runs from different
machines: a LOCAL number depends on the machine, so on your own machine first
make your own earlier run (step 2 on the old commit), then the new one, and
compare those two.

## After a change

```bash
git checkout main && scripts/performance-simulation run --template local-6 --build   # before
git checkout my-branch && scripts/performance-simulation run --template local-6 --build   # after
scripts/performance-simulation compare runs/<after> runs/<before>
```

## Templates

`scripts/performance-simulation templates` lists them.

| Template | Validators | Mode |
| --- | --- | --- |
| `default-25` | 25 | MACHINES |
| `validators-20`, `validators-30` | 20, 30 | MACHINES |
| `local-6` | 6 | LOCAL |
| `local-4-smoke` | 4 | LOCAL; one minute; checks the tool, not the chain |
| `local-4-json-control` | 4 | LOCAL; ten minutes; expected to FAIL: it shows the long-run check catching a slowdown that is known to be there |

`--validators N` runs any template at another size.

## Transaction types

Sent: the normal payment (transfer), the order-book swap, and the NAVCoin
reserve proof on the `ledger-transparent` profile (no proof check). Stubbed,
each with its reason in every result: the fast payment, governance, the Solana
bridge in and out, and the private payment. They cannot reach a chain whose
validators run the block loop until the loop proposes governance and shielded
batches.

## MACHINES mode

```bash
scripts/performance-simulation plan --inventory my-hosts.json            # prints every command, contacts nothing
scripts/performance-simulation run --mode machines --inventory my-hosts.json --build
```

The inventory is an ordered list of hosts, one validator per host;
[`inventory.example.json`](inventory.example.json) shows the format. The
machines must accept SSH from this one with a key from your agent, allow the p2p
ports between each other, and be throwaway machines: the run starts a new test
chain on them and deletes its folder afterwards.

**MACHINES mode is written and unit-tested and has not been run on machines.**
Treat its first run as a rehearsal of the tool.

## The sample

[`samples/`](samples/) holds the result of a LOCAL run of `local-6` on
4 December 2026 (`…a1ceaabb5.result.json` with its summary, its transaction
record and the byte account of one of its blocks), the result of an earlier run
of the same template on the same machine (`…bdf79d75d.earlier-run.result.json`),
the result of the positive control, which is meant to fail
(`…json-control.expected-fail.result.json`), and a short run of the smoke steps
at 25 validators on that machine (`…local-25-smoke.result.json`). They show the format
and are that one machine's local reference. They are not the 25-machine
baseline. The machine was shared with other work during both runs; comparing the
two shows how much a time under load moves between two runs of the same code:

```bash
scripts/performance-simulation summary benchmarks/performance-simulator/samples/2026-12-04-local-6-a1ceaabb5.result.json
scripts/performance-simulation compare \
  benchmarks/performance-simulator/samples/2026-12-04-local-6-a1ceaabb5.result.json \
  benchmarks/performance-simulator/samples/2026-12-04-local-6-bdf79d75d.earlier-run.result.json
```

Block sizes and memory repeat between runs on a shared machine. Times under
many senders do not: before a difference in them is blamed on a change, run both
commits on an idle machine, or several times.

## Tests

```bash
PYTHONPATH=python python3 -m pytest python/tests/test_performance_simulator.py
```
