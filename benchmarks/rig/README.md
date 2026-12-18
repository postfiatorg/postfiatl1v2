# Benchmark rig

One command that makes a fresh test network, runs the payment series on it,
collects the results and cleans up. It runs a network on this machine
(`local`) or on rented Vultr machines (`cloud`).

The network has the genesis settings, service flags and timers of the live
test network's r12 release
([runbook](../../ops/testnet-1/r12-fee-v1-reset-runbook.md)). Its chain name
starts with `local-` or `perf-rig-`, and its keys are made for the run and
deleted with it. The rig is Python 3.11 or later with the standard library
only, on Linux.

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
(`~/.local/state/perf-rig/local-ports.json`). It then funds seven pairs of
fresh test wallets from the genesis account. Each validator admits 16
submissions a minute from one address, so the funding is spread over the
validators and kept to eight a minute each.

`run` runs, through `benchmarks/feature-payments/run`:

| Folder | Series |
| --- | --- |
| `payments` | `--count` normal payments and `--count` FastPay payments, one at a time |
| `five-at-once` | `--count` normal payments over five lanes that run together, one wallet pair each |
| `empty-rounds` | `--count` empty blocks on the idle chain, with the same phase split as a payment round. Only distinct rounds with a logged round time count; fewer than `--count` is a failure |

`--count` must be at least 1. The benchmark sends the same number of
payments in every deposit-and-withdrawal cycle, so the rig uses the largest
cycle size up to ten that divides `--count` exactly: 50 is five cycles of
ten, 25 is five of five, 13 is thirteen of one.

If a benchmark process exits with anything but zero, the rig waits 30 s
and runs it again in the same folder, up to eight times in all; that is how
the benchmark resumes. On a slow network the usual cause is a read that ran
ahead of a validator, which the wait cures.
`meta.json` counts the attempts of each series, and a series that still
fails makes `run` exit non-zero. So does a series that confirmed fewer
payments than `--count`, whatever its exit code: the shortfall is printed
and recorded under `short`.

`down` stops the recorded process group and deletes `<dir>/private`. It
never looks a process up by name. Each process is signalled through a
pidfd opened for it, after checking it is the same process and still in the
group; a process for which no pidfd can be opened is skipped and reported.
`down` checks that every process is gone and exits non-zero when one is
not. It refuses a state file that is not for
that folder, names a chain without the `local-` prefix, or holds a process
record without a start time. The folder and its results stay.

Options on `up`: `--validator-env KEY=VALUE` and `--proxy-env KEY=VALUE`
(repeatable) pass a test-only switch to every validator or to the proxy.
`POSTFIAT_VALIDATOR_SEND_TIMERS` is given to each validator's RPC service
as well, which is a separate process and times the wait for the receipt.
With `POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE=1` the validators do not copy
payments to each other, so the rig sends each funding payment to the
validator that proposes the next block, by the node's own
`block-proposer` rule, checked again just before sending. In that mode
five-at-once is not run, and `meta.json` says why under `skipped`: payments
sent together reach one proposer, which keeps all but the first until its
next turn.
They cannot set what the rig sets itself: listen addresses, upstream
addresses, output and readiness paths, the chain name, tokens, or loader
and interpreter settings. `--heartbeat-ms` changes the idle time before an
empty block; the default is the production 60 s.

### The block nudge

A FastPay payment spends the change of the one before it, and the benchmark
waits for that change to be in a block. On an idle chain that block is the
next empty one, 60 s later. So after each FastPay step finishes, the rig
waits `--nudge-delay-ms` (default 8000) and has a third wallet send one
normal payment, which makes a block. The wait is there because of a fault
seen on a local 25-validator network with signed copies: a block made
within a few seconds of a FastPay step, when only the quorum of 17 had yet
taken the step in, left that step out of every later block, and the
benchmark stopped with "FastPay applied but not yet observed in a block".
With no nudge, or with the wait, the step was in the next block. The
nudge starts after the measured clock of that step has stopped; its own
round can still be running when the next step starts. `meta.json` records
`block_nudge` with the nudges attempted and those that succeeded. A nudge
that fails is tried once more; if it fails again its wallet pair is put
aside (a payment that was sent and not resolved cannot be sent again) and
a spare pair takes over. Three pairs are kept for this. When all are used
up the series goes on without nudges and `block_nudge.without_nudges` says
so. A samples file that is not
there yet counts as no rows; one that cannot be read, or a client that
cannot be reached, fails the series. The empty-rounds series still takes one
heartbeat per round.

