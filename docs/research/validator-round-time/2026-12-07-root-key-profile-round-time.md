# Round time of the root-key validator profile and where it goes, 7 December 2026

**Question.** How long does one certified round take on the root-key validator
profile of #568 against the default profile, and which steps take the time?

**Answer.** With six validators on one machine, the median round is 524 ms on the
default profile and 3,733 ms on the root-key profile. The largest share, 1,586 ms
(43 %), is the link handshake before the first vote request, which makes two
SLH-DSA-SHA2-256s signatures one after the other; all ML-DSA-87 work in a round is
about 0.1 s.

## What was measured

- **Code:** `main` at `044fc9791` (#568 merged as `1d01597dc`). Release builds of
  `postfiat-node`: the default profile, and the root-key profile with the cargo
  feature `new-devnet-accounts`.
- **Machine:** one cloud server, AMD EPYC (Genoa), 16 vCPUs, 30 GiB memory, Ubuntu
  26.04. All six validators on this one machine over loopback, so network time is
  near zero: the numbers are compute, local disk and loopback only.
- **What a round is:** the round that #568's description reports ("Three complete
  local heartbeat rounds gave medians of 964 ms and 5,193 ms"). It comes from
  `scripts/devnet-validator-profile-check` without `--rehearse`: heights 1 to 3, a
  heartbeat batch each, each run as one `transport-peer-certified-batch-round`
  process on validator `h % 6`, timed by the script. One round runs from process
  start through the proposal, prepare and precommit votes from the five peers, the
  commit, the local apply and the certified send to the five peers. It is not the
  time from one block to the next on a running chain. No timer sets it: no retry
  or timeout fired, and both profiles have the same timer settings. The source is
  certain to the byte: the precommit vote set is 19,938 B on the default profile
  and 27,846 B on the root-key profile, as in the description.
- **Load:** other work shared the machine. The 1-minute load, the count of running
  `rustc` processes and the top CPU users were recorded before and after each run.
  The medians use the two low-load runs per profile (1-minute load 1.25 to 2.97,
  no `rustc`), six rounds per profile, each run on a fresh chain. A first run at
  load 3.9 to 6.25 (medians 554 ms and 3,579 ms) is not used.
- **Where the time goes:** the round command's own stage timings, the median per
  stage over the same six rounds. Signature counts come from one extra run with a
  local, uncommitted log of every sign and verify call.

## Numbers

Round time, ms:

| Run | Height 1 | Height 2 | Height 3 |
| --- | --- | --- | --- |
| Default, run 2 | 523.25 | 507.08 | 608.49 |
| Default, run 3 | 648.05 | 524.92 | 512.01 |
| Root-key, run 2 | 3,551.44 | 3,854.55 | 3,806.97 |
| Root-key, run 3 | 3,536.70 | 3,717.06 | 3,749.13 |
| **Median of six** | default **524.08** | root-key **3,733.09** | 7.1 times |

#568's description gave 964 ms and 5,193 ms (5.4 times) on another machine under
unknown load.

Stage medians, ms:

| Stage | Default | Root-key |
| --- | --- | --- |
| Whole round (the command's own timer) | 515.37 | 3,722.67 |
| Prepare vote requests | 91.37 | 1,945.28 |
| of which dial and link handshake, median peer | 0.10 | 1,585.65 |
| Certified sends to the five peers | 124.37 | 518.32 |
| Precommit votes | 94.12 | 410.39 |
| Local apply | 44.25 | 246.73 |
| Proposal | 72.44 | 214.33 |
| Local vote | 54.26 | 122.55 |
| Prepare QC, precommit QC, assembly and write | 40.01 | 146.66 |
| Setup | 1.54 | 62.90 |

The three largest shares on the root-key profile, together 67.5 % of the round:
the link handshake 1,585.65 ms (42.6 %), the certified sends 518.32 ms (13.9 %)
and the precommit votes 410.39 ms (11.0 %).

One signature, single thread, 50 runs, a 1,001-byte message (the length of a
precommit vote's signed message):

| Scheme | Signature | Sign, median | Verify, median |
| --- | --- | --- | --- |
| ML-DSA-65 (default profile votes) | 3,309 B | 0.544 ms | 0.188 ms |
| ML-DSA-87 (root-key profile votes) | 4,627 B | 0.609 ms | 0.297 ms |
| SLH-DSA-SHA2-256s (root-key profile link) | 29,792 B | 656.291 ms | 0.778 ms |

- On the root-key profile the proposer signs 1 block proposal, 1 consensus
  proposal, 2 votes and 5 link handshakes per round and verifies 252 consensus
  votes (the same five or six certificate signatures, checked again in several
  steps, one after another: `consensus_v2.rs:818`, `:1017`). The 252 checks cost
  87.04 ms of CPU on the root-key profile and 57.86 ms on the default.
- Requests to the five peers go out in parallel, one thread per peer
  (`transport_runtime.rs:6626`, `:5405`, `:7136`). The handshake runs inside each
  peer's thread before its first request. No step is parallel on one profile and
  serial on the other.
- A link session is kept for the life of the process (`transport_runtime.rs:4950`)
  and reused by the later requests of the same round. Each measured round is a new
  process, so each round paid one handshake per peer. The validator service closes
  a connection after 10 s without a request or after 4,096 requests
  (`main_parts/cli_dispatch.rs:368`, `:386`). The handshake's own numbers are in
  [the handshake record](2026-12-07-ml-kem-1024-link-handshake.md).
- Outside the handshake, the other steps are 2 to 40 times slower on the root-key
  profile (for example a peer's proposal rebuild, 61.38 ms against 4.87 ms), while
  their signature work is small. The cause is not measured. One candidate: the
  root-key genesis file is 805,472 B against 292 B, and many steps read and hash it.

## How to repeat

Round times, from the repository root:

```
cargo build --locked --release -p postfiat-node --bin postfiat-node
CARGO_TARGET_DIR=target-profile cargo build --locked --release -p postfiat-node --features new-devnet-accounts --bin postfiat-node --example validator_profile_network
target-profile/release/examples/validator_profile_network <fixture-dir>
scripts/devnet-validator-profile-check --binary target/release/postfiat-node --work-dir <work-dir>
scripts/devnet-validator-profile-check --binary target-profile/release/postfiat-node --work-dir <work-dir> --fixture-dir <fixture-dir>
```

The script prints `height kind ms root` per round. Missing from the repository: the
script does not keep the round command's stage report (the
`postfiat-transport-peer-certified-batch-round-v1` JSON with its `timings`), so the
stage table needs a local change that saves it. There is no signature bench in the
repository; the table above came from a small local example in
`crates/crypto_provider` that calls the provider's sign and verify 50 times per
scheme. The signature counts came from a local log of every sign and verify call.
None of these local changes was committed.

## Not measured

- Validators on separate machines: round trips, bandwidth, loss.
- A long-running chain: the time from one block to the next, with link sessions
  kept between rounds. Subtracting the handshake from the measured round gives about
  2.1 s; that is arithmetic, not a measurement.
- The cause of the slower non-signing steps on the root-key profile.
- More than three heights per run, and more than six validators.

## Links

- [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568): the root-key
  validator profile and the round figures in its description.
- [The ML-KEM-1024 link handshake, 7 December 2026](2026-12-07-ml-kem-1024-link-handshake.md):
  the handshake's size and time.
- [16, 25 and 35 validators on separate machines, 4 December 2026](../validator-set-size/2026-12-04-16-25-35-validators-on-separate-machines.md):
  the proposer's round on separate machines, default profile.
