# Public load test repeated on one server and on six machines, and the Cobalt speed-up read

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-31 UTC

## BLUF

I repeated the public load test of [#960](https://github.com/postfiatorg/postfiatl1v2/pull/960) on my server and got the published result: 20 normal payments a second, all final, about 0.56 seconds for the payment in the middle. Then I ran the same validator program on six machines in Europe, the US and Singapore. There the middle was 5.9 seconds and 20 a second was not carried within the two minutes, but all 21,120 payments are in the books exactly once on each of the six validators. No live network was used.

| # | Work | Part on the map | State (14:10 UTC) | What it needs next |
|---|---|---|---|---|
| 1 | The load test of #960 on one server and on six machines | `release-and-ops`, `networking`, `cobalt` | measured: eleven runs on one server, ten on six machines | me: the same run with connections kept open; you: which run comes first |
| 2 | The Cobalt speed-up read, [#962](https://github.com/postfiatorg/postfiatl1v2/pull/962) | `cobalt`, `consensus` | read; both test points taken up; merged | none |
| 3 | Fast payments on the six machines | `fastpay` | measured: 26,100 payments, none missing, none double | you: the question in the private note (private pull request 141) |
| 4 | Small: load tools, table of results, the red checks on main | `release-and-ops`, `wallet-proxy` | private pull requests 127 and 128 open; [#959](https://github.com/postfiatorg/postfiatl1v2/pull/959) open | you: the merges |

## Current state

I read and changed nothing on `postfiat-testnet-1` today. All runs used fresh test chains with test keys.

### 1. `release-and-ops`, `networking`, `cobalt`: the public load test, repeated (Network P0s, performance)

`Task: task_c75456b68e8e2bd195d8bcd4af44210d`

**Tested commits.** Main at `8287d3884`, and `82ada8a9`, the author's own commit, with only the test file added. The published numbers are in the [evidence of 30 December](../evidence/cobalt-v2-load-2026-12-30.md).

**One server.** I ran the test unchanged, eleven times. Six validators shared one server with 16 processor threads and 30 GiB of memory. Each run offers payments for 125 seconds. Files were in memory and Cobalt was off unless the table says otherwise. Times are in seconds, from sending to final.

| One server | Offered a second | Final / offered | Middle, mine / published | 95th, mine / published | Time between blocks (middle) |
|---|---:|---:|---:|---:|---:|
| `82ada8a9` | 20 | 2,500 / 2,500 | 0.573 / 0.538 | 2.634 / 2.665 | 0.236 |
| `8287d3884`, three runs | 20 | 2,500 / 2,500 each | 0.599, 0.561, 0.528 / 0.538 | 2.739, 2.487, 2.178 / 2.665 | 0.245, 0.234, 0.223 |
| `82ada8a9` | 5 | 625 / 625 | 0.389 / 0.339 | 0.914 / 0.522 | 0.223 |
| `8287d3884` | 5 | 625 / 625 | 0.382 / 0.339 | 0.836 / 0.522 | 0.220 |
| `82ada8a9` | 1 | 125 / 125 | 0.267 / 0.238 | 0.332 / 0.293 | 1.002 |
| `8287d3884` | 1 | 125 / 125 | 0.430 / 0.238 | 0.488 / 0.293 | 0.997 |
| `8287d3884`, Cobalt on, quiet | 20 | 2,500 / 2,500 | 0.573 / 0.580 | 2.742 / 2.750 | 0.245 |
| `8287d3884`, Cobalt on, with amendments | 20 | 2,500 / 2,500 | 0.575 / 0.530 | 2.740 / 2.376 | 0.234 |
| `8287d3884`, files on the real disk | 20 | 2,500 / 2,500 | 0.973 / not published | 3.499 / not published | 0.374 |

- **The published numbers repeat.** I count a number as repeated when it is within a fifth of the published one. At 20 a second, with files in memory, the middle and the processor time for each payment are within it in every run. One result did not repeat: main at 1 a second, 0.430 against 0.238 seconds. It is a single run, so I cannot say why. The 95th at 5 a second was also higher than published.
- **What this test leaves out:** its clock starts when a sender is free, so the time a payment waits to be sent is not counted. It also does not compare the books of the six validators. My runs on six machines do both.

**Six machines.** One validator ran on each of six rented test machines in Falkenstein, Nuremberg, Helsinki, Ashburn, Hillsboro and Singapore. Each machine had 4 dedicated processors and 16 GB of memory, was closed to the outside and used test keys. The validator program was the same, main at `8287d3884`. I changed only the test, so that it can run across machines. Its settings stayed: the older ledger, 120 wallets, 32 senders that each wait for their reply, no wallet server, and Cobalt off unless the table says otherwise. Each of the ten runs offered payments for 120 seconds. Times are in seconds.

| Six machines, `8287d3884` | Offered a second | Payments offered | Final by 120 s | Final in the end | Middle from sending | 95th from sending | Time between blocks (middle) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Base | 1 | 120 | 116 | 120 | 4.401 | 6.927 | 2.316 |
| Base | 5 | 600 | 538 | 600 | 5.916 | 14.607 | 2.577 |
| Base, first run | 20 | 2,400 | 562 | 2,400 | 5.867 | 14.570 | 2.567 |
| Base, second run | 20 | 2,400 | 538 | 2,400 | 5.929 | 14.984 | 2.565 |
| Base, third run | 20 | 2,400 | 561 | 2,400 | 5.876 | 14.447 | 2.555 |
| Base | 30 | 3,600 | 551 | 3,600 | 5.872 | 14.965 | 2.573 |
| Cobalt on, quiet | 20 | 2,400 | 531 | 2,400 | 6.119 | 14.648 | 2.581 |
| Cobalt on, two amendments | 20 | 2,400 | 539 | 2,400 | 5.994 | 15.005 | 2.550 |
| Singapore's validator off | 20 | 2,400 | 341 | 2,400 | 6.864 | 22.393 | 2.852 |
| Files on disk | 20 | 2,400 | 536 | 2,400 | 6.291 | 14.569 | 2.605 |

- **20 a second was not carried in the two minutes.** 538 to 562 of 2,400 payments were final by then. All became final later, after 516 to 544 seconds.
- **This is not the highest rate of the network.** Each of the 32 senders waits for its reply before it sends again. When a reply takes about six seconds, 32 senders cannot send more than about five payments a second, so the rest wait in the test itself. Counted from the moment a payment was due, the middle at 20 a second was 191 to 198 seconds.
- **Exactly once.** After every run I stopped all validators and looked for every payment in the books of each one. All 21,120 payments of the ten runs are there exactly once on each of the six. None was refused, lost or double, and all six books were equal every time.
- **The machines were not busy.** The busiest one, Singapore, used about 12% of its processors on average in the three base runs at 20 a second. **What the comparison cannot say:** how much of the extra time is distance and how much is the opening of connections. My set-up opened a fresh encrypted link for each connection between validators. The hardware was also different. The runs with Cobalt on, with one validator off and with files on disk were made once each.
- **What was not run:** a burst of 200 wallets, the gateway, the root-account profile and the ledger by key, a million accounts, connections kept open, and more than six validators. No live network was used in any of these runs.

### 2. `cobalt`, `consensus`: the Cobalt speed-up, #962

`Task: none`. I read [#962](https://github.com/postfiatorg/postfiatl1v2/pull/962) for correctness at `699f10777`. I did not run it.

- **No needed signature check is skipped** on the paths I traced. After a restart the stored proofs, CHECKs and signed views are checked again.
- **Two tests did not fully test what they name.** I left both points in [a comment](https://github.com/postfiatorg/postfiatl1v2/pull/962#issuecomment-8249932284). The author took both up in `a4ce6d286`, and #962 was merged today at 11:58 UTC. I did not read the commits after `699f10777` in full. Two more observations are in the private note (private pull request 141).

### 3. `fastpay`: fast payments on the six machines

`Task: none`. I ran the FastPay v2 build of 30 December on the same six machines, before the load test of block 1. These are the counts of eight runs:

| Runs | Sent | Settled with five receipts | Found exactly once on each of the six validators | Missing | Double |
|---|---:|---:|---:|---:|---:|
| Two steady runs | 19,800 | 19,800 | 19,800 | 0 | 0 |
| Six bursts | 6,300 | 5,998 | 6,300 | 0 | 0 |

- The other 302 payments are in the blocks too, so they are settled by FPAY-15 in [FastPay v2](../specs/fastpay-v2.md). 90 normal payments sent during one of the bursts were all settled, each exactly once on all six.
- Five of the six bursts ran on a test copy with one setting changed. The times, the length of the waiting line and the change of the day are in the private note (private pull request 141).

### 4. `release-and-ops`, `wallet-proxy`: small things

- **Load tools and table of results:** the tools now stand in one pull request on master of the private repository, private pull request 127, and the older one is closed. `Task: task_f734d8fd842c1ab6db424fca88c4ac72`. The table of results is updated with the runs of 30 and 31 December in private pull request 128. `Task: none`
- **Main has two red checks:** the known lane export identity (`build-lane-export-identity`), and the dependency audit of the wallet server (`wallet-and-proxy`), for which [#959](https://github.com/postfiatorg/postfiatl1v2/pull/959) is open.

### Your handoff of today, one by one

There was none today. This handoff answers the load plan and the stand-up of 30 December.

## Next decision or action

Mine, in order:

1. The same six-machine run with connections kept open, to separate distance from the opening of connections.
2. The same test with one sender for each payment, to find the rate the network can carry.
3. Read the newest Cobalt changes. They replace the older steps, 5B and after, which I had planned to read and did not.

Only you can do:

1. Say which run comes first on the six machines (first asked 31 December). I lean to the one with connections kept open.
2. Answer the question on fast payments in the private note, the waiting line against the change of the day (first asked 31 December).
3. Merge private pull requests 127 and 128 (first asked 31 December).

Still open from before: two of the questions in private pull request 102 and the one on [#936](https://github.com/postfiatorg/postfiatl1v2/pull/936) (30 Dec); which version has to pass the hour on 25 validators, which changes a person must review, and whether our pull requests still go to the public repository (28 Dec); private pull requests 47, 49 to 52 and 54 (23 Dec); the checklist's four decisions (21 Dec); the submission limit per account (18 Dec); starting with few validators (17 Dec); 300 s for catching up and the 22 runbook points (16 Dec); a way to load results into the map (14 Dec).

## References

- My previous handoff: [30 December](2026-12-30___dravlic__fastpay_v2_load_check_on_six_machines_cobalt_repair_checked_and_sui_fast_path.md). The load test: [#960](https://github.com/postfiatorg/postfiatl1v2/pull/960), its [evidence](../evidence/cobalt-v2-load-2026-12-30.md), its [test file](https://github.com/postfiatorg/postfiatl1v2/blob/8287d3884/crates/node/tests/cobalt_v2_load_benchmark.rs) and the [published result files](https://github.com/postfiatorg/postfiatl1v2/tree/8287d3884/benchmarks/cobalt-v2-load-2026-12-30).

## Not checked

- **Load test:** everything under "What was not run" in block 1, the highest rate with more senders, and each payment on all six books in the runs on one server.
- **Cobalt:** I ran no code of #962. The older steps, 5B and after, are unread. **Fast payments:** the highest steady rate, and more than six validators.

## On the map

Checked on 31 December at 14:09 UTC. The four pull requests this handoff names show on the map with their parts: #960 under `validator-service`, #962 under `cobalt`, `validator-service` and `execution-and-state`, #959 under `wallet-proxy`, #936 under `cobalt`, `networking` and others. None of them cites a task. My own work of today is this handoff, which carries its task line, and pull requests in the private repository, which the public feed does not show.