### Private material

Validator, council, faucet and wallet keys and the proxy token are written
under `<dir>/private` only. `down` deletes that folder whether or not the
stop succeeded, and a failed `up` deletes it too. If it cannot be deleted
the command says so and exits non-zero. A result folder holds no
private key.

## Rented machines

```sh
benchmarks/rig/rig cloud plan                 # dry run, no key needed
benchmarks/rig/rig cloud ledger-init          # once
export VULTR_API_KEY=…                        # read from the environment only
benchmarks/rig/rig cloud up --operator-ip 203.0.113.5
benchmarks/rig/rig cloud run --builds /builds/old,/builds/new,/builds/old
benchmarks/rig/rig cloud down                 # delete and check the account
benchmarks/rig/rig cloud sweep                # the same clean-up, at any time
benchmarks/rig/rig cloud resolve --run ID --none        # or --instance MACHINE_ID
```

The layout is 25 validators over New Jersey, Seattle, London, Frankfurt,
Singapore and Tokyo (four or five each), a proxy host and a client in
Frankfurt, and a distant client in Tokyo: 28 machines of plan
`vc2-4c-8gb`. `--plan vc2-2c-4gb` and `--validators 6` or `13` change it.
`cloud plan` prints an estimate from the plan document's price (about 3
dollars for two hours). `cloud up` uses the provider's own price list and
refuses to start without it.

**Packed layout.** `cloud up --validators 25 --packed` rents nine machines
in place of 28, for an account that may not hold more: one 12-core host in
each region carrying that region's four or five validators, and the proxy
host and the two clients on `--plan`. The host plan is `--host-plan`, or by
default the cheapest plan with enough cores and memory that can be ordered
in every region that day. On a host each validator, with its signer and
its RPC service, runs in its own control group held to two cores of its own
(cores 2i and 2i+1 for the validator in place i) and 4 GB of memory, to
stand for the two-core machines the live validators use. `cloud run
--no-pin-cores` drops the core limit for one build and says so in
`meta.json`. Each validator has its own ports, store, keys, logs and signer
folder. The validators of a host share the host's one overlay address: the
node counts connections by source address and allows an address as many as
it has validators, so a validator dialling out from any other address is
refused as a stranger. `meta.json` records the layout, which
validators share a host, and the cores and memory of each. It also says
what the layout cannot show: validators on one host share one disk, and
validators of the same region have no network distance between them.

`cloud up` first asks the provider, for every machine, whether its plan
can be ordered in its region that day (a plan can be on sale in a region
and out of stock there), and counts the account's machines; it refuses,
before creating anything, a run that would pass `--max-account-machines`
(default 30). If the provider answers
that the account has reached its machine limit, no smaller layout is
tried: the rig sweeps and stops.

A build is a folder holding `postfiat-node` and `postfiat-root-account`.
`cloud run` installs each build in turn on the same machines as a fresh
chain with its own name, and for each one runs the payments series from the
near and the far client, five-at-once, and the empty rounds. It first
estimates the whole schedule, prints the estimate, and refuses a schedule
that does not fit before the watchdog fires. At the production heartbeat,
fifty of everything is about three hours for one build, so three builds
need a smaller `--count`, a shorter `--heartbeat-ms`, or separate rentals.

All rig state is in `~/.local/state/perf-rig`: the lock, the ledger, and
one folder per run.

### FastPay runs

**The live network's TCP settings.** A rented machine starts with the
system defaults; the live validators and proxy do not. At `cloud up`, and
again at every `cloud run`, the rig writes
`/etc/sysctl.d/90-perf-rig-tcp.conf` on every machine
(`net.ipv4.tcp_slow_start_after_idle = 0`, `net.core.default_qdisc = fq`,
`net.ipv4.tcp_congestion_control = bbr`), loads `tcp_bbr`, applies the file
and checks the three values. `cloud run --stock-tcp` puts back the values
the machine came with, for comparison. `meta.json` records `tcp`. The
queue setting takes effect for interfaces made after it; the rig does not
change the queue of the machine's network card.

**Initial windows.** `cloud run --initial-window N` sets the initial send
and receive windows, in segments, on the default route and on the overlay
routes of the proxy host and of every machine that carries a validator,
and checks them with `ip route get` on the overlay route between them, the
route the proxy's requests to the validators take. Without the option the
routes go back to the system's 10. `meta.json` records `initial_windows`.

