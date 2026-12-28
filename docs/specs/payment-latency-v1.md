# Payment latency v1

## 1. Scope, guarantees and trust boundaries

**When can a wallet say the payment is final?** Collect a committee certificate, verify it and wait for the proxy to put it on durable storage. Show **Final (certified)** then. Keep both the recipient's funds and the sender's change unavailable until verified apply quorum. Show **Spendable** only once that quorum and existing spend eligibility checks hold. Use the same durable boundary for HTTP 402 certificate mode. Keep ordinary transfers on certified blocks.

This is the **postfiatl1v2** specification and local implementation contract. No deployment or release pass is asserted. The browser owns signing and independent receipt verification. The proxy owns delivery. The active registry and validators determine authority. Trust the configured validator fleet for majority agreement on registry data and the authenticated proxy for its disk receipt. One proxy disk survives process failure, not permanent media loss. Preserve the original certificate in the wallet until delivery.

The December 16 investigation measured r11 before #783 through Task Node at 15.81 s L1 and 5.95 s APPLY medians (25 each, APPLY maximum 178.76 s). After #783 direct L1 took 4.54 and 5.74 s, direct APPLY 1.37–1.77 s (five, median 1.60 s). Neither small series establishes a distribution. The r8 WAN measured 273.0 ms to votes alone and 563.8 ms to apply. Neither proves durable CERT or predicts r12. Post-fix browser and 25-validator results remain unknown.

The r12 release runs today on the six validators of r11. The 25-validator roster of the reset runbook is a later step, and G5 waits for it. The same day this six-validator r12 was probed from the proxy host, which is in Singapore. A warm empty request took 10 ms to the two Singapore validators, 384 ms to an Amsterdam one and 460–690 ms to a New Jersey one on a fresh tunnelled connection. Four single transfers took 0.64–2.94 s to votes and 1.83–4.63 s to apply. The proxy logged 0.60–2.01 s from fan-out to apply quorum over 15 certificates. A metrics read took 1.3 s on a validator 1 ms away. These are small series. They show large end-to-end request times. The shares of transport, placement and validator handling are unmeasured until W1 and W5.

Later that day three validators were moved by W8 with no genesis, topology or key change: the two in Singapore to Miami and Atlanta, one in Amsterdam to Toronto. A proxy was started in New Jersey. From it, five consecutive FastPay transfers took a median 292.2 ms to apply quorum (maximum 666.0), with 72.1 ms to collect the votes and 207.7 ms to apply. The same run from the Singapore proxy that afternoon took 1,812.3 ms (maximum 2,237.4) and 639.3 ms to collect the votes. Five ordinary transfers took a median 2,964.7 ms against 4,582.3. Chicago was not available in time, so the fifth-nearest validator is Miami at 35 ms, not 21. These are five-sample series, not gate runs.

On December 17 the Task Node gateway was pointed at a relay beside the New Jersey proxy (W7). The relay there carries only the wallet socket; bridge, withdrawal and NFT routes pass through it unchanged to the earlier relay. Five FastPay transfers sent through the relay's public address took a median 401.4 ms to apply quorum (maximum 455.8), with 80.5 ms to collect the votes and 313.3 ms to apply. The client ran on the proxy host, so this series leaves out the gateway-to-relay hop and the browser. No payment was sent from a Task Node browser session.

A client far from the proxy does not get this. Four transfers from a Singapore host to the same proxy, at 229 ms round trip, took a median 1,675.7 ms: 983.1 ms to collect the votes and 669.2 ms to apply. A small read on the same connection took one round trip. Vote collection took the time of about 4.3 round trips and apply about 2.9. The number of protocol round trips was not measured. The wallet uploads the signed order once per validator and then uploads the certificate with every vote. Repeated uploads may need several transport round trips on an idle long-distance connection. That is a hypothesis: upload sizes and round trips were not measured, and W10 must measure them.

## 2. Which rules apply?

