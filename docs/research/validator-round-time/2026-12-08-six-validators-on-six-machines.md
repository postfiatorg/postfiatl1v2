# Six validators on their own loop, on separate machines, 8 December 2026

**Question.** Does the autonomous `transport-validator-node` loop make blocks by
itself on the root-key profile with six validators on separate machines over the
internet, and what do the round and the ML-KEM-1024 link handshake cost there?

**Answer.** Yes: six validators in New York, Amsterdam and Singapore ran for 61
minutes with no operator command and committed 164 blocks, all six on the same tip,
with no stall, view change or restart, and seven did the same for 30 minutes. The
round's median is 15.6 s, mostly the link handshake (9.8 s, 62,036 B and 62,033 B),
paid again in almost every round because a link closes after 10 s idle; without it
the round comes to about 5.7 s (computed).

## What was measured

- **Code:** `main` at `999cfb821`, release build of `postfiat-node` with the cargo
  features `keyed-ledger` and `new-devnet-accounts`; the six-member genesis and keys
  from `examples/validator_profile_network --keyed-testnet`. Each validator runs
  `transport-validator-node` with the file signer and `--heartbeat-ms 5000`
  (main's default is 300,000 ms). No transactions were sent: every block is an empty
  heartbeat block.
- **Run A, one machine:** six validators on 127.0.0.1 of one 16-vCPU server, all
  started at once, 15 minutes.
- **Run B, six machines:** DigitalOcean `s-4vcpu-8gb` (4 shared vCPUs, 8 GB,
  Ubuntu 24.04), two each in New York (nyc1), Amsterdam (ams3) and Singapore
  (sgp1). Round trips: same region under 1 ms, New York-Amsterdam 73-87 ms,
  Amsterdam-Singapore 156-157 ms, New York-Singapore 235-250 ms. Clocks within
  18 ms of each other. Four cold starts of 4 minutes each, then one run of 61
  minutes. Peers dial each other's public addresses over the internet.
- **The listening address:** the node refuses to listen on a public address
  (`transport listener host ... would expose plaintext unauthenticated traffic`,
  `crates/node/src/transport_protocol.rs:2593-2607`, with no override). Each
  validator listened on its machine's private address, and the public port was
  forwarded to it by an `iptables` DNAT rule, behind a firewall that admitted only
  the test machines.
- **The handshake:** packet captures on all six machines for the whole long run
  (`tcpdump`, headers and the first bytes only). A link session is a TCP connect,
  one JSON hello line from the dialer (`postfiat-validator-session-mlkem1024-v1`),
  one JSON reply line from the listener, then sealed requests. Set-up is the time on
  the dialer's capture from SYN to the last reply segment before the dialer's first
  sealed request. 820 complete sessions; five more, opened at the stop, got no reply.
- **Run C, seven machines:** the six of Run B plus a seventh in Amsterdam, one
  start, 30 minutes.
- **The round:** the proposer's own `round_ms` in the loop's `block` events
  (proposal to local certified commit) and its parts.

## Numbers

Round, block interval and errors (heartbeat 5,000 ms in every run):

| | Run A, one machine | Run B, six machines, 61 min |
| --- | --- | --- |
| Blocks committed | 84 in 15.5 min | 164 in 61 min |
| All validators on one tip | yes at height 83 (five of six at 84 when stopped) | yes, height 164 |
| Round, median (p10 / p90) | 5,098 ms (3,783 / 6,152), heights 2-83 | 15,645 ms (14,442 / 17,410) |
| of which vote requests, median | 3,016 ms | 11,137 ms |
| Block interval, median | 10,972 ms | 22,089 ms |
| Stalls, view changes, restarts | 0, 0, 0 | 0, 0, 0 |
| `storage_writer_busy` at start | 5 | 2 |

Cold starts on six machines (all six launched at one instant, no settle wait):

| Start | Result | First commit after launch | `storage_writer_busy` |
| --- | --- | --- | --- |
| 1 | blocks made, all agree | 21.1 s | 3 |
| 2 | blocks made, all agree | 20.5 s | 3 |
| 3 | blocks made, all agree | 19.9 s | 3 |
| 4 | blocks made, all agree | 20.7 s | 2 |

Every `storage_writer_busy` in the cold starts and Run B was a non-fatal loop `tick_error` ("engine restart
recovery is pending") at the moment of the first commit; Run A and Run C each had one more
inside a catch-up reply. None stopped a validator.

Link handshake over the internet (820 sessions):

| Pair | Sessions | Set-up median (p10 / p90) | TCP connect median |
| --- | --- | --- | --- |
| Same region | 164 | 8,844 ms (7,559 / 10,594) | 9 ms |
| Amsterdam-New York | 220 | 9,915 ms (9,182 / 11,299) | 94 ms |
| Amsterdam-Singapore | 218 | 10,025 ms (9,194 / 11,195) | 166 ms |
| New York-Singapore | 218 | 9,791 ms (9,264 / 10,790) | 251 ms |
| All | 820 | 9,799 ms (8,760 / 11,070) | 162 ms |

- Bytes: hello 62,036 B, reply 62,033 B in every session, the same as on one
  machine on 7 December.
- The network's share is at most about 1.5 s (New York-Singapore: connect, the two
  transfers and one round trip inside the listener's wait). The rest is time inside the
  two processes: median 5.1 s on the dialer before its hello, 4.0 s on the listener
  before its reply, less one round trip. On a 16-vCPU server on
  7 December the whole handshake took 1.4 s.
- The listener closes a session 10 s after its last data
  (`TRANSPORT_VALIDATOR_IDLE_CLOSE_MS`, `crates/node/src/main_parts/cli_dispatch.rs:368`).
  A validator proposes every sixth block, about every 130 s, so each proposal opens
  five fresh sessions, and the set-up sits inside its vote requests.

The round without the waits (heartbeat 5,000 ms in every run):

| | Run A, one machine | Run B, six machines | Run C, seven machines |
| --- | --- | --- | --- |
| Round as measured, median (p10 / p90) | 5,108 ms (3,791 / 6,302), all 84 blocks | 15,645 ms (14,442 / 17,410) | 16,736 ms (15,074 / 18,895) |
| Without the link set-up, computed | about 3,700 ms | 5,688 ms (4,777 / 6,476) | 5,738 ms (4,580 / 7,445) |
| After the prepare votes only (certificate, precommit votes, apply, outbox) | 2,314 ms (1,663 / 2,940) | 4,475 ms (4,102 / 4,931) | not computed |

- The heartbeat wait is not inside the round. The proposer waits 5,000 ms after
  the last block and only then starts the round's timer
  (`crates/node/src/validator_loop.rs:1868-1870`, `:2492`, `:2520`). A voter's
  rule of heartbeat minus 10 % (`validator_loop.rs:220`) is a refusal, not a wait,
  and no voter refused in any run (no "minimum voter interval" rejection in any
  event log).
- "Without the link set-up" is the round minus the set-up of the round's
  fourth-fastest session (four peer votes complete the quorum, five of six or five
  of seven), matched from the captures. It is computed, not run; it assumes a kept-open
  session costs nothing more per request. Run A's figure uses the 1,398 ms one-machine
  handshake of 7 December. If sessions were kept open, the voter rule would start to
  matter on the internet: in 6 of Run B's 164 rounds at least one voter would have
  refused, and in 1 round fewer than four peer votes would have been left.
- So the round on these machines is about 15.6 s as run, about 5.7 s without the link
  set-up, and about 4.5 s after the prepare votes alone, against a target of 250 ms.

Seven validators, the profile's cap (Run C, 30 minutes, the six machines plus a
seventh in Amsterdam):

| | Run B, six validators, 61 min | Run C, seven validators, 30 min |
| --- | --- | --- |
| Blocks / all on one tip | 164 / yes, height 164 | 77 / yes, height 77 |
| Round, median (p10 / p90) | 15,645 ms (14,442 / 17,410) | 16,736 ms (15,074 / 18,895) |
| Vote requests, median | 11,137 ms | 12,219 ms |
| Block interval, median | 22,089 ms | 23,402 ms |
| Sessions per proposal / set-up median | 5 / 9,799 ms | 6 / 10,855 ms |
| Stalls, view changes, restarts | 0, 0, 0 | 0, 0, 0 |
| `storage_writer_busy` | 2 | 2 |

The seventh validator adds about 1.1 s to the round, nearly all of it in the vote
requests: one more session to set up per proposal, on the same four vCPUs. The genesis
tool makes exactly six validators (`crates/node/examples/validator_profile_network.rs:82`);
Run C used a local, uncommitted change of that one constant from 6 to 7.

## How to repeat

There is no command in the repository yet. The runs used small shell scripts around
these commands, per validator:

```
validator_profile_network <fixtures> --keyed-testnet <chain-id>
postfiat-node init --genesis-file <fixtures>/genesis.json --data-dir <data> --node-id validator-N ...
postfiat-node topology --genesis-file <fixtures>/genesis.json --hosts ... --base-port 47100 ...
postfiat-node transport-validator-node --unsafe-devnet-file-signer --data-dir <data> \
  --topology topology.json --key-file <data>/validator_keys.json --vote-dir <data>/transport_votes \
  --bind-host <private address> --timeout-ms 30000 --event-log transport-events.jsonl \
  --heartbeat-ms 5000
```

with `POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE` set and the three verifier prewarms
requested (the node refuses the ready file without them, `transport_cli.rs:942`).
The genesis tool makes exactly six validators (`validator_profile_network.rs:82`).
A script in `scripts/` that takes a hosts file would make this repeatable.

## Not measured

- Load: no transactions, so every round waited for the heartbeat; main's default
  heartbeat of 300 s was not run.
- Where the 5 s and 4 s inside the processes go (key generation, SLH-DSA signing or
  checking, or waiting); not profiled. Larger machines were not tried.
- Sessions kept open across rounds; a validator going down and coming back;
  `rpc-serve`; `verify-blocks` replays.
- A validator listening on its own public address: the node refuses it, so a real
  deployment needs a private overlay or an authenticated edge in front.

## Links

- [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568): the root-key profile
  and the ML-KEM-1024 link session.
- [The ML-KEM-1024 link handshake, 7 December 2026](2026-12-07-ml-kem-1024-link-handshake.md)
  and [Round time of the root-key validator profile, 7 December 2026](2026-12-07-root-key-profile-round-time.md):
  the one-machine figures this record carries over the network.
- [Signature sprint plan](../../status/signature-sprint-plan.md), item O12: the
  handshake's size and latency on the target transport.
