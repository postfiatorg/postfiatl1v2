# Payment latency v1

## 1. Scope, guarantees and trust boundaries

**When can a wallet say the payment is final?** Collect a committee certificate, verify it and wait for the proxy to put it on durable storage. Show **Final (certified)** then. Keep both the recipient's funds and the sender's change unavailable until verified apply quorum. Show **Spendable** only once that quorum and existing spend eligibility checks hold. Use the same durable boundary for HTTP 402 certificate mode. Keep ordinary transfers on certified blocks.

This is the **postfiatl1v2** specification and local implementation contract. No deployment or release pass is asserted. The browser owns signing and independent receipt verification. The proxy owns delivery. The active registry and validators determine authority. Trust the configured validator fleet for majority agreement on registry data and the authenticated proxy for its disk receipt. One proxy disk survives process failure, not permanent media loss. Preserve the original certificate in the wallet until delivery.

The December 16 investigation measured r11 before #783 through Task Node at 15.81 s L1 and 5.95 s APPLY medians (25 each, APPLY maximum 178.76 s). After #783 direct L1 took 4.54 and 5.74 s, direct APPLY 1.37–1.77 s (five, median 1.60 s). Neither small series establishes a distribution. The r8 WAN measured 273.0 ms to votes alone and 563.8 ms to apply. Neither proves durable CERT or predicts r12. Post-fix browser and 25-validator results remain unknown.

## 2. Which rules apply?

**C1. CERT**: starts when the first `owned_sign_v3` request leaves the client. Stops when the client holds a quorum of verified votes from distinct validators **and** the proxy has acknowledged that the certificate is stored durably in its outbox.