**Where the proxy is.** `cloud up --proxy-region REGION` (default `fra`)
puts the proxy host and the near client in that region.

**Which series.** `cloud run --series payments-near,payments-far` runs only
the series named (`payments-near`, `payments-far`, `five-at-once`,
`empty-rounds`). `--fastpay-only` makes a payments series run the deposit,
the FastPay payments and the withdrawal of each cycle without the normal
payments (the benchmark's `--step fastpay`). The block nudge stays.

**The durable clock.** `--cert` with `--proxy-env
FASTPAY_CERTIFY_ENABLED=true` times the moment the proxy has stored the
certificate; add `--proxy-env FASTPAY_OUTBOX_WAL_ENABLED=true` for the
proxy's append log. The summary lines print each clock's median: `L1`,
`APPLY` and `CERT`.

**The probe.** The proxy and the benchmark run with `probe.cjs` loaded. It
changes nothing that is sent. On the proxy it writes one line for each
request to a validator: method, validator name, request and reply bytes,
the time to the reply, and whether the connection was new. On a client it
writes the bytes of each write to the proxy. It writes no address, key or
request text. From it the rig writes, per payments series,
`fastpay-validators.jsonl` (for each FastPay payment, each validator's vote
and apply time as the proxy saw it), and for the result folder
`fastpay-regions.json` (medians by region) and `sizes.json` (bytes of one
`owned_sign_v3` and one `owned_apply_v3` request and reply, and bytes a
client writes to the proxy for one payment). The proxy's clock and the
client's are assumed to agree within half a second. The proxy's own logs
are kept in `proxy-logs/` with addresses and its token taken out.

### Safety rules, as the code enforces them

**One operator, one command.** Every cloud command takes one exclusive lock
for its whole run and refuses to start while another holds it. The watchdog
is the one exception. It first writes a mark that retires its run; `cloud
up` checks that mark and the run's deadline immediately before every
request for a machine and stops if either says stop. If the watchdog cannot
get the lock within a minute it deletes machines only: it settles nothing,
removes no credential and marks nothing clean, and it comes back until it
can finish under the lock.

**Which account.** `cloud up` records a fingerprint of the provider account
and a salted fingerprint of the key. Every sweep first checks that the key
in use maps to the same account and is the same key. If not, it deletes
nothing, settles nothing, keeps the watchdog and exits non-zero.

**Which machines are the rig's.** A machine is the rig's only if its `tags`
are a list of exactly two strings, `perf-rig` and one `perf-rig-run-<id>`.
A label, a similar tag, a third tag or a tag of another type does not
count. The create reply must carry both tags, or the run stops; such a
machine is not provably the rig's, so the rig will not delete it and says
so. A run is finished only when every machine id on record for it, in its
own file and in the ledger, is confirmed gone: missing from the full
listing and answered not-found when looked up by id. A machine that was
created without the tags, lost one or gained a third is never deleted by
the rig; its cost stays open in the ledger, the watchdog stays and every
sweep exits non-zero, loudly, until it is gone. The same is required of a
refused attempt's machines before a fallback starts. Immediately before each delete the rig fetches that
machine again by id and re-checks its tags. The rig has no request that
stops, restarts or changes a machine. Machines to delete are found in the
full account listing by the tag rule above; the provider's own tag filter
is not relied on. Immediately before every SSH command, file copy and
forwarded port, and before the clients' tunnel to the proxy host is set up,
the rig asks the provider again that the address still belongs to the
recorded machine: same id, exactly this run's tags, same address.

**The watchdog.** `cloud up` checks that user lingering is on, copies the
rig's own code into the run's state folder and checks that the copy starts,
so a later change of the checkout cannot break it, and creates a systemd
user timer running that copy, `perf-rig-watchdog-<run>`, for an absolute UTC moment
four hours ahead, and checks that it is active before it reserves money or
asks for a machine. If any of that fails, nothing is rented. When it fires
it runs a sweep that keeps trying, with growing pauses, and survives any
error. It deletes machines even with a missing or damaged ledger or run
record, or when the state folder cannot be written or locked, but it does not call that finished: it stops only after a sweep
that ended with exit code 0, so with a damaged ledger it keeps running
until an operator repairs the ledger and runs `cloud sweep`. It gets the
provider key from a file readable only by the owner. It finishes its own
run only and leaves another run's files and timer alone. A normal sweep
stops a run's timer, and then removes its key file, only after verifying
the account clean.

**What "clean" means.** A sweep deletes the rig's machines and then reads
the full, unfiltered list of the account. It reports clean only when that
list is complete (every page, no repeated page, the count the provider
states), every record is well formed, and none is a rig machine. Anything
else, a machine listed twice included, is a non-zero exit, and the
watchdog stays. Only a plain client-error answer to a create request counts
as a refusal, and a refusal for the account's machine limit is never followed
by the fallback. After a timeout, a server error, a rate limit or a malformed
reply the outcome is unknown: the request stays in the ledger and the
fallback is not tried. No amount of time closes it. The run stays open, the
watchdog stays and every sweep exits non-zero until the operator has looked
at the provider and run `cloud resolve --run <id>` with either `--instance
<machine id>` (the request produced that machine; it stays on the books
until gone) or `--none`. The sweep prints the request's label to help the
search; a label never authorises a deletion. The run's file is rewritten in
one write and rename before each request, with the intent, and after it,
with the outcome and the machine's id.

**Money.** `cloud ledger-init` writes the empty ledger once, and refuses
when run records or results already exist. `cloud up` refuses when the
ledger is missing, fails its checks, does not account for a machine that a
run file names, or holds a settled run without any machine. Money is
counted in whole millionths of a dollar. Prices come from the provider's
plan list: the plan's price, or the region's own where the list gives one. Before the
first machine is asked for, the run's worst case is reserved: six started
hours at each machine's own rate, for the full layout and, where a fallback
is possible, for the 13-validator layout too. The hard cap is 150 dollars.
A run starts only while the total committed plus that reservation stays
within 140, so that a deletion that runs late still ends under the cap; the
money is checked again before a fallback starts. A start that fails before
any machine was asked for withdraws its reservation and always removes its
keys. `--cap` can lower the figure and cannot
raise it. Each machine is written to the ledger before the request for it
is sent, billed from that moment by started hour, and closed only after a
sweep has verified the account clean.

**Failure.** If anything fails in `cloud up` after the watchdog exists, the
rig sweeps at once. If the provider refuses the layout, the rig deletes
what it got, verifies that, rents 13 validators and says so in a banner.
A failed `cloud run` leaves the machines for another attempt; the watchdog
and `cloud down` still apply.

`cloud up` waits 15 minutes of real time for the machines to become active
and names the ones that did not. If `cloud up` itself was interrupted after
the machines were asked for, `cloud resume-up` waits for them again
(`--wait-seconds`, default 1800) and prepares them; it needs the run's
watchdog to be still waiting and sweeps if it fails.

**The key.** Only the provider client and the watchdog unit get
`VULTR_API_KEY`. Every other child process (ssh, scp, node, the benchmark,
the validators, local ones too) gets a short allow-listed environment
without it. Provider error text is stripped of the key and of control
characters before it is printed. A redirect is not followed.

**SSH.** Each run has its own key pair and its own known-hosts file: a
machine's host key is recorded at first contact and a changed key is
refused afterwards. The operator's SSH configuration and agent are not
used. Only checked IPv4 literals reach a command line. The clients get a
second key that can do one thing: open the forwarded port to the proxy's
loopback port. Access keys are removed at the provider by recorded id, and
only while the key under that id still has the recorded fingerprint.

**Overlay.** The node refuses to listen on a public address, so the run's
machines are joined in a WireGuard full mesh, as the live network's
validators are. Each machine gets a private address in `10.213.77.0/24` and
makes its own key, which never leaves it. The topology, the validator and
RPC listeners and the proxy's upstreams use the overlay addresses; the
operator still reaches each machine by SSH on its public address.
`meta.json` records the overlay, and `round-trips.json` holds the ping
times between regions both directly and over the overlay.

**Firewall.** Before any service starts, each machine admits SSH from
`--operator-ip` and from the run's machines only, and the overlay's UDP
port from the run's other machines only. A validator admits its peer port
from the validators' overlay addresses, and its RPC port from the proxy
host's overlay address and its own. Nothing else comes in. The rig then
opens a fresh connection to each machine before it goes on.

**Errors.** A step that fails on a machine prints the last lines of what
it wrote. A service that stops right after it was started, or never
becomes ready, fails its step with the end of its own error log.

**Private material.** Keys for each build are staged in the run's state
folder, never in the result folder, and deleted when that build ends. A
verified sweep deletes the run's SSH keys, key file and staging folder.
Deletion is checked: what could not be deleted is named, the command exits
non-zero, the run stays open and the next sweep tries again. A failure to
remove the access key at the provider does not hold back the local
deletion.
The proxy host and the clients receive a fixed list of files: the proxy's
own modules and installed packages, the wallet's two WASM files and the
payment benchmark.

### Verified by read-only calls on 18 December

These shapes were read from the real provider, with no write, and the code
and the test provider follow them:

- the account call returns `account.name` and `account.email`;
- the machine listing returns `instances` and `meta.total` with
  `meta.links.next`, an opaque cursor that is empty on the last page and is
  sent back as `cursor`. A machine has `id`, `label`, `main_ip`, `status`
  and `tags`, a list of strings. It also has a legacy single `tag`, which
  the rig never reads;
- fetching an unknown machine id answers 404;
- a plan has one `hourly_cost`, the `locations` it is sold in, and a
  `location_cost` object with an `hourly_cost` only for regions whose price
  differs. `vc2-4c-8gb` is 5.5 cents and `vc2-2c-4gb` 2.7 cents an hour,
  both sold in all six regions. `cloud up` refuses a plan not sold in a
  region it needs;
- the image list names `Ubuntu 24.04 LTS x64`;
- an access key has `id`, `name` and `ssh_key`.

### Run for real on 18 December

One rental of six validators, a proxy host and two clients was taken
through `cloud up`, `cloud run` (five of each, from both clients) and
`cloud down`. That confirmed: the create reply carries `id` and `tags`; a
machine is ready at `status` `active` with `main_ip` set; the image lets
`root` in with the registered key and has `ufw`, `curl` and `systemd-run`;
`wireguard-tools` installs on it; the restricted tunnel key is accepted; a
`postfiat-node` built on Ubuntu 24.04 runs there; the watchdog timer was
armed for the recorded moment; deleted machines left the listing and the
sweep verified the account clean.

Not yet exercised on real machines: a provider refusal and the fallback to
13 validators; a create with an unknown outcome and `cloud resolve`; the
watchdog firing on a live run; 13 or 25 validators; more than one build in
a run. Machine clocks are assumed to agree well enough to compare log
times across machines.

## Result folder

```
meta.json                 machine facts, build commit, validator count, settings in force, outcome,
                          attempts, block_nudge
payments/                 measurements.jsonl  samples.jsonl  timeline.jsonl  state.json  trace.jsonl
payments-nudges/          one small folder per block nudge
five-at-once/             the same three files for all lanes, and lane-1 … lane-5
empty-rounds/             measurements.jsonl  samples.jsonl  timeline.jsonl
validator-logs/<id>/      transport-validator-events.ndjson  rpc-events.ndjson  loop-events.ndjson
                          validator-loop-events.jsonl (the validator loop's own event file)
console/                  what each benchmark process printed
proxy-logs/               the proxy's logs without addresses, and probe.jsonl (cloud runs)
payments-*/fastpay-validators.jsonl, upload.jsonl; fastpay-regions.json; sizes.json (cloud runs)
```

`measurements.jsonl` and `samples.jsonl` are the payment benchmark's own
files ([format](../feature-payments/README.md)). `timeline.jsonl` has one
line per payment, matched to its sample by transaction `id`, in the shape of
the 17 December folders: the clock time of each step (admitted, shared,
round start, proposal built, certified, block logged, receipt), the
intervals between them, and one entry per validator the payment was copied
to. Admission, receipt and the copies are joined by transaction id; the
round by the height and view in the payment's receipt. The share step
carries no id in the logs. It is filled only when exactly one share for the
payment's own height lies between its admission and receipt; otherwise it
is empty and named in the row's `unknown` list. Times on different machines
are comparable only as far as their clocks agree. A cloud result also has
`round-trips.json`, the ping times between regions, and one folder per
build.

## Tests

```sh
python3 -m unittest discover -s benchmarks/rig
```

They need no provider, no rented machine and no key. One test starts a real
systemd user timer against a fake provider on loopback, kills the process
that armed it, and checks that the sweep still runs; it is skipped where no
systemd user manager is available.
