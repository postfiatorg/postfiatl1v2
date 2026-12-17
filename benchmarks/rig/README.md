# Benchmark rig

One command that makes a fresh test network, runs the payment series on it,
collects the results and cleans up. It runs a network on this machine
(`local`) or on rented Vultr machines (`cloud`).

The network has the genesis settings, service flags and timers of the live
test network's r12 release
([runbook](../../ops/testnet-1/r12-fee-v1-reset-runbook.md)). Its chain name
starts with `local-` or `perf-rig-`, and its keys are made for the run and
thrown away. The rig is Python 3 with the standard library only.

## Build once

```sh
cargo build --release --locked -p postfiat-node --bin postfiat-node --features new-devnet-accounts
cargo build --release --locked -p postfiat-rpc-sdk --bin postfiat-root-account --features new-devnet-accounts
(cd benchmarks/rig/genesis-tool && cargo build --release --locked)
npm ci --prefix wallet-proxy
```

`genesis-tool` is a small program of its own. It signs the validator
registrations for a genesis of any size and the council approval that
switches FastPay on. The repository has no other tool for either; the
example `crates/node/examples/validator_profile_network.rs` makes six
validators only. It refuses a chain name without a test prefix.

The series needs Node 22. Pass its path with `--node` if `node` is older.

## Local network

```sh
benchmarks/rig/rig local up --validators 6 --dir /tmp/rig-6    # or 25
benchmarks/rig/rig local run --dir /tmp/rig-6 --count 50
benchmarks/rig/rig local down --dir /tmp/rig-6
```

**A local network proves that the tooling is correct. It does not give
payment times:** every validator shares one processor and there is no
distance between them. Each result folder says so in `meta.json`.

`up` starts, as child processes in one process group, a signer, a validator
and an RPC service for each validator, plus the wallet proxy. All listen on
127.0.0.1, on a free block of ports between 23000 and 32000. All state is
under `--dir` (default: a new folder under `/tmp`), apart from one small
file that keeps two networks off the same ports
(`~/.local/state/perf-rig/local-ports.json`). It then funds six pairs of
fresh test wallets from the genesis account.

`run` runs, through `benchmarks/feature-payments/run`:

| Folder | Series |
| --- | --- |
| `payments` | `--count` normal payments and `--count` FastPay payments, one at a time |
| `five-at-once` | `--count` normal payments over five lanes that run together, one wallet pair each |
| `empty-rounds` | `--count` empty blocks on the idle chain, with the same phase split as a payment round |

If a benchmark process fails, the rig runs it again in the same folder, up
to three times; that is how the benchmark resumes. `meta.json` counts the
attempts of each series, and a series that still fails makes `run` exit
non-zero.

`down` stops the recorded process group and nothing else. It never looks a
process up by name. The folder and its results stay.

Useful options on `up`: `--validator-env KEY=VALUE` and `--proxy-env
KEY=VALUE` (repeatable) pass a test-only switch to every validator or to the
proxy; `--heartbeat-ms` changes the idle time before an empty block.

**How long a series takes.** The production heartbeat is 60 s. A FastPay
payment spends the change of the one before it, and the benchmark waits for
that change to be in a block first. On an idle chain that block is the next
empty one, so each FastPay payment after the first, and each empty round,
takes about one heartbeat. Fifty of each at 60 s is close to two hours.
`--heartbeat-ms 5000` shortens the wait and is recorded in `meta.json`.

## Rented machines

```sh
benchmarks/rig/rig cloud plan                 # dry run, no key needed
export VULTR_API_KEY=…                        # read from the environment only
benchmarks/rig/rig cloud up                   # rent, start the watchdog, prepare
benchmarks/rig/rig cloud run --builds /builds/old,/builds/new,/builds/old
benchmarks/rig/rig cloud down                 # delete and check the account
benchmarks/rig/rig cloud sweep                # the same clean-up, at any time
```

