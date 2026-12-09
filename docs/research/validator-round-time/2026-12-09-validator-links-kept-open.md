# Validator links kept open across rounds, on six machines, 9 December 2026

**Question.** How much of the six-machine round does the link set-up cost once
validator sessions stay open across rounds, and what does signing the session hello
with the validator's ML-DSA-87 vote key change?

**Answer.** With sessions kept open, the round's median on six validators in New York,
Amsterdam and Singapore falls from 14.3 s (`main`, same machines, same day) to 5.8 s.
In a 35-minute run the six set up 30 sessions in the first two minutes, one per
direction per pair, and none after that; `main` set up 175 in 12 minutes, five for
almost every block. The set-up itself still takes 9.9 s at the median with the
SLH-DSA hello, but it is now paid once. With the hello signed by the ML-DSA-87 vote
key (v2 on all six), a set-up takes 753 ms at the median instead of 9,855 ms, the
hello is 16,750 B instead of 62,036 B, the round's median is 5.6 s, and the first
block comes 11.0 s after the start instead of 20.2 s.

## What was measured

- **Code:** three release builds of `postfiat-node` with the cargo features
  `keyed-ledger` and `new-devnet-accounts`, each run with a fresh genesis from its own
  `examples/validator_profile_network --keyed-testnet`:
  - baseline: `main` at `739d8b859`;
  - keep-open: `e2cefae42`, the first commit of
    [#630](https://github.com/postfiatorg/postfiatl1v2/pull/630) (a connection with an
    established session waits up to 2 h for its next request instead of 10 s; the
    dialer retires a session after 1 h or 4,096 requests);
  - ML-DSA hello: `27ccddd38`, the ML-DSA-87 commit of #630 (hello v2 signed with the
    vote key), run with `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` on all six.

  The binaries on the machines were built from commits `288abea2` and `74115173`.
  Their content is identical to `e2cefae42` and `27ccddd38` in the pull request (an
  empty diff).
- **Machines:** DigitalOcean `s-4vcpu-8gb` (4 shared vCPUs, 8 GB, Ubuntu 24.04), two
  each in New York (nyc1), Amsterdam (ams3) and Singapore (sgp1); the same six machines
  for all three runs, one run after the other. Same size and cities as the
  8 December record, but new machines.