**C2. APPLY**: same start. Stops at the `owned_apply_v3` response carrying a quorum of verified, distinct, signed acknowledgements, retries included. This is the clock of the existing release gate ([network benchmark §8](network-benchmark-v1.md#8-what-passes), "FastPay T2 release gate").

**C3. L1**: starts at submission of `mempool_submit_signed_transfer_finality`. Stops at the matching certified block receipt whose result code is *accepted*. A committed block with a rejected receipt is a failure, not a sample.

All three exclude fee quotes, balance polling and, for FastPay, later block anchoring.

**C4. Fix placement before sending.** Direct L0 uses a separate client host in the proxy's region and availability zone on the same private network. Browser L0 uses a signed-in Chromium client on a separate host in Ashburn, Virginia, through the deployed Task Node gateway (baseline Fly iad), navcoin-relay and proxy (baseline EU). Pin and publish host region, zone, machine class, endpoint, path, release, genesis, height range, committee fingerprint, client-to-entry RTT and connection warmth. Freeze one placement per series. Repeat the baseline separately after moving gateway and proxy together. A CDP driver records its own overhead. Do not subtract it. For G8 rotate the receiving validator in separate series and require every receiver to pass.

A gate passes only on a run of at least 50 consecutive sends with zero failed or unverified sends, using nearest-rank percentiles (ranks 25 and 48 of 50). p99 is taken from a second run of 200 sends (rank 198). Report each route, network and committee size separately. Never pool them.

| Gate | Clock, route | p50 | p95 | p99 | Max |
|---|---|---:|---:|---:|---|
| G1 | CERT, direct, `r11` | ≤ 300 ms | ≤ 400 ms | ≤ 500 ms | ≤ 1,000 ms |
| G2 | CERT, Task Node route, `r11` | ≤ 500 ms | ≤ 800 ms | ≤ 1,000 ms | ≤ 1,500 ms |
| G3 | APPLY, direct, `r11` (existing T2 gate) | ≤ 500 ms | ≤ 1,000 ms | ≤ 1,000 ms | every send > 1 s is flagged and its trace kept |
| G4 | APPLY, Task Node route, `r11` | ≤ 500 ms | ≤ 1,000 ms | ≤ 1,500 ms | same flag rule |
| G5 | CERT and APPLY, direct, `r12` candidate, 17 distinct validators | same as G1 and G3 | | | |
| G6 | L1, direct, `r11` | ≤ 3.5 s | ≤ 5.0 s | ≤ 6.5 s | ≤ 8.0 s |
| G7 | L1, Task Node route, `r11` | ≤ 4.0 s | ≤ 5.5 s | ≤ 7.0 s | ≤ 8.5 s |
| G8 | L1 time spent outside the consensus round, any receiving validator | ≤ 400 ms | ≤ 1,000 ms | — | ≤ 2,000 ms |

**G2 is the user-facing promise.** G3 and G4 remain independent release gates. For G8 subtract only the matching round-start-to-certification interval from receiving-validator admission-start-to-certified-response time. Use one monotonic clock on that receiver. Missing or negative intervals invalidate the run. Never subtract unrelated percentile values.

## 3. From a physical floor to a budget

**P1. Measure placement.** The December 16 EU keep-alive RTTs in ms were 1, 1, 192, 192, 230, 230. For r11, k = 5. One committee round costs at least RTT(k) = 230 ms here. Two sequential rounds cost at least 460 ms, leaving 40 ms against 500. Even 60 ms overhead gives 520 ms. Browser and relay hops add time on every client exchange. For r12 use k = 17 with unknown RTT(17). Measure 50 warm probes per validator per candidate, publish each median and tail and sort medians. Choose the lowest kth median, breaking ties by browser RTT. Require 2 × RTT(k) + 60 ms ≤ 500 ms **and** sufficient space for actual overhead including client hops. Otherwise mark the affected gate **failed by placement** if no measured site fits, publish the matrix and nearest feasible relocation. EU needs at least 10 ms less RTT(5) even before extra browser costs. Never change membership, retry for luck or redefine a clock.

**P2. Allocate time.** Bounded provisional budgets below are milliseconds on the critical path, not forecasts. Fast rows sum client and gateway round trips including relay, committee transport, validator handlers, proxy and client verification plus fan-out, and durable writes. L1 rows sum client and gateway, admission, forwarding, proposer scheduling and response, and consensus. Assign the 60 ms APPLY overhead above transport to two 18 ms handlers, 12 ms processing and 12 ms storage. Reserve client time separately. G4 needs a much nearer placement than the EU baseline. G5 uses both direct rows.

| Gate | Five p50 allocations | Sum | Five p95 allocations | Sum |
|---|---|---:|---|---:|
| G1 | 10 + 230 + 18 + 32 + 10 | 300 | 20 + 270 + 35 + 55 + 20 | 400 |
| G2 | 190 + 230 + 18 + 42 + 20 | 500 | 350 + 270 + 50 + 90 + 40 | 800 |
| G3 | 10 + 430 + 36 + 12 + 12 | 500 | 40 + 650 + 110 + 120 + 80 | 1000 |
| G4 | 60 + 380 + 36 + 12 + 12 | 500 | 200 + 540 + 100 + 90 + 70 | 1000 |
| G6 | 100 + 60 + 240 + 100 + 3000 | 3500 | 200 + 100 + 400 + 300 + 4000 | 5000 |
| G7 | 600 + 60 + 240 + 100 + 3000 | 4000 | 700 + 100 + 400 + 300 + 4000 | 5500 |
| G8 | 0 + 60 + 240 + 100 + 0 | 400 | 0 + 120 + 560 + 320 + 0 | 1000 |

For each numeric p99 and maximum keep the p95 allocations and add the entire difference to transport (FastPay), consensus (G6–G7) or forwarding (G8). Split client budget by measured non-overlapping browser, gateway, relay and proxy intervals proportional to their Step 0 contributions. Replace provisional allocations with measured shares within each fixed total. Flag any overrun. Evaluate gates on individual end-to-end samples.

## 4. What a write must preserve

Each row names an acceptance test. Cross-track and operational tests remain release obligations until their traces exist.

| Rule | Observable outcome | Named test |
|---|---|---|
| I1 | Verify each owner, vote and ack against the correct signed bytes, domain, epoch and registry. Use ML-DSA-65 for legacy FastPay, ML-DSA-87 for the activated root profile and consensus. Reject forged or mismatched evidence. | forged_vote_and_ack |
| I2 | A validator fsyncs the input lock before releasing a vote and refuses a conflict across restart. Group commit waits for sync. | kill_before_and_after_lock_sync |
| I3 | Count distinct active members using floor(2n/3)+1, including 5/6 and 17/25. Reject repeated IDs and four of six. | distinct_committee_quorum |
| I4 | A durable receipt follows certificate fsync. Every counted ack follows ack fsync. Restart resumes idempotently through quorum. | wal_crash_replay |
| I5 | Gateway revocation is immediate locally and propagates within 5 s. Reject custody fields and token echoes. Keys stay in the browser. | revoke_during_parallel_votes |
| I6 | Keep gossip, IP, frame, connection and eight pending submission limits. Load-test any new cap with abusive client and peer alongside honest traffic. | abusive_peer_at_cap |
| I7 | Defaults preserve prior behavior. Mixed versions deliver the same operation through a one-host rollback. | mixed_v1_v2 |
| I8 | Count only verified accepted receipts with exact expected balance changes. Rejected, missing and recovered untimed sends cannot pass. | rejected_receipt_and_balance |
| I9 | Expose direct validator listeners only on private allowlisted paths with client CA verification. Reject missing, expired or untrusted client credentials and wrong server identity. | mutual_tls_only |

## 5. Which paths change?

Disposition of `docs/specs/improving-fastpay-latency.md` W0–W4 follows. **Adopt W0** as W1's controlled idle-window trial. **Amend W1** as durable W3 with no speculative object reuse. **Amend W2** by requiring W5 evidence before any validator journal or sidecar change. Proxy W4 is separate. **Supersede W3** with W7 placement measurements on a fixed committee. **Adopt W4** as W1 under I9 and profile limits.

**W1. Transport.** `FASTPAY_RPC_V2_FLEET` defaults empty. Map selected existing IDs to `id=host:port` separated by commas. Other IDs, reads and unwrap stay on v1. Set `FASTPAY_RPC_V2_CA_FILE` for a private CA (otherwise system trust), and pair `FASTPAY_RPC_V2_CERT_FILE` with `FASTPAY_RPC_V2_KEY_FILE` (both absent for isolated TLS tests only). Verify server name and chain. Use TLS 1.3, TCP_NODELAY and bounded reused connections. No plaintext downgrade on TLS failure. The host sysctl trial is opt-in per the r12 runbook. Compare direct and tunnel RTT with payload, host, idle delay and sysctl fixed before attributing delay to SSH.

Follow `crates/node/src/fastpay_rpc_v2.rs`. Send version byte 2, four-byte big-endian body length, protobuf request fields 1 request ID, 2 method, 3 validator ID. Method 1 field 4 carries the signed order with owner-change flag. Method 2 field 5 carries raw 48-byte lock ID and repeated votes. On status 3 only, resend method 3 field 6 with signed order and identical votes within the deadline. Response fields 1–5 carry ID, status (omitted zero), error, vote and apply outcome. Unsigned held effects never count. Legacy cap is 65,536 bytes and 16 votes. Root profile cap is 131,072 bytes and seven votes before compact recovery, 25 after activation. Five legacy votes cost about 16.7 KB. Measure root sizes separately.

**W3. Durable delivery.** With `FASTPAY_CERTIFY_ENABLED=true` (default false) send authenticated `owned_apply_v3` with `{cert_json, return_on_durable_enqueue:true}`. Require the existing finality outbox. Verify the assembled transfer and active roster, then return `postfiat-fastpay-durable-certificate-v1` with `durable:true`, certificate ID, certificate digest, lock ID, epoch, quorum and enqueue timing. Acknowledge independently of downstream apply. Repeat ordinary `owned_apply_v3` with identical `cert_json` to join delivery or replay `postfiat-fastpay-certificate-finality-v1`. Require matching signed acknowledgements before marking spendable. Treat unavailable, disabled or malformed responses as unresolved. Never mint a new order to retry. One committee RTT still requires two client exchanges to CERT.

**W4. Outbox.** `FASTPAY_OUTBOX_WAL_ENABLED` defaults false. A single writer owns the configured outbox path. Read existing v1/v2 JSON. In WAL mode log checksummed operations, sync each enqueue and grouped ack before success, and defer the terminal record after quorum. Compact to a synced temporary snapshot, retain concurrent writes, rename atomically and sync the directory. Bound live data to 16 MiB, 1,024 pending and 1,024 completed. Evict only completed records. Reject admission before dropping pending work.

**W5. Validator evidence.** On one EU validator bisect r8 to r11 using the same inputs and record `load_state_ms`, `verify_ms`, `sign_ms`, `lock_fsync_ms`, `journal_ms`, lease wait and redb time. Compare the reported 120–137 ms sign and ~100 ms apply with 14–18 ms historical handlers. Introduce an indexed append log only if lock rewrites dominate and I2 survives both crash cuts. Otherwise target the measured phase under a separate disabled setting.

**W6. Proposer preference.** With `PROPOSER_REFRESH_ENABLED=true` (default false) poll status every 5 s, within the 15 s tip TTL even during 60 s heartbeats. Prefer the healthy view-zero leader using next height modulo the byte-sorted roster. Expire stale tips normally. This is a hint during view changes. Trace admission, forward sent, forward received, proposal built, round start and certificate to isolate the 10.19 s median extra delay on 21/25 non-proposer sends. Only then enable immediate push and proposal wake-up if indicated, retaining peer limits and round rules.

**W7. Placement.** After P1 and the gateway session cache, co-locate gateway and proxy. Instrument gateway queue, session query, relay and return separately to distinguish database cost from the Fly–EU hop. Keep #783 warm-up and upstream keep-alive enabled. No fee, heartbeat, timeout, vote format or network selection change.

## 6. Replay through two failures

**R1. Kill after enqueue.** Before sync, do not report CERT. Discard only an incomplete final WAL line. Fail closed on corruption of a complete record. After sync, replay pending work even without the browser. Retry unavailable, rate-limited and missing signed replies every `FASTPAY_CERTIFICATE_RETRY_MS` (default 2000), coalescing simultaneous requests. Resume against the recorded epoch. Keep the original inputs locked.

**R2. Kill after quorum.** Reconstruct quorum from synced acknowledgements, write the terminal result and continue missing fleet delivery. An unsigned effect or unknown input cannot substitute for a signed acknowledgement. Duplicate delivery is idempotent. Surface sync errors, roll back failed mutations and retry terminal persistence. Never use an earlier receipt from a different operation.

**R3. Roll out and reverse.** Check I1–I9, old/new pairs and rollback on an isolated candidate first. Change one validator, confirm rejoin, block continuity and signing, then continue one at a time. Only one r11 validator can be absent. Halt on missed blocks, failed payments, quorum loss or persistence errors. Disable new client requests first. Keep recovery running, remove v2 mappings, disable refresh and restore the saved sysctl. Restart with WAL disabled to recover and convert to JSON before reverting the binary. Verify pending IDs and completed replay. No older process may open a WAL directly.

## 7. Rule → code → test

| Rules | Code or evidence | Named test and pass condition |
|---|---|---|
| C1–C3, W3 | `benchmarks/feature-payments/run.test.mjs`, `wallet-proxy/rpc-routing.js` | durable_certificate_clock separates CERT, APPLY and accepted L1 |
| C4, P1–P2, W7 | placement manifest and retained per-hop trace | fixed_placement_matrix accounts for ≥90% of each median |
| W1 | `wallet-proxy/fastpay-rpc-v2-client.js` | order_not_cached sends exactly one full retry |
| W4, R1–R2 | `wallet-proxy/fastpay-certificate-outbox.js` | wal_crash_replay and concurrent_compaction retain every synced transition |
| W5 | `crates/node/src/fastpay_recovery_node.rs` | handler_phase_bisect isolates the dominant cost |
| W6 | `wallet-proxy/rpc-routing.js`, validator forwarding trace | idle_proposer_refresh and non_proposer_forward bound delay across a heartbeat |
| R3 | r12 reset runbook Gate 3 | rolling_rollback preserves signing and replay |

**G1–G8 acceptance tests** are named by gate ID. Run `npm test --prefix wallet-proxy`, `node --test benchmarks/feature-payments/run.test.mjs`, node and gateway suites, crash and sustained load tests before rollout. For Step 0 use dedicated funded test pairs, a fresh directory and `benchmarks/feature-payments/run --source live --machines separate --step fast-payment --cert --count 50 --trace "$RUN_DIR/trace.jsonl"` with the required wallet, metadata and fee arguments from `--help`. Use `--proxy` for direct or `--cdp-port` for browser. Repeat at 200, then normal-payment without `--cert`. Keep measurements.jsonl, samples.jsonl and trace.jsonl for all attempts. Report commits, counts, failures, percentiles, maximum, over-1-s traces, before values and non-overlapping hop totals. Unverified or untraced gates remain unpassed. Require separate isolated r12 Gate 3 evidence, specification scoring and independent review before release.