**C1. CERT**: starts when the first `owned_sign_v3` request leaves the client. Stops when the client holds a quorum of verified votes from distinct validators **and** the proxy has acknowledged that the certificate is stored durably in its outbox.

**C2. APPLY**: same start. Stops at the `owned_apply_v3` response carrying a quorum of verified, distinct, signed acknowledgements, retries included. This is the clock of the existing release gate ([network benchmark §8](network-benchmark-v1.md#8-what-passes), "FastPay T2 release gate").

**C3. L1**: starts at submission of `mempool_submit_signed_transfer_finality`. Stops at the matching certified block receipt whose result code is *accepted*. A committed block with a rejected receipt is a failure, not a sample.

All clocks exclude fee quotes, balance polling and, for FastPay, later block anchoring.

**C4. Fix placement before sending.** Direct L0 uses a separate client host in the proxy's region and availability zone on the same private network. Browser L0 uses a signed-in Chromium client on a separate host in Ashburn, Virginia, through the deployed Task Node gateway (baseline Fly iad), navcoin-relay and proxy (baseline Singapore). Pin and publish host region, zone, machine class, endpoint, path, release, genesis, height range, committee fingerprint, client-to-entry RTT and connection warmth. Freeze one placement per series. Repeat the baseline separately after moving gateway and proxy together. A CDP driver records its own overhead. Do not subtract it. For G8 rotate the receiving validator in separate series and require every receiver to pass.

**C5. SEQUENCE**: starts when the first vote request of the first of N sends leaves the client. Stops when all N sends have reached CERT, at the latest of their CERT times. N = 6. A failed or unverified send invalidates the sequence. The sends spend independent objects and overlap. Splitting the balance into those objects is setup and sits outside the clock. A run that chains one change object through all six is a different series, named CHAIN, and is reported beside it.

A gate passes only on a run of at least 50 consecutive sends with zero failed or unverified sends, using nearest-rank percentiles (ranks 25 and 48 of 50). For gates with a numeric p99, p99 is taken from a second run of 200 sends (rank 198). G8 and G9 have none. Report each route, network and committee size separately. Never pool them. For G9 one sample is one complete sequence of six: a run is at least 50 consecutive sequences (300 sends) with zero failed or unverified sends, percentiles and maximum are taken over sequence durations, and CHAIN is reported separately.

| Gate | Clock, route | p50 | p95 | p99 | Max |
|---|---|---:|---:|---:|---|
| G1 | CERT, direct, `r11` | ≤ 300 ms | ≤ 400 ms | ≤ 500 ms | ≤ 1,000 ms |
| G2 | CERT, Task Node route, `r11` | ≤ 500 ms | ≤ 800 ms | ≤ 1,000 ms | ≤ 1,500 ms |
| G3 | APPLY, direct, `r11` (existing T2 gate) | ≤ 500 ms | ≤ 1,000 ms | ≤ 1,000 ms | every send > 1 s is flagged and its trace kept |
| G4 | APPLY, Task Node route, `r11` | ≤ 500 ms | ≤ 1,000 ms | ≤ 1,500 ms | same flag rule |
| G5 | CERT and APPLY, direct, `r12` candidate, quorum of 17 distinct validators from 25 | G1 for CERT, G3 for APPLY | G1 for CERT, G3 for APPLY | G1 for CERT, G3 for APPLY | G1 for CERT, G3 for APPLY |
| G6 | L1, direct, `r11` | ≤ 3.5 s | ≤ 5.0 s | ≤ 6.5 s | ≤ 8.0 s |
| G7 | L1, Task Node route, `r11` | ≤ 4.0 s | ≤ 5.5 s | ≤ 7.0 s | ≤ 8.5 s |
| G8 | L1 time spent outside the consensus round, any receiving validator | ≤ 400 ms | ≤ 1,000 ms | — | ≤ 2,000 ms |
| G9 | SEQUENCE of six, direct, placed committee (P0) | ≤ 400 ms | ≤ 800 ms | — | ≤ 1,500 ms |
| G10 | CERT, direct, placed committee (P0) | ≤ 150 ms | ≤ 300 ms | ≤ 400 ms | ≤ 800 ms |
| G11 | APPLY, direct, placed committee (P0) | ≤ 250 ms | ≤ 500 ms | ≤ 700 ms | same flag rule |
| G12 | CERT, Task Node route, placed committee and co-located gateway (P0, W7) | ≤ 300 ms | ≤ 500 ms | ≤ 700 ms | ≤ 1,200 ms |

**G12 is the user-facing promise once P0 is applied; G2 was that promise on r11.** With the December 16 Singapore proxy placement, G3 and G4 fail P1's placement test because two committee rounds are budgeted at 460 ms, leaving only 40 ms for overhead. G1 and G2 need one committee round plus their client, processing and durability costs. The December 16 series did not measure durable CERT on either required route, so both gates remain unverified. G3 and G4 remain independent release gates for r11. G9–G12 govern the placed six-validator r12. For G8 subtract only the matching round-start-to-certification interval from receiving-validator admission-start-to-certified-response time. Use one monotonic clock on that receiver. Missing or negative intervals invalidate the run. Never subtract unrelated percentile values.

## 3. From a physical floor to a budget

**P0. Place the committee.** Placement is chosen, not found. With n validators and quorum k = floor(2n/3)+1, put at least k validators within 25 ms warm RTT of the proxy, in at least three cities. The other n − k may sit anywhere. Put the proxy and the gateway in the same metro as one of the k. The December 16 layout breaks this rule from every site: two validators in each of Singapore, Amsterdam and New Jersey with k = 5 force a third continent into every quorum. From New Jersey the measured warm RTTs are 1 ms in metro, 79 ms to Amsterdam and 229 ms to Singapore, so RTT(5) is 229 ms from New Jersey, about 190 ms from Amsterdam and 230 ms from Singapore. No proxy move fixes that. The placed layout keeps two validators in New Jersey, moves three to Chicago, Atlanta and Toronto (18, 21 and 20 ms from New Jersey) and leaves one in Amsterdam. RTT(5) is then 21 ms. Miami at 35 ms stands in for Chicago in the first placement, so that placement has four validators inside 25 ms, RTT(5) is 35 ms and P0 is not yet met. One near validator down puts Amsterdam in the quorum and RTT(5) at 79 ms. Two down stops payments, as before. Move validators by W8. G9–G12 are the targets for the six-validator r12 deployment in this layout. A G9–G12 run made before P0 is met is reported as a first-placement run and cannot pass any of G9–G12. G12 also needs gateway co-location confirmed under W7. P0 trades continental spread for latency on this test network: five of six validators sit in eastern North America, so one regional outage can stop payments. G1–G4 stay as the r11 record. P0 binds the six-validator network only: a 25-validator roster would need 17 validators inside 25 ms, and that concentration needs its own placement decision before G5.

**P1. Measure placement.** The December 16 Singapore keep-alive RTTs in ms were 1, 1, 192, 192, 230, 230. For r11, k = 5. Under this median-based test one committee round is budgeted at RTT(k) = 230 ms here. Two sequential rounds are budgeted at 460 ms, leaving 40 ms against 500. Even 60 ms overhead gives 520 ms. Browser and relay hops add time on every client exchange. For the six-validator r12 use k = 5. For the later 25-validator roster use k = 17 with unknown RTT(17). Measure 50 warm probes per validator per candidate, publish each median and tail and sort medians. Choose the lowest kth median, breaking ties by browser RTT. For G3, G4 and the APPLY part of G5, require 2 × RTT(k) + 60 ms ≤ 500 ms **and** sufficient space for actual overhead including client hops. Evaluate CERT gates with one committee round and their own client, processing and durability budgets. Evaluate G9–G12 against their own thresholds and P0. Otherwise mark the affected gate **failed by placement** and publish the matrix. For the six-validator network, relocate by P0 and W8 before measuring again. For G5, a separate 25-validator placement decision and a move procedure that keeps I10 come first. A failed-by-placement gate is an instruction to move hosts, not a resting state. Moving a host keeps the validator's identity, keys and vote. Never add or drop a member, retry for luck or redefine a clock to pass.

**P2. Allocate time.** Bounded provisional budgets below are milliseconds on the critical path, not forecasts. Fast rows sum client and gateway round trips including relay, committee transport, validator handlers, proxy and client verification plus fan-out, and durable writes. L1 rows sum client and gateway, admission, forwarding, proposer scheduling and response, and consensus. Assign the 60 ms APPLY overhead above transport to two 18 ms handlers, 12 ms processing and 12 ms storage. Reserve client time separately. G4 needs a much nearer placement than the Singapore baseline. G5 uses both direct rows. For G10 allot 10 client + 21 transport + 60 handler + 49 proxy + 10 storage = 150 at p50. For G11 allot 10 + 42 + 120 + 58 + 20 = 250. G12 is G10 plus 150 ms for two browser exchanges through a gateway in the proxy's metro. The 60 ms handler is a ceiling until W5 explains the 120–137 ms signing time. The 18 ms in G1 is the historical handler. G9 is one G10 plus 250 ms: five more sends at 50 ms each, the proxy and handler share of G10 less what overlaps, since each validator takes its FastPay lock one order at a time.

| Gate | Five p50 allocations | Sum | Five p95 allocations | Sum |
|---|---|---:|---|---:|
| G1 | 10 + 230 + 18 + 32 + 10 | 300 | 20 + 270 + 35 + 55 + 20 | 400 |
| G2 | 190 + 230 + 18 + 42 + 20 | 500 | 350 + 270 + 50 + 90 + 40 | 800 |
| G3 | 10 + 430 + 36 + 12 + 12 | 500 | 40 + 650 + 110 + 120 + 80 | 1000 |
| G4 | 60 + 380 + 36 + 12 + 12 | 500 | 200 + 540 + 100 + 90 + 70 | 1000 |
| G6 | 100 + 60 + 240 + 100 + 3000 | 3500 | 200 + 100 + 400 + 300 + 4000 | 5000 |
| G7 | 600 + 60 + 240 + 100 + 3000 | 4000 | 700 + 100 + 400 + 300 + 4000 | 5500 |
| G8 | 0 + 60 + 240 + 100 + 0 | 400 | 0 + 120 + 560 + 320 + 0 | 1000 |

For G1–G8, for each numeric p99 and maximum keep the p95 allocations and add the entire difference to transport (FastPay), consensus (G6–G7) or forwarding (G8). Split client budget by measured non-overlapping browser, gateway, relay and proxy intervals proportional to their Step 0 contributions. Replace provisional allocations with measured shares within each fixed total. Flag any overrun. Evaluate gates on individual end-to-end samples. G9–G12 have the provisional p50 budgets given above. Their p95, p99 and maximum per-part allocations are not yet set.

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
| I10 | A validator identity signs from one host at a time. The old host's validator, signer and RPC services are stopped and disabled and its signing key removed before the new host starts. The last vote and lock records travel with the data. | moved_validator_single_signer |

## 5. Which paths change?

Disposition of `docs/specs/improving-fastpay-latency.md` W0–W4 follows. **Adopt W0** as W1's controlled idle-window trial. **Amend W1** as durable W3 with no speculative object reuse. **Amend W2** by requiring W5 evidence before any validator journal or sidecar change. Proxy W4 is separate. **Supersede W3** with P0 placement, W7 and W8. **Adopt W4** as W1 under I9 and profile limits.

**W1. Transport.** `FASTPAY_RPC_V2_FLEET` defaults empty. Map selected existing IDs to `id=host:port` separated by commas. Other IDs, reads and unwrap stay on v1. Set `FASTPAY_RPC_V2_CA_FILE` for a private CA (otherwise system trust), and pair `FASTPAY_RPC_V2_CERT_FILE` with `FASTPAY_RPC_V2_KEY_FILE` (both absent for isolated TLS tests only). Verify server name and chain. Use TLS 1.3, TCP_NODELAY and bounded reused connections. No plaintext downgrade on TLS failure. The host sysctl trial is opt-in per the r12 runbook. Compare direct and tunnel RTT with payload, host, idle delay and sysctl fixed before attributing delay to SSH.

Each validator has two vote lanes and two apply lanes. Each pair has a FIFO queue of `FASTPAY_RPC_V2_QUEUE_LIMIT` requests (default 16, range 0–1,024). The queue wait is bounded by the original deadline and `FASTPAY_RPC_V2_QUEUE_WAIT_MS` (default 5,000 ms, range 1–10,000). Before sending a queued vote, refresh the converged height and check that the wallet socket is still open. Drop the vote at or beyond expiry, on disconnect or if the check times out. Only queue overflow before a write permits JSON fallback.

Follow `crates/node/src/fastpay_rpc_v2.rs`. Send version byte 2, four-byte big-endian body length, protobuf request fields 1 request ID, 2 method, 3 validator ID. Method 1 field 4 carries the signed order with owner-change flag. Method 2 field 5 carries raw 48-byte lock ID and repeated votes. On status 3 only, resend method 3 field 6 with signed order and identical votes within the deadline. Response fields 1–5 carry ID, status (omitted zero), error, vote and apply outcome. Unsigned held effects never count. Legacy cap is 65,536 bytes and 16 votes. Root profile cap is 131,072 bytes and seven votes before compact recovery, 25 after activation. Five legacy votes cost about 16.7 KB. Measure root sizes separately.

**W3. Durable delivery.** With `FASTPAY_CERTIFY_ENABLED=true` (default false) and certificate finality enabled, send authenticated `owned_apply_v3` with `{cert_json, return_on_durable_enqueue:true}`. Verify the signed transfer and active roster. Check both signed spans against the committee report’s policy. Refresh the converged fleet height before answering. With more than `FASTPAY_EARLY_DURABLE_MIN_BLOCKS_REMAINING` blocks left (default 2), the proxy may return `postfiat-fastpay-durable-certificate-v1` after syncing the certificate. This acknowledges custody. Replay identical `cert_json` without the early flag to join delivery and obtain signed apply receipts. Never create a new order for a retry.

Direct delivery and `certificate_final:true` require at least two remaining blocks, regardless of the early threshold. At two blocks the default requires signed quorum. With fewer, the proxy withholds direct delivery and reports pending through expiry. A pre-expiry quorum can still lack block inclusion. After expiry, a verified matching receipt quorum left by an interrupted terminal write completes as confirmed. Otherwise the proxy checks validators once, including for a saved direct answer. A transport outage alone leaves the lock pending. The recovery response reports settlement separately with `status: "confirmed"` and `certificate_final:false`.

**W4. Outbox.** `FASTPAY_OUTBOX_WAL_ENABLED` defaults false. The writer holds `<path>.lock`, refreshes it every 10 s and stops writing if it loses the lock. A second writer may take over after 60 s without a refresh or immediately when the local holder has exited. Read v1/v2 JSON or checksummed WAL. Sync enqueue and grouped acknowledgements before success. Checkpoint via synced temporary snapshot, concurrent tail, atomic rename and directory sync. Keep up to 16 MiB live, 1,024 pending, 1,024 completed and 1,024 archived records. Preserve full certificates awaiting settlement, even when every validator received them. Refuse new work before evicting unresolved records. Admit unwraps only after validator acceptance.

The retry loop (`FASTPAY_CERTIFICATE_RETRY_MS`, default 2,000 ms) handles earlier recovery deadlines first. Verify owner and committee signatures. After validator refusal, allow one filing in flight per signed `lock_id`. Busy and unsent attempts can retry in the same block. A confirmed reveal records `revealed` and leaves settlement pending. For the execution block at or after close, submit the full certificate under redemption v1. Without redemption, confirm a retained reveal with the signed order and next block height. Never request cancellation. Track `confirmed`, `cancelled` and `expired` separately. Only an unfiled lock checked against validators with redemption inactive can expire past close plus `FASTPAY_OUTBOX_EXPIRE_MARGIN_BLOCKS` (default 16). On nodes that omit the redemption height, confirm known reveals and submit unfiled certificates for execution to decide. Keep unresolved refusals for retry.

Compact filings load `../wallet-extension/wasm/postfiat_wallet_wasm.js` and `postfiat_wallet_wasm_bg.wasm` at runtime. The proxy Dockerfile copies JavaScript only. From the repository root, add `--mount type=bind,src="$PWD/wallet-extension",dst=/wallet-extension,readonly` to the container run command. Include the matching `package.json` for ES modules. Missing encoder files defer compact filings and log an error.

For rollback, stop the writer and run `node wallet-proxy/fastpay-wal-rollback.js OUTBOX_PATH` with this version before downgrading. It validates and compacts the WAL to a single main-compatible snapshot and saves a private `OUTBOX_PATH.pre-rollback` copy. Preserve that copy separately. The old writer drops recovery metadata and cannot continue filings. Reconcile outstanding locks before switching writers and follow R3 for JSON conversion.

If containers share the volume containing `FASTPAY_CERTIFICATE_OUTBOX_PATH`, give them distinct hostnames or use separate volumes. Two containers can both run the proxy as process 1. With the same hostname and outbox path, the second proxy can mistake the first for a previous run of itself and take over its live lock.

**W5. Validator evidence.** On one validator bisect r8 to r11 using the same inputs and record `load_state_ms`, `verify_ms`, `sign_ms`, `lock_fsync_ms`, `journal_ms`, lease wait and redb time. Compare the reported 120–137 ms sign and ~100 ms apply with 14–18 ms historical handlers. Introduce an indexed append log only if lock rewrites dominate and I2 survives both crash cuts. Otherwise target the measured phase under a separate disabled setting. Also measure process start and end-to-end time for validator reads that start a process per request.

**W6. Proposer preference.** With `PROPOSER_REFRESH_ENABLED=true` (default false) poll status every 5 s, within the 15 s tip TTL even during 60 s heartbeats. Prefer the healthy view-zero leader using next height modulo the byte-sorted roster, where the height is the highest that a quorum of the fleet has reported within the TTL, or one fresh report at most one block above it; with fewer than a quorum of fresh reports there is no preference. Expire stale tips normally. This is a hint during view changes. Trace admission, forward sent, forward received, proposal built, round start and certificate to isolate the 10.19 s median extra delay on 21/25 non-proposer sends. Only then enable immediate push and proposal wake-up if indicated, retaining peer limits and round rules.

**W7. Placement.** Measure candidate sites under P1, move validators under W8 to meet P0's committee rule, establish the gateway session cache, then co-locate gateway and proxy to complete P0. The New Jersey relay is a partial W7: the gateway's own placement relative to it is not yet measured. Instrument gateway queue, session query, relay and return separately to distinguish database cost from the gateway-to-proxy hop. Keep #783 warm-up and upstream keep-alive enabled. No fee, heartbeat, timeout, vote format or network selection change.

**W8. Move a validator.** The signed topology names private overlay addresses, so a host move changes no genesis, topology, manifest or key. One validator at a time, with the other five signing. (1) Create the new host and join it to no overlay yet. Its signer, validator and RPC units stay disabled, and its overlay interface stays down, until step 5. (2) Stop and disable the old host's validator, signer and RPC units and take down its overlay interface. Confirm the chain still certifies blocks on five. (3) Copy the release, configuration, data, signing key, signer state with its last vote and lock records, and overlay key to the new host over SSH, preserving owners and modes, and compare checksums. (4) Remove the signing key and overlay key from the old host and verify they are gone (I10). Step 5 does not start before that check. (5) Bring up the overlay on the new host with the same private address and point the other five peers at its new public endpoint. (6) Start signer, validator and RPC. Require the manifest check to pass, the validator to rejoin, its height to match the others and a block certified with its vote. (7) Re-point the proxy route for that validator ID. (8) Send one FastPay transfer and one ordinary transfer and require accepted receipts. To abandon a move before step 4, confirm the new host's units are disabled and stopped, remove its signing key and overlay key and verify they are gone, then restart the old host from its own intact state. Once step 4 begins, repair forward on the new host only. Never start a signer from an older copy of its state. Destroy the old host after 24 hours of clean signing.

**W9. Sequences.** A wallet sending several payments at once splits its balance into one object per payment first, then requests votes for all of them together. A payment that spends the change of the one before it waits for that one's apply quorum, by §1. The wallet may spend the change only after it has verified the signed apply quorum and every existing spend eligibility check holds. It uses the acknowledgements it already holds and does not wait for a balance poll. Reads that would start a process per request on a validator stay off the payment path (W5 records their cost).

**W10. Distant clients.** The wallet sends a signed order to the proxy once, naming the committee, and the proxy requests every vote. The proxy returns the votes together. No vote, certificate or apply rule changes, and the validators still check the same signed bytes. Measure upload bytes and round trips per payment from a client at 200 ms or more before and after. Not carried out.

## 6. Replay through two failures

**R1. Kill after enqueue.** Before sync, do not report CERT. Discard only an incomplete final WAL line. Fail closed on corruption of a complete record. After sync, replay pending work even without the browser. Retry unavailable, rate-limited and missing signed replies every `FASTPAY_CERTIFICATE_RETRY_MS` (default 2000), coalescing simultaneous requests. Resume against the recorded epoch. Keep the original inputs locked.

**R2. Kill after quorum.** Reconstruct quorum from synced acknowledgements, write the terminal result and continue missing fleet delivery. An unsigned effect or unknown input cannot substitute for a signed acknowledgement. Duplicate delivery is idempotent. Surface sync errors, roll back failed mutations and retry terminal persistence. Never use an earlier receipt from a different operation.

**R3. Roll out and reverse.** Check I1–I10, old/new pairs and rollback on an isolated candidate first. Change one validator, confirm rejoin, block continuity and signing, then continue one at a time. Only one r11 validator can be absent. Halt on missed blocks, failed payments, quorum loss or persistence errors. Disable new client requests first. Keep recovery running, remove v2 mappings, disable refresh and restore the saved sysctl. Restart with WAL disabled to recover and convert to JSON before reverting the binary. Verify pending IDs and completed replay. No older process may open a WAL directly.

**R4. Keep the best result.** The fastest measured result on a layout is the floor for every later release on that layout. A release, setting change or roll-out is complete only when both of these hold.

1. Every setting in the table below is read from the running processes of all active validators and the proxy. A unit file, a drop-in or a deployment template is not evidence.
2. A series of at least 50 different normal payments and 50 different FastPay payments, one at a time, has zero failures and a median no more than 20% above the best earlier median. Count transaction IDs. A resubmitted payment that returns its earlier receipt is not a second sample. Compare only equal validator counts, machine layouts and client positions.

A slower result is a failed release check. When a measurement selects a faster setting, the same change enables it on the live network one validator at a time under R3, or records the owner and the reason it stays off.

| Layout | Payment | Best median | Source |
|---|---|---:|---|
| Six validators, New Jersey proxy, client on the proxy host | Normal (L1) | 2.96 s (five samples) | §1, December 16 |
| Same | FastPay (APPLY) | 0.29 s (five samples) | §1, December 16 |
| 25 validators, one per machine, three continents | Normal (L1) | 4.45 s (50 samples) | [December 22](../status/payment-speed-25-validators-20261222.md) |
| 25 validators on six hosts, client beside the proxy | FastPay (APPLY) | 1.36 s (ten samples) | [December 18](../status/payment-performance-gate-20261218.md) |

The five-sample rows are provisional floors. Replace each with the first 50-payment run on the same layout.

| Process | Required setting |
|---|---|
| Validator | `POSTFIAT_VALIDATOR_TX_SHARE=session`, `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session`, `POSTFIAT_VALIDATOR_SESSION_HELLO=v2`, `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session`, `--poll-ms 250` |
| Proxy | `PROPOSER_REFRESH_ENABLED=true`, `FASTPAY_CERTIFY_ENABLED=true` |

Enable `POSTFIAT_VALIDATOR_TX_SHARE=session` only after every active validator accepts session copies. `POSTFIAT_VALIDATOR_FAST_FORWARD`, `FASTPAY_OUTBOX_WAL_ENABLED` and `L1_GATEWAY_PARALLEL` need a paired measurement before this table requires them.

## 7. Rule → code → test

| Rules | Code or evidence | Named test and pass condition |
|---|---|---|
| R4 | running process environments, `benchmarks/feature-payments/run` | release_speed_floor (to be written; until then the operator runs both series and keeps the output) compares 50 normal and 50 FastPay payments with the R4 table and fails above 120% of the best median |
| C1–C3, W3 | `benchmarks/feature-payments/run.test.mjs`, `wallet-proxy/rpc-routing.js` | durable_certificate_clock separates CERT, APPLY and accepted L1 |
| C4, P1–P2, W7 | placement manifest and retained per-hop trace | fixed_placement_matrix accounts for ≥90% of each median |
| W1 | `wallet-proxy/fastpay-rpc-v2-client.js` | order_not_cached sends exactly one full retry |
| W4, R1–R2 | `wallet-proxy/fastpay-certificate-outbox.js` | wal_crash_replay and concurrent_compaction retain every synced transition |
| W5 | `crates/node/src/fastpay_recovery_node.rs` | handler_phase_bisect isolates the dominant cost |
| W6 | `wallet-proxy/rpc-routing.js`, validator forwarding trace | idle_proposer_refresh and non_proposer_forward bound delay across a heartbeat |
| P0, W8, I10 | placement manifest, per-move evidence directory, overlay peer tables | moved_validator_single_signer shows the old host silent before the new host's first vote and RTT(k) ≤ 25 ms from the proxy |
| G12, W7 | browser trace through the co-located gateway | placed_browser_cert separates browser, gateway, relay and proxy time |
| C5, W9, G9 | `benchmarks/feature-payments/run`, wallet split-then-send path | sequence_of_six overlaps six independent sends and reports CHAIN separately |
| R3 | r12 reset runbook Gate 3 | rolling_rollback preserves signing and replay |

**Status on December 17.** W1, W3, W4 and W6 are merged and off by default. W5 phase timers are merged. Three validator moves are complete under W8. P0 is not yet met: four validators are within 25 ms and RTT(5) is 35 ms. There is a proxy and a relay in New Jersey that serve the gateway's wallet socket since December 17 (W7, without the per-hop instruments). W9 and W10 are not carried out. No gate run of 50 has been made on the placed layout.

**G1–G12 acceptance tests** are named by gate ID. Run `npm test --prefix wallet-proxy`, `node --test benchmarks/feature-payments/run.test.mjs`, node and gateway suites, crash and sustained load tests before rollout. For Step 0 use dedicated funded test pairs, a fresh directory and `benchmarks/feature-payments/run --source live --machines separate --step fast-payment --cert --count 50 --trace "$RUN_DIR/trace.jsonl"` with the required wallet, metadata and fee arguments from `--help`. Use `--proxy` for direct or `--cdp-port` for browser. Repeat at 200, then normal-payment without `--cert`. Keep measurements.jsonl, samples.jsonl and trace.jsonl for all attempts. Report commits, counts, failures, percentiles, maximum, over-1-s traces, before values and non-overlapping hop totals. Unverified or untraced gates remain unpassed. Require separate isolated r12 Gate 3 evidence, specification scoring and independent review before release.