- **Settings:** as on 8 December: `transport-validator-node` with the file signer,
  `--heartbeat-ms 5000` (main's default is 300,000 ms), all six started at one instant,
  verifier prewarms on, each validator listening on its private address with the public
  port forwarded by an `iptables` DNAT rule. No transactions: every block is an empty
  heartbeat block.
- **The round:** the proposer's own `round_ms` in the loop's `block` events (proposal
  to local certified commit) and its logged parts.
- **Link set-ups:** packet captures on all six machines for each whole run; a session
  is timed on the dialer's capture from its SYN to the end of the reply, as on
  8 December. The responders' accepted hellos in the event logs give the same counts.

## Numbers

| | Baseline, `main` | Keep-open | ML-DSA hello |
| --- | --- | --- | --- |
| Run length | 12.3 min | 35.2 min | 30.2 min |
| Blocks | 35 | 169 | 151 |
| All six on one block | yes, height 35 | yes at height 168 (one validator at 169 when stopped) | yes, height 151 |
| Round, median (p10 / p90) | 14,306 ms (13,777 / 15,062) | 5,821 ms (4,776 / 6,892) | 5,589 ms (4,618 / 6,211) |
| Round, min / max | 13,143 / 16,507 ms | 3,982 / 15,495 ms (max: the first rounds, still setting up) | 3,872 / 7,613 ms |
| New block every, median | 20,830 ms | 12,091 ms | 11,995 ms |
| Session set-ups | 175 (5 per block) | 30, the last started at 110.1 s and ended at 119.9 s | 30, the last started at 60.8 s and ended at 61.9 s |
| Set-up time, median | 9,701 ms | 9,855 ms | 753 ms |
| Hello / reply bytes | 62,036 / 62,033 | 62,036 / 62,033 | 16,750 / 16,751 |
| First block after the start | 20.6 s | 20.2 s | 11.0 s |
| View changes, stalls, restarts | 0, 0, 0 | 0, 0, 0 | 0, 0, 0 |
| Voter minimum-interval refusals | 0 | 0 | 0 |

Round parts, median ms:

| | Baseline | Keep-open | ML-DSA hello |
| --- | --- | --- | --- |
| Vote requests (prepare votes) | 11,065 | 1,444 | 1,322 |
| Certificate check | 1,897 | 1,951 | 1,948 |
| Precommit votes | 1,600 | 1,619 | 1,615 |
| Proposal | 491 | 731 | 681 |
| Local apply | 382 | 596 | 564 |

Keeping sessions open removes the set-up from the vote requests (11.1 s to 1.4 s) and
leaves the other parts about the same. The block interval is about the 5 s heartbeat
wait, plus the round, plus the spread of the validators entering the next height
(median 1.5 s, 1.8 s and 1.7 s in the three runs). The three medians add to 20.8 s,
12.6 s and 12.3 s, against 20.8 s, 12.1 s and 12.0 s measured. The sum is exact for
the baseline and 0.3 to 0.5 s too high for the other two, because medians do not add.

Inside a set-up (medians): the TCP connect takes 158 ms in all three runs. With the
SLH-DSA hello the dialer works 5,065 ms before it sends the hello and the listener
3,813 ms before it answers (baseline); with the ML-DSA-87 hello these are 60 ms and
215 ms. Network round trips (8 December pings): New York-Amsterdam 73-87 ms,
Amsterdam-Singapore 156-157 ms, New York-Singapore 235-250 ms. The TCP connect times
measured in these runs are a little higher for the first two pairs: 92 to 95 ms New
York-Amsterdam and 161 to 164 ms Amsterdam-Singapore (New York-Singapore, 248 to
251 ms, is inside the 8 December range). So each voting step still spends at most
about a quarter of a second on the wire.

The keep-open run ended with five validators at height 168 and one at 169, the block
in flight when all six were stopped together; at height 168 all six have the same
block and state root. The ML-DSA run logged one failed proposal, for height 152, also
in flight at the stop; the chain ended at 151 on all six.

## How to repeat

There is no command in the repository yet. Per validator, as on 8 December:

```
validator_profile_network <fixtures> --keyed-testnet <chain-id>
postfiat-node init --genesis-file <fixtures>/genesis.json --data-dir <data> --node-id validator-N ...
postfiat-node topology --genesis-file <fixtures>/genesis.json --hosts ... --base-port 47100 ...
[POSTFIAT_VALIDATOR_SESSION_HELLO=v2] postfiat-node transport-validator-node --unsafe-devnet-file-signer \
  --data-dir <data> --topology topology.json --key-file <data>/validator_keys.json \
  --vote-dir <data>/transport_votes --bind-host <private address> --timeout-ms 30000 \
  --event-log transport-events.jsonl --heartbeat-ms 5000
```

with `POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE` set and the three verifier prewarms
requested. Set-ups are counted from header-only packet captures on the validator ports
and from the `postfiat-validator-session-established-v1` events (keep-open and ML-DSA
builds).

## Not measured

- Load: no transactions were sent, so every block is empty. Main's default heartbeat
  of 300 s, for which the 2 h idle limit is chosen, was not run.
- A validator crashing and coming back while sessions are kept open; a network running
  v1 and v2 hellos side by side; the signer-socket path of the v2 hello (the runs used
  the file signer).
- Where the time inside the round's parts goes (signature checks or the store); not
  profiled.
- Larger or smaller machines; more than six validators; other regions.
- The final code of #630 as a whole: the runs used its first commit and its ML-DSA-87
  commit; the later fixes (TCP keepalive, a resend after a peer key change) were not
  run on the machines.

## Seen in the logs

Every run logged one `storage_writer_busy` error at start-up, and the validators went
on. In the ML-DSA-87 run the logs also show three requests rejected with "missing
newline" and one "Broken pipe" on a vote response, early in the run. No round failed
and no number above changes. I did not look into their cause.

## Links

- [#630](https://github.com/postfiatorg/postfiatl1v2/pull/630): sessions kept open
  across rounds, and the hello signed with the ML-DSA-87 vote key.
- [Six validators on their own loop, on separate machines, 8 December 2026](2026-12-08-six-validators-on-six-machines.md):
  the run this one repeats with the change.
- [The ML-KEM-1024 link handshake, 7 December 2026](2026-12-07-ml-kem-1024-link-handshake.md).
