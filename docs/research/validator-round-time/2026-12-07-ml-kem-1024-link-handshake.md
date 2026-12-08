# The ML-KEM-1024 link handshake between validators, 7 December 2026

**Question.** How many bytes and how much time does the ML-KEM-1024 handshake of
validator links on the root-key profile cost, against the links used before it?

**Answer.** The hello and the reply are 62,036 B and 62,033 B, of which the
ML-KEM-1024 parts are 1,568 B each, and a full handshake takes a median of
1,398 ms on one machine. Almost all of the size and the time is the
SLH-DSA-SHA2-256s signature on each message, not the key exchange.

## What was measured

- **Code:** `main` at `044fc9791` (#568 merged as `1d01597dc`), release build of
  `postfiat-node` with the cargo feature `new-devnet-accounts`. The handshake is
  `initiate` and `accept` in `crates/node/src/transport_session.rs`.
- **Machine:** one cloud server, AMD EPYC (Genoa), 16 vCPUs, 30 GiB memory, Ubuntu
  26.04. Both sides in one process, messages passed in memory: the numbers are
  compute and bytes only, with no network.
- **Load:** 1-minute load 2.13 before and 1.27 after, no `rustc` running.
- **Runs:** 200 full handshakes between two validators of a root-key test chain
  (the fixture of `examples/validator_profile_network`), calling the real
  functions, including their key-file and registry reads. The link before #568 was
  measured the same way, 200 runs each, on a default-profile test chain.
- This is not the "target transport" of the signature sprint plan, which means
  validators on separate machines over a real network.

## Numbers

| Message | Bytes on the wire | Key exchange part | Signature |
| --- | --- | --- | --- |
| Hello, initiator to responder | 62,036 | ML-KEM-1024 public key, 1,568 B | SLH-DSA-SHA2-256s, 29,792 B (59,848 B as hex JSON) |
| Reply, responder to initiator | 62,033 | ML-KEM-1024 ciphertext, 1,568 B | SLH-DSA-SHA2-256s, 29,792 B (59,848 B as hex JSON) |

| Measure, 200 runs | Median | 90th percentile | Min / max |
| --- | --- | --- | --- |
| Full handshake, root-key profile | 1,397.95 ms | 1,488.59 ms | 1,300.56 / 1,642.51 ms |
| One SLH-DSA-SHA2-256s sign (50 runs) | 656.29 ms | 685.31 ms | |
| Before #568: loopback TCP connect and accept | 0.041 ms | 0.065 ms | |
| Before #568: sign one request (ML-DSA-65, with key-file read) | 1.036 ms | 1.845 ms | |
| Before #568: verify one request | 0.291 ms | 0.362 ms | |

- The two SLH signatures, made one after the other, are 1,312.58 ms of the
  1,397.95 ms (94 %). The key exchange, the two SLH verifies (0.78 ms each) and the
  JSON are the rest.
- SLH-DSA-SHA2-256s is the only link scheme the code accepts
  (`transport_protocol.rs:200`, `:217`).
- Before #568 a link had no handshake: plain TCP, and every request carried its own
  ML-DSA-65 signature block of 10,650 B. On the root-key profile the requests after
  the handshake travel encrypted with AES-GCM (16-byte tag) and base64, about 4/3
  of their size.
- A session lives as long as its connection (see the
  [round time record](2026-12-07-root-key-profile-round-time.md)): a running
  validator pays the handshake again only when a connection closes.

## How to repeat

There is no command in the repository yet. The numbers came from a local,
uncommitted test inside the `tests` module of `transport_session.rs` that calls
`initiate` and `accept` 200 times on two validators' data folders of a root-key test
chain, and times the default profile's request signing the same way. It was run with:

```
CARGO_TARGET_DIR=target-profile cargo test --locked --release -p postfiat-node --features new-devnet-accounts --bin postfiat-node p3_handshake_bench -- --ignored --nocapture --test-threads=1
```

Adding such a test, ignored by default, would make this repeatable.

## Not measured

- Separate machines: the round trip and the transfer of about 124 KB per handshake
  come on top of the 1.4 s.
- Other link signature schemes: the code allows only one.
- How often a long-running validator handshakes in practice.

## Links

- [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568): the link session and
  the root-key profile.
- [Signature sprint plan](../../status/signature-sprint-plan.md), item O12: it
  prefers ML-KEM-1024 for new-chain validator links, subject to a check of the
  handshake's size and latency on the target transport. This record is the size
  and the compute time; the target transport is still open.
- [Round time of the root-key validator profile, 7 December 2026](2026-12-07-root-key-profile-round-time.md).
