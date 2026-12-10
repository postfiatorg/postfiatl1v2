# The round after Wave 4A/4B, with a CPU profile, on six and on 25 machines, 10 December 2026

**Question.** How long is a block round on today's `main` and on the commit of the
live release r7, where does the remaining time go, and does a network of 25
validators start and agree?

**Answer.** On six validators in New York, London and Singapore the round's median
is 2.75 s on `main` (84a71dad5) and 4.09 s on fbbf809df (#662, the commit r7 is
built from), on the same machines with the same settings: #666, #667 (Wave 4A) and
#672 (Wave 4B) take 1.33 s off (-33 %). On 9 December the same measurement gave
5.8 s (739d8b859 with sessions kept open, Amsterdam instead of London). A CPU
profile of one validator on `main` shows that about 85 % of its CPU time is
SLH-DSA-SHA2-256s signing: the late attendance vote relay signs one link-key
envelope per peer (five signatures of about 4 s of CPU each, on five threads, every
time the validator's vote missed a block's certificate), and every link opened again
costs two more. The round does not wait for that work in the code, but it shares the
cores: rounds that a validator proposes during such a burst take 4.3-4.8 s instead
of 2.7 s. With the relay sent over the open session and the session hello signed
with the ML-DSA-87 vote key, the six-validator round's median stays at 2.9 s but its
p90 falls from 4.3 s to 3.3 s, the time between blocks at p90 from 17.9 s to 9.8 s,
and the validator's CPU by about 81 %. With 25 validators (#604 on `main`, one validator per machine) the network
starts and all 25 agree, but the round's median is 16.0 s and it slows down over
the run, with the same cause at a larger scale: about 8 validators miss each
certificate and each signs 24 relays. With the session hello signed by the
ML-DSA-87 vote key (#630) the 25-validator round's median falls to 3.6 s and the
first block comes after 12.7 s instead of 90 s, but a slow tail stays (p90 21 s)
while the relay signatures pile up. The change that sends the relay over the open
session, in its first version (before four repairs), also brought the 25-validator
median to 3.6 s, with a tail of its own (p90 15.9 s).

## What was measured

- **Code** (release builds of `postfiat-node`, fresh genesis from each build's own
  `validator_profile_network --keyed-testnet`):
  - six validators: fbbf809df and 84a71dad5, features `keyed-ledger` and
    `new-devnet-accounts`, built with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`
    and `CARGO_PROFILE_RELEASE_STRIP=none` for the profile (line tables only; the
    machine code is that of a plain release build);
  - 25 validators: 289e1e1b1 (the branch of #604 merged with `main`; not merged, its
    reads are not finished), feature `new-devnet-accounts`, with the genesis tool
    changed for the run only: 25 validators, `fastpay_compact_recovery_activation_height
    = 1` (required for more than 7 validators), heartbeat batches with
    `fastpay_compact_filings: true`.
- **Settings:** empty blocks (heartbeat blocks only), heartbeat 5 s, all nodes started
  at one instant, `transport-validator-node`, each node on its own machine, packet
  headers captured for the link set-ups. Same as on 8 and 9 December.
- **Six machines** (DigitalOcean `s-4vcpu-8gb`, 4 vCPU, 8 GB): two in New York (nyc1),
  two in London (lon1), two in Singapore (sgp1). Amsterdam (ams3), used on 8 and
  9 December, lost 4-12 % of packets this morning (also between its own two machines;
  a new Amsterdam machine lost 15-25 %), so London took its place; these loss and
  round-trip figures are as read during the run with ping. Round trip New
  York-London 66-69 ms, London-Singapore and New York-Singapore 150-250 ms. A first
  run of fbbf809df on the Amsterdam layout (16.7 min) was set aside because of the
  packet loss at that site: 42 blocks, 4 view changes, 4 stalls of 91-92 s, round
  median 4,378 ms.
- **25 machines**, one validator each: 10 DigitalOcean `s-4vcpu-8gb` (4 vCPU; New York
  4, London 3, Singapore 3) and 15 Hetzner (Ashburn 5 and Hillsboro 1 `cpx21`, 3
  shared vCPU, 4 GB; Nuremberg 5 and Singapore 4 `ccx13`, 2 dedicated vCPU, 8 GB).
  Hetzner offered its 3-vCPU type only in the US. US 10, Europe 8, Asia 7. The
  Hetzner machines have 2 or 3 cores against 4 at DigitalOcean, so CPU-bound work
  takes longer there.
- **Profile:** validator-0 (New York) during the `main` run, 09:41:55-09:46:55 UTC,
  `perf record -F 199 --call-graph dwarf` on the node process (38,483 samples), with
  per-thread and per-core CPU each second (`pidstat`, `mpstat`) and a 60 s syscall
  summary (`perf trace -s`). Validator-0 proposes every sixth height and votes on the
  others. In the 25-validator run: a 60 s flat sample (`perf record -F 99`, 17,670
  samples) on validator-1 (New York) at 10:32 UTC.

## Numbers

### Six validators, same machines, same settings

| | fbbf809df (r7) | 84a71dad5 (`main`) | 9 Dec, 739d8b859 + sessions kept open (Amsterdam) |
|---|---|---|---|
| run length | 15.3 min | 20.2 min | 35.2 min |
| blocks | 81 | 118 | 169 |
| all agree (block and state root) | yes, height 81 | yes, height 118 | yes, height 168 |
| view changes, stalls | 0, 0 | 0, 0 | 0, 0 |
| round median | 4,085 ms | 2,751.5 ms | 5,821 ms |
| round p10 / p90 | 3,287 / 7,199 | 2,252 / 4,266 | 4,776 / 6,892 |
| round min / max | 2,973 / 15,843 | 1,927 / 15,165 | 3,982 / 15,495 |
| certificate (contains the precommit votes) | 1,794.9 | 1,223.9 | 1,951 |
| precommit votes | 1,466.8 | 1,066.0 | 1,619 |
| prepare vote requests | 1,130.4 | 926.9 | 1,444 |
| proposal | 278.1 | 151.0 | 731 |
| local apply | 229.8 | 168.9 | 596 |
| outbox resume | 74.0 | 39.8 | 71 |
| time between blocks, median / p90 | 10,214 / 14,972 | 8,834.5 / 17,909 | 12,091 / 13,176 |
| first block after start | 18.7 s | 17.8 s | 20.2 s |
| link set-ups that got an answer (started) | 43 (43) | 78 (79) | 30 (30) |
| accepted hellos per responder | 5/5/5/13/10/5 | 5/5/5/21/26/16 | 5 each |

Part medians in ms. The certificate time contains the precommit votes
(`transport_runtime.rs`: the certificate timer wraps the precommit timer), so the
certificate's own work is about 0.16 s on `main`. The time between blocks includes
the 5 s heartbeat wait. Five hellos per responder is one per peer; more means links
were opened again.

### Six validators with the relay change and the ML-DSA-87 hello (run 3)

- `main` (9e06a5f97) with the relay change and its repairs and #630's head merged in
  (4b5411a4e), both settings on. Same cities, size and settings; four of the six
  machines were replaced before that run, so this run is not on exactly the same
  machines as the two above.
- 136 blocks in 20.2 min; all six agree at height 136; no view change, no stall;
  31 link set-ups that got an answer (32 started). Round median 2,877 ms (p10 2,217, p90 3,335, max 11,738); prepare
  vote requests 1,085; certificate 1,260 (precommit 1,088); proposal 147; local apply
  175. Time between blocks median 8.8 s, p90 9.8 s; spread of validators entering a
  height at most 3.2 s (15.3 s on `main`).
- CPU of validator-0 (five minutes, call stacks): 7,433 samples, about 0.12 of a core
  on average (on `main` 38,483, about 0.64): about 81 % less. No SLH-DSA function at
  all. SHA-256 is 57 % of what is left, 54 % of all samples under
  `publication::verify_file` (the store hashing its published files again on reads).
- Against `main` on six: the median did not move (2.88 s against 2.75 s; machines
  differ), the tail did (round p90 3.3 s against 4.3 s; time between blocks p90 9.8 s
  against 17.9 s).

### Where the CPU goes on `main` (validator-0, five minutes)

- SLH-DSA-SHA2-256s signing (`fips205` `ht_sign`, `fors_sign`): about 85 % of all
  CPU samples; SHA-256 compression alone 72 % (self), SHA-512 9 %. Rebuilding the
  SLH-DSA key from its bytes on every signature (`PrivateKey::try_from_bytes` ->
  `slh_keygen_internal`): 5.8 %.
- The caller (from the code at 84a71dad5): `broadcast_own_attendance_after_apply`
  (`crates/node/src/transport_runtime.rs:3090-3138`) sends the validator's own
  attendance vote, when a block's certificate did not count it, to each of the five
  peers on five threads; each `transport_late_vote_relay_request` signs its envelope
  with the link key (`crates/node/src/transport_protocol.rs:195-232`) and opens a
  one-shot connection. A session is closed after any refused request
  (`transport_runtime.rs:2672`), and a new session costs two link-key signatures.
- Shape: about every 60 s a burst of 10-20 s with five threads at about 40 % each
  (2.2 of 4 cores); between bursts under one core, one second of 20-90 % per round.
  Eight groups of five signing threads in five windows in five minutes, after the
  blocks of the two Singapore proposers.
  Rounds validator-0 proposed during a burst: 4.3-4.8 s; outside: about 2.7 s.
- Hashing published store files again (`publication::verify_file`): 6.2 %.
- Disk syncs: fsync and fdatasync together about 100-200 ms of waiting per minute.
- Network: one voting step needs the fifth vote, which from New York comes from
  Singapore, about 0.25 s round trip; two voting steps, so about 0.5 s of the round
  is distance.

### 25 validators (289e1e1b1, 20.7 min)

- 20 blocks; all 25 at height 20 with the same block and state root.
- Round median 15,995 ms (p10 11,948, p90 31,367, max 133,180). Prepare vote
  requests 13,657.7 ms at the median; certificate 1,659.0 (precommit 1,445.1);
  proposal 89.2; local apply 126.8.
- Time between blocks median 22.8 s, p90 108.6 s, max 417.7 s; first block 90.4 s
  after the start; 5 stalls (after heights 1, 12, 18, 19, 20: 90, 103, 418, 161,
  83 s); 8 view changes on every validator; `proposal_failed` "insufficient consensus
  v2 votes" on six proposers.
- Links: 618 set-ups that got an answer (712 started), 456 complete; accepted hellos per responder
  16-50 (24 is one per peer).
- CPU: on validator-1 (New York, 4 vCPU) at 10:32 UTC about 3 of 4 cores busy, 94.6 %
  of it SHA-2 and SLH-DSA. Load averages read once (1, 5, 15 minutes):
  validator-0 14.75 / 9.74 / 4.55 at 10:31, validator-1 16.01 / 13.75 / 7.79 at
  10:32; Hetzner machines 1.8-4.7 (1 minute). No load curve over time was recorded
  in this run.
- Why: 17 of 25 votes make a certificate, so about 8 validators miss each one, and
  each of them signs an attendance relay to 24 peers with SLH-DSA (about 4 s of CPU
  per signature on these machines); each link opened again adds two signatures.

### 25 validators, second run: the attendance relay over the open session (first version)

- Same machines, settings and length; the build of the first 25 run with three
  further commits merged in (binary 412c2c2aa; the parsed link key kept in memory; a session kept
  open after a refused request; the attendance relay sent over the open session,
  setting `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session` on all 25). This was the
  first version; four repairs came after the run (a refusal that could close the
  connection unanswered, a session closed after a "store busy" refusal, its test
  fixture, and the error text), so it measures the change before those repairs.
- 69 blocks in 20.6 min; all 25 agree at height 52; one validator 16 blocks behind
  at the stop (182 accepted hellos). Round median 3,588 ms (p10 2,858, p90 15,903);
  prepare vote requests 1,296 ms; certificate 1,424 (precommit 1,234). Time between
  blocks median 11.1 s, p90 22.3 s; 4 stalls of 74-91 s; 959 link set-ups that
  got an answer in the captures (1,277 started).
- Relay failures on the senders: 180 "returned empty frame" (157 of them from the
  lagging validator), 52 "connection reset" (50 of them relays to it), 59 refusals
  ("store busy" while the receiver saved the same block). A relay that is received
  without a refusal leaves no event in the logs, so the share that arrived is not
  measured; the failures concentrate on one validator.
- CPU on validator-1 (New York) at 6.8 min: about 1.2 of 4 cores busy (60 s,
  6,890 samples at 99 Hz), still 90 % SHA-2 and SLH-DSA, now from the link set-ups.
  Load (1-minute average every 30 s) on the New York machines: bursts to 12-16 every
  3-6 minutes, 0.5-3 between.
- Compared with the first 25 run: 3.6 s against 16.0 s at the median. Most of the
  first run's round was the relay signatures.

### 25 validators, third run: the session hello signed with the ML-DSA-87 vote key

- Same machines, settings and length; the build of the first 25 run with #630's head
  (c72678440, binary b77283a08; the hello signed with the validator's ML-DSA-87 vote key; tested, not
  yet read by a second reader) merged in without any hand edit, and
  `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` on all 25; none of the relay commits.
- 72 blocks in 20.7 min; all 25 agree at height 71 (24 reached 72 before the stop);
  one view change on 24 of the 25 validators, none on the other. First block 12.7 s after the start (first run:
  90.4 s).
- Round median 3,636 ms (p10 2,724, p90 21,296, max 37,638); prepare vote requests
  1,533 ms; certificate 1,506 (precommit 1,276); proposal 198; local apply 138.
  Time between blocks median 10.7 s, p90 34.8 s; 9 stalls of 32-79 s. 2,589 link
  set-ups that got an answer in the captures (2,755 started; sessions still close after any refused request; each
  set-up is now cheap).
- CPU on validator-1 (New York) at 9.5 min: about 1.1 of 4 cores busy (6,741
  samples), 92 % SHA-2 and SLH-DSA, now only from the attendance relay signatures.
  Load (1-minute average every 30 s) on the New York machines rose in waves to
  20-44 and reached 40-81 in the last five minutes: relay threads waiting for the
  cores. Hetzner machines peaked at 2-20.
- So the hello removes the slow start (16.0 s to 3.6 s at the median); the slow
  tail (p90 21 s, the stalls) stays while the relay signatures pile up.

### 25 validators, fourth run: the repaired relay change and the ML-DSA-87 hello together

- Same machines, settings and length; the build of the first 25 run with #630's
  head (c72678440) and the relay change with its repairs merged in (binary 2843a5f92;
  seven commits:
  the parsed link key in memory, sessions kept through refusals, the relay over the
  open session, and four repairs); `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` and
  `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session` on all 25.
- 117 blocks in 20.2 min; all 25 at height 117 with the same block and state root;
  no view change, no stall. First block 8.5 s after the start.
- Round median 3,115 ms (p10 2,210, p90 4,757, max 12,611); prepare vote requests
  944 ms; certificate 1,171 (precommit 958); proposal 241; local apply 144. Time
  between blocks median 10.1 s, p90 12.3 s, max 20.1 s.
- Links: 614 set-ups that got an answer (622 started), all complete. 600 of them are
  the first set-up of each of the 600 directed pairs; 14 are repeats on 11 pairs,
  eight of them at about minute 18 (17.7-18.3 minutes).
- Load (1-minute average every 30 s): at most 1.3-2.2 on the five recorded machines
  (first run: 16 and rising; hello only: up to 81).
- CPU on validator-1 (New York) at 9.5 min: about 0.5 of 4 cores busy (60 s, 2,824
  samples at 99 Hz). No SLH-DSA function and no SHA-512 appears in the sample (both
  were present in every sample taken while SLH-DSA signed); 76 % of the samples are
  SHA-256 compression, whose callers this flat sample did not record. The same code
  on six machines, profiled with call stacks (below), shows that SHA-256 time coming
  from the store's re-hashing of its published files, not from SLH-DSA.
- Relay refusals reported by the senders: 114 "store busy" (108, plus 6 "admit
  failed"; the receiver was saving the same block).

| 25 validators, 20 min each | blocks | round median | round p90 | between blocks, median / p90 | view changes |
|---|---|---|---|---|---|
| 289e1e1b1 | 20 | 16.0 s | 31.4 s | 22.8 s / 108.6 s | 8 |
| + relay change, first version | 69 | 3.6 s | 15.9 s | 11.1 s / 22.3 s | 4-5 |
| + ML-DSA-87 hello only | 72 | 3.6 s | 21.3 s | 10.7 s / 34.8 s | 1 (24 of 25) |
| + repaired relay change and the hello | 117 | 3.1 s | 4.8 s | 10.1 s / 12.3 s | 0 |

## The way from 2.75 s toward 1.5 s

Measured: the shares above and the runs with the two changes. Estimated: every gain
from item 3 on (from the profile, the logs and a reading of the code; none of them is
measured). In the order I would build:

1. Read and merge the relay over the open session (with the session kept through
   refusals and the link key in memory) and the ML-DSA-87 session hello (#630).
   Measured together: on six validators the round's p90 from 4.3 s to 3.3 s, the time
   between blocks at p90 from 17.9 s to 9.8 s, a validator's CPU about 81 % lower;
   on 25 validators the round's median from 16.0 s to 3.1 s with no stall. The
   six-validator median does not move (2.75 s, 2.88 s on partly other machines).
2. Timers for the 0.24 s no timer covers, and a split of local work against waiting
   inside the two voting steps, so that the items below can be measured one by one.
   About 15 lines; changes nothing.
3. Run the block once per round instead of up to three times (reuse the result of
   the vote step for the apply; build the engine's evidence from it instead of a
   second replay): estimated 0.2-0.6 s. 300-500 lines; it drops a second check
   against engine divergence, so it needs a careful read.
4. Prepare the apply while the precommit votes come in: estimated 0.3-0.5 s.
   400-600 lines with crash tests.
5. Build the validator list and context once per height instead of many times:
   estimated 0.06-0.3 s. About 150 lines.
6. Stop re-hashing freshly written store files: now the largest CPU user left (54 % of
   the remaining samples, about 0.07 of a core); estimated up to 0.1 s of the round.
   50-80 lines; changes nothing that is accepted.
7. The voter's minimum interval measured from the block's time: on `main` its
   refusals made the long gaps between blocks; with item 1 those gaps are gone
   (p90 9.8 s), so this waits until they come back.

Items 3-6 together are estimated at 0.6-1.5 s off a round of about 2.8 s, which gives
1.3-2.2 s: 1.5 s is reached only if the estimates hold toward their upper end. The two
voting steps carry about 0.5 s of distance between the cities that no local change
removes.

## How to repeat

As on 8 and 9 December, per validator (the 25-validator genesis needs the profile
tool changed to 25 validators, `fastpay_compact_recovery_activation_height = 1` and
`fastpay_compact_filings: true` for the heartbeat batches):

```
validator_profile_network <fixtures> --keyed-testnet <chain-id>
postfiat-node init --genesis-file <fixtures>/genesis.json --data-dir <data> --node-id validator-N ...
postfiat-node topology --genesis-file <fixtures>/genesis.json --hosts ... --base-port 47100 ...
[POSTFIAT_VALIDATOR_SESSION_HELLO=v2] [POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session] \
postfiat-node transport-validator-node --unsafe-devnet-file-signer \
  --data-dir <data> --topology topology.json --key-file <data>/validator_keys.json \
  --vote-dir <data>/transport_votes --bind-host <private address> --timeout-ms 30000 \
  --event-log transport-events.jsonl --heartbeat-ms 5000
```

The CPU profile: `perf record -F 199 --call-graph dwarf,32768 -p <node pid>` for
300 s, `perf report --no-inline`; per-thread and per-core use with `pidstat -t -u 1`
and `mpstat -P ALL 1`; the 60 s samples with `perf record -F 99 -p <node pid>`.

## Not measured

- Load with payments: all blocks are empty.
- The single-machine comparison of 9 December was not repeated.
- The profile's call stacks were cut above the SLH-DSA library by the unwinder; the
  caller comes from the code, not from the profile.
- The share of the round that is local work against waiting was not split by timers
  inside the voting steps; the round's own timers leave about 0.24 s unattributed.
- The first 25-validator run has no load curve and no full profile.

## Seen in the logs

- `late vote relay ack ... parse failed: missing field request_message_id`: the peer
  answered with a refusal (`storage_writer_busy` during its engine recovery) and the
  sender reads every answer as an acknowledgement; that one attendance vote is lost.
- `storage_writer_busy: engine restart recovery is pending` once or a few times per
  validator at the start of every run, without effect on agreement.