The layout is 25 validators over New Jersey, Seattle, London, Frankfurt,
Singapore and Tokyo (four or five each), a proxy host and a client in
Frankfurt, and a distant client in Singapore: 28 machines of plan
`vc2-4c-8gb`, about 3 dollars for two hours. `--plan vc2-2c-4gb` and
`--validators 6` or `13` change it.

A build is a folder holding `postfiat-node` and `postfiat-root-account`.
`cloud run` installs each build in turn on the same machines as a fresh
chain, and for each one runs the payments series from the near and the far
client, five-at-once, and the empty rounds. Each client reaches the proxy
through an SSH forwarded port.

### Safety rules

- Every machine gets the tags `perf-rig` and `perf-rig-run-<id>`.
- The rig asks the provider only for machines tagged `perf-rig`, and drops
  any machine in the answer without that tag. The single request that
  deletes a machine refuses an untagged one before it is sent. The rig has
  no request that stops, restarts or changes a machine.
- `cloud up` starts a detached watchdog before the first machine exists. It
  runs `cloud sweep` four hours later, whatever happened to the run.
- `cloud sweep` deletes every `perf-rig` machine, lists the account again
  and exits non-zero while one remains. It then removes the run's access
  key from the provider and from this machine.
- A ledger (`--ledger`, default `~/.local/state/perf-rig/ledger.json`)
  keeps the running total from hourly prices and machine-hours. `cloud up`
  refuses a run whose worst case, all machines alive for the full four
  hours, would take the total past 150 dollars. `--cap` can lower that
  figure. It cannot raise it.
- If the provider refuses the full layout, the rig deletes what it got,
  rents 13 validators and says so in a banner.
- SSH uses a key made for the run. Each machine's firewall admits only the
  run's own machines, and SSH.
- `cloud up` refuses to start while `perf-rig` machines exist or an earlier
  watchdog is still waiting; run `cloud sweep` first. A sweep that finds the
  account clean retires earlier watchdogs.

### Not yet run for real

The provider calls and the SSH steps were written from the provider's
documentation and tested with a mocked provider only. The first rental
should check these assumptions, starting with `--validators 6`:

- listing machines accepts a `tag` filter, 500 to a page, and a `next` cursor;
- creating a machine accepts `tags`, `sshkey_id`, `os_id` and `hostname`, and
  answers with the new machine's `id`; a refusal is an HTTP error status;
- a machine is ready when its `status` is `active` and `main_ip` is set;
- a deleted machine leaves the listing within ten minutes;
- the image is listed as `Ubuntu 24.04 LTS x64`, lets `root` in with the
  registered key, and has `ufw`, `curl` and `systemd-run`;
- the plan list gives an hourly price (else monthly over 672), close to
  5.5 and 2.7 cents;
- the plan is on sale in all six regions. A region without it is refused
  like a full account, and the rig would then try 13 validators;
- a `postfiat-node` built on Ubuntu 24.04 runs on that image;
- machine clocks agree well enough to compare log times across machines.

## Result folder

```
meta.json                 machine facts, build commit, validator count, settings in force, outcome, attempts
payments/                 measurements.jsonl  samples.jsonl  timeline.jsonl  state.json  trace.jsonl
five-at-once/             the same three files for all lanes, and lane-1 … lane-5
empty-rounds/             measurements.jsonl  samples.jsonl  timeline.jsonl
validator-logs/<id>/      transport-validator-events.ndjson  rpc-events.ndjson  loop-events.ndjson
console/                  what each benchmark process printed
```

`measurements.jsonl` and `samples.jsonl` are the payment benchmark's own
files ([format](../feature-payments/README.md)). `timeline.jsonl` has one
line per payment, matched to its sample by transaction `id`, in the shape of
the 17 December folders: the clock time of each step (admitted, shared,
round start, proposal built, certified, block logged, receipt), the
intervals between them, and one entry per validator the payment was copied
to. Times on different machines are comparable only as far as their clocks
agree. A cloud result also has `round-trips.json`, the ping times between
regions, and one folder per build.

## Tests

```sh
python3 -m unittest discover -s benchmarks/rig
```

They need no provider, no network and no key.
