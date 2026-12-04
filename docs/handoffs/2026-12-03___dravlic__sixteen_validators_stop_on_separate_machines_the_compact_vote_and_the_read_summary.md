# Sixteen validators stop on separate machines, the compact vote and the read summary

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-03 UTC

## BLUF

Today's `main` (`8564eb18d`) runs well at six validators on separate machines and **stops making blocks within minutes at 16 and at 25**, every time, until all validators are restarted. The cause is in the transport: a validator serves at most 16 incoming connections at once and holds a slot per open connection, while every validator that has proposed keeps one vote connection open to every peer. With the persistent vote streams switched off the same 16 validators confirmed 1,000 transfers without a stop. The repair is written ([#492](https://github.com/postfiatorg/postfiatl1v2/pull/492)): with it, and the vote streams on, 16 and 25 validators each confirmed 1,000 transfers without a stop. For the bloat item the bytes of a block are counted, the compact vote format is specified and its codec written ([#490](https://github.com/postfiatorg/postfiatl1v2/pull/490)): a block shrinks by 55%. The proper repair for answers that take the store's writer lease is written ([#491](https://github.com/postfiatorg/postfiatl1v2/pull/491)) and ends the stall under load on six machines.

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Baseline at 6, 16 and 25 validators on separate machines; the stop at 16 and above, its cause and its repair ([#492](https://github.com/postfiatorg/postfiatl1v2/pull/492)) | `networking`, `consensus` (Network P0s, sections 2 and 4) | measured; cause shown by experiment; repair open, draft; runs at 16 and 25 on machines; read twice, five corrections written and confirmed by a third read; two smaller points open | us: those points, the runs again with the final head, then the merge |
| 2 | Compact vote: the byte account of a block, the spec, the codec ([#490](https://github.com/postfiatorg/postfiatl1v2/pull/490)) | `consensus` (Network P0s, section 3) | open, draft; read three times, findings corrected and confirmed by a fourth read | us: the wiring; you: two decisions |
| 3 | `rpc-serve` answers from a read summary written at each commit ([#491](https://github.com/postfiatorg/postfiatl1v2/pull/491)) | `validator-service`, `wallet-proxy` (Network P0s, section 2, live) | open, draft; read twice, corrected, corrections confirmed; small points left | us; then an install on your side |
| 4 | [#467](https://github.com/postfiatorg/postfiatl1v2/pull/467) merged; #471 closed; fix rounds on [#403](https://github.com/postfiatorg/postfiatl1v2/pull/403) and [#468](https://github.com/postfiatorg/postfiatl1v2/pull/468) | `release-and-ops`, `validator-service`, `execution-and-state`, `wallet` | one merged, one closed, #468 corrected and confirmed, #403 not ready | us |

## Current state

Nothing live was touched today. Every run below is on rented machines.

### `networking` and `consensus`: Network P0s, sections 2 and 4 (latency, performance as validators are added)

**The machines.** 26 machines in 13 places on four continents: ten at DigitalOcean (2 CPU, 4 GB) and sixteen at Hetzner (2 or 3 CPU, 4 GB): one validator per machine and one machine as the client (the load driver and `main`'s wallet proxy run there, not on the work server). Build: `main` at `8564eb18d`, the same binary on every machine. Validators run `transport-validator-node` with `main`'s defaults and the separate signer; heartbeat from block 1. Scripts and raw results: `~/l1v2-testnet` on the work server (profile `main3`), report `~/.cache/testnet-scale-20261203.md`.

| | 6 validators | 16 validators | 25 validators |
| --- | --- | --- | --- |
| Keeps running | yes: 227 blocks in 30 minutes | no: stopped in 4 runs of 4, within 2 to 4 minutes | no: about 16 blocks after each restart |
| One transfer at a time, submit to confirmed | 3.77 s | 4.97 s | 5.44 s |
| 20 senders through the proxy, median / 95th / 99th | 6.60 / 11.42 / 90.06 s (1,011 transfers) | 8.61 / 11.52 / 13.86 s (1,000 transfers, vote streams off) | 9.89 s median (116 transfers before the stop) |
| The validators' own round, median | 2.17 s (199 blocks) | 2.83 s (14 blocks) | 3.15 s (15 blocks) |
| Stored record of a block with one transfer | 165,424 bytes (5 votes per set) | 346,356 (11 per set) | 527,194 (17 per set) |
| Bytes sent per block, whole network, under load | 7.4 MB | 22.4 MB | 51.8 to 130.6 MB |
| CPU per block, proposer, median | 0.97 s | 1.61 s | 2.40 s |

At six validators I recomputed the confirmation times from the raw records; every other figure is from the runs' own tables. At 16, the row under 20 senders is from the run with the vote streams off; the other rows at 16 and all of 25 are from the minutes before a stop. The six-validator figures through the proxy are with its FastPay warm-up and keep-alive switched off (both `main`'s own switches); with the proxy's defaults see #491 below.

**The stop at 16 and above.** At 16 validators the chain stopped after heights 4 to 17 under 20 senders, after heights 19 to 40 with one sender sending one transfer at a time (the proposal at 41: "insufficient block votes: got 9, need 11"), and after heights 42 to 55 with five senders. A control with all 16 validators at one hosting company stopped the same way after 30 blocks. At 25 it stopped about 16 blocks after each restart. While stopped the machines are idle, every validator's transport listener has a full accept queue, and sends on new connections fail after 10 to 15 s.

The cause, at `8564eb18d`:

- `TRANSPORT_VALIDATOR_MAX_IN_FLIGHT = 16` (`crates/node/src/main_parts/cli_dispatch.rs:352`) caps the incoming connections a validator serves at once (`crates/node/src/transport_runtime.rs:1015-1018`). The slot is taken per connection and held by the handler until the peer closes or the idle timeout passes, 15 minutes with `--timeout-ms 900000`.
- The persistent vote streams are on by default (`persistent_vote_streams_enabled`, `transport_runtime.rs:3093-3101`): a validator that has proposed keeps one connection open to every peer.
- So after every validator has proposed once, each has n − 1 of its 16 slots held by idle connections: 11 free at 6 validators, one at 16, none from 17 on. Blocks, transactions, timeout votes and catch-up share what is left; catch-up also keeps its connection for a whole pass.

What the data show: at six validators every validator had incoming connections from exactly its five peers and never stopped in 425 blocks. At 25, after a restart, 16 consecutive blocks came from 16 different proposers, then the stop, and the nine validators left behind were exactly the nine that had not yet proposed. With `POSTFIAT_TRANSPORT_PERSISTENT_VOTE_STREAMS=0` on all 16 validators (a new chain, both hosting companies) the chain ran its 30 minutes to height 301 without a stop and confirmed 1,000 transfers under 20 senders. Not explained: one stop at 16 came with two or three slots still free.

**The repair: [#492](https://github.com/postfiatorg/postfiatl1v2/pull/492), draft.** `Task: task_4c79cc272ab8235b9bee1d88ab0d0673`. A slot is held from the moment a whole request has arrived until its answer, not for the life of the connection; open connections have their own cap of 256, with the existing rejection envelope for one more; a connection idle for 10 s is closed, and pooled vote streams and catch-up sessions check their stream before reuse and dial again; at the end of a pass idle connections close at once. The 16 is unchanged. No message format changes and nothing hashed, signed or stored changes; a validator with the change and one without it can talk to each other (asserted in a test, not run with two binaries). The test written first, `idle_open_connections_leave_request_slots_free`, fails on `main` ("a request on connection 17 was not answered within 2s while 16 peers each keep one idle connection open") and passes. On the machines, with the binary of `38a52f099` and the vote streams on: 16 validators made 211 blocks and confirmed 1,000 transfers under 20 senders at 7.84 / 10.59 / 12.52 s (median / 95th / 99th), one sender 4.70 / 5.97 s; 25 validators made 179 blocks and confirmed 1,000 transfers at 8.15 / 11.52 / 12.87 s, one sender 5.02 / 7.16 s. I recomputed these from the raw records. Two reads found that it removes the fault and is safe to run on a test network, and asked for five corrections before a merge: a fully read request is dropped without an answer when a pass ends while all slots are busy; a pass end still waits on a half-received request; the new `connection` refusal is treated as a refusal of the vote; a thread that cannot be started stops the process; tests through the real accept loop. All five are written (`fc6a9f6c4` to `1bf1fe2f1`, each of the first four with a test that failed before), and a third read confirms them: nothing in the round can stop the chain, lose or duplicate a request, or hang a shutdown. That read left two smaller points, both older than the round: the write of an answer has no deadline for the whole answer, so a peer that stops reading a large answer can hold a pass end; and near 100 validators the thread count comes close to the units' `TasksMax=1024`. It also lists test gaps and three statements of mine to correct; all of it is in my last comment on the pull request. The runs on the machines were made with `38a52f099`, before these corrections, and are to be repeated with the final head. Three older faults outside the change are noted there as separate work (handler threads joined only at the end of a pass; one handler error ends the node at the end of the pass; the units restart only on failure). At 16 or more validators a rolling upgrade still meets the old fault on the validators not yet upgraded: upgrade all, or switch the vote streams off during the rollout. Every hunk in `transport_runtime.rs` will conflict with the parked #370, which rewrites the same regions.

**A second fault seen on the way.** A 16-validator chain that had stopped in the middle of a round did not come back after a restart of all validators: each validator's loop started at view 0 while its signer's durable round floor was above it (`validator_signer_stale_round: request is below the durable round floor`), so no timeout certificate could form. I started a new chain for the experiment. Not looked at in the code yet.

### `consensus`: Network P0s, section 3 (bloat)

[#490](https://github.com/postfiatorg/postfiatl1v2/pull/490), draft. `Task: task_d30c2707a24a6de556dde08c4e71bb5d`.

- **Where the bytes go** (`scripts/block-byte-account`, counted on one live block and on test blocks at 6, 16 and 25 validators): a block with one transfer is 195,549 bytes at 6 validators with every vote kept, and 92% of it is votes. Every validator's vote is stored three times: in the block certificate (6,929 bytes; it already leaves the key out), in the prepare certificate and in the precommit certificate (11,577 bytes each: the signature as hexadecimal 6,636, the public key as hexadecimal 3,923, the rest about 1,020). That third set is the part of the 30 KB per validator that the Network P0s page could not place. The 11.6 KB vote of #356 is on ML-DSA-65; on ML-DSA-87 in today's format a vote is 15,493 bytes.
- **The format** (`docs/specs/consensus-compact-vote-v1.md`, Part B, proposed): one binary vote set per certificate: the signer by its position in the committee list, a one-byte scheme tag, the signature as bytes, no key, the shared fields written once. Switched on by a genesis parameter of a new chain; with it absent every byte, id and root is as today. It answers O7 and O14 of the signatures spec.

| Scheme | Validators | Today | Compact | Change |
| --- | ---: | ---: | ---: | ---: |
| ML-DSA-65 | 6 | 195,549 | 88,671 | −54.7% |
| ML-DSA-65 | 16 | 496,938 | 221,681 | −55.4% |
| ML-DSA-65 | 25 | 768,198 | 341,390 | −55.6% |
| ML-DSA-87 | 6 | 262,273 | 122,059 | −53.5% |
| ML-DSA-87 | 16 | 668,342 | 307,785 | −53.9% |
| ML-DSA-87 | 25 | 1,033,814 | 474,942 | −54.1% |

- **The codec** (`crates/types/src/compact_vote.rs`): types, encoder and decoder with their tests. Not wired into block making or checking.
- **Checked:** the spec scored 88.83 at the full gate before its corrections. Three reads: a fact-check against the source, a read of the codec with an independent implementation (the golden vector and every size reproduced), and a read of the design. The codec held. The findings were in the spec: four gaps in Part B's rules (the proposal's signature was not tied to the proposer; the kind byte was not tied to its slot; positions were not tied to the verifier's own committee list; the certificate-id preimage was not written byte by byte) and two wrong statements. They are corrected in three commits: rules B13 to B18 are new and the three certificate-id preimages are written byte by byte with worked vectors. A confirming read found all 31 findings closed and rebuilt the three id vectors and the golden vote set from the spec's text alone. It found one reader of the votes that section 8.1 had missed, now added (`2ecdfb31`): the Task Node registry export, `tools/tasknode-validator-binding/registry.py`, which turns each block's precommit votes into daily participation and marks a validator not eligible below 0.95. It breaks under the new format until it decodes the vote set, and with quorum-only votes a healthy validator left out of the stored quorum counts as absent there.
- **Not checked:** the ML-DSA-87 sizes are arithmetic, no such vote was made. The Rust id functions arrive with the wiring and must reproduce the spec's vectors.
- **A point for the signatures spec:** today's v2 committee root does not cover a validator's scheme (open item C6 of the compact vote spec). Until it does, a vote's scheme tag is bound only for ML-DSA-65, so R10 and R18 of the signatures spec (ML-DSA-87 for validators) need C6 closed first.
- **The 4 MB frame:** a block's certificates and its batch travel in one frame. With a full 2 MB batch and all votes it stops fitting at 70 validators today (52 on ML-DSA-87) and at 163 (117) with the compact vote. The fast payment effects in that frame have no cap of their own (live block 1941 is 1,938,606 bytes, 1,713,362 of them such effects).

### `validator-service` and `wallet-proxy`: Network P0s, section 2, the live items

[#491](https://github.com/postfiatorg/postfiatl1v2/pull/491), draft. `Task: task_62b88aa0812ae3ff491a96cb89643133`. The proper repair chosen on 2 December for the slow answers (the follow-up of #415).

- Every block commit writes `rpc_read_summary.v1`; `rpc-serve` answers `status`, `server_info` and `fastpay_recovery_committee` from it when it names the tip and reads the store as before otherwise. The finality waiter and four reads in the transport use the same light read.
- A test written first counts database opens per answer: on `main` 1, 1, 6 and 1 for the four reads; with the change 0. The answers from both paths are equal on the test chain and on a copy of the live history. `scripts/release-replay-check` passes: 2,259 blocks, the same state roots and receipt ids. No RPC schema changes; nothing hashed, signed or stored in the chain changes.
- **On six machines**, with the proxy's defaults (FastPay warm-up on, keep-alive on) and 20 senders:

| The same run, first 4.5 minutes | `main` `8564eb18d` | #491 at `2e4e1d2a2` |
| --- | --- | --- |
| Confirmed / failed | 18 / 74 | 221 / 10 |
| Submit to confirmed, median / 95th | 49.5 / 111.3 s | 14.7 / 30.7 s |
| Longest gap between two blocks | 348 s, ended only by restarting `rpc-serve` | 23.8 s in 198 blocks |
| `status` from `rpc-serve` | 20.4 s, then failed | median 270 ms, 834 of 834 answered |
| "writer lease deadline exhausted" in `rpc-serve`'s logs | 130 in 31 minutes | 11 in 14 minutes |

  What stays slow there is the proxy: one request at a time per validator and a cap of 16 mutations in flight give the 95th percentile of 31 to 43 s, while the validators' round stayed at 2.0 s. Not all reads are off the lease yet: 11 still waited out the 20 s deadline.
- **Two reads.** The order of the commit steps held: no reader racing a commit gets a mixed tip, and every crash point leaves a consistent state or a fallback. Both reads found the same point: the FastPay committee health in the summary is built before the registry file is rewritten, so at a block where a key rotation takes effect it is reported against the old keys until the next block. One read also found that the summary is still accepted after a storage rebuild or verify at the same tip. Both are corrected, with four more points, in six commits (`159b1ff13` to `9f8a14728`): the health is built from the registry the commit writes; the summary is bound to the database file's path and inode and the tools that change the meta remove it first; a failed removal stops the commit before the database commit; `rpc-serve` validates the summary at start-up; CI tests on a chain with a FastPay committee and a NAV asset. The replay passes again. A third read confirmed the corrections and left small points (listed on the pull request); no chain with the block clock is tested. The summary adds 25 to 32 ms to a block commit on a copy of the devnet-2 history.
- The binary's `release-build-info` named `8564eb18`, not the branch's commit.

### Our open repairs

- [#467](https://github.com/postfiatorg/postfiatl1v2/pull/467) (`release-and-ops`): **merged** (`8d577d1ae`) after its checks passed on current `main`; `Task: task_5fd0dccdfd84ec393f3382b49db0e0af`. The four optional polish notes of its review are a small follow-up of mine: the remedy text when the host's `signer_mode` is unknown; requiring `signer_mode` to be `key-file` or `two-user` already in `verify_remote_committee_rosters`; one line in `docs/runbooks/safe-validator-rollout.md`; three more test cases.
- #471 (`wallet`): closed; #466 has the same fix with more hardening.
- [#403](https://github.com/postfiatorg/postfiatl1v2/pull/403) (`validator-service`, `execution-and-state`), `Task: task_a9f0558267402cd256ecb0c02eff8838`: the five points of the review of `36e1a4c48` are corrected in six commits (`d052582df` to `a533c4f6f`), each of the points 1 to 4 with a test that failed before. One helper, `GovernanceState::applying_validator_registry_updates()`, now serves every reader that derives applied state; I went through all 48 readers of the update list, 24 now skip refused updates, the seven committee-epoch counters among them. The replay of devnet-2 matches every root. Two reads of the round found the same 48 readers and no way for two honest validators to compute different results. They found four further points, which are my next round on it: the large `validator_set` value that is materialised before the authorization signatures are checked (the point of 1 December; it needs a bound); an update admitted before the gate whose root has gone stale still makes its activation height uncommittable (as on `main`); the refusal at activation compares sets of sharing ids, not pairs; and with six validators, three ids on one key, or two pairs, leave four distinct keys against a quorum of five, so the repair cannot reach its quorum. A second round corrects them in seven commits (`50685346e` to `215783032`), each of the four with a test that failed before; the replay matches every root again. Two reads of that round confirm it for the cases it targets, but one of them shows that the class is still open: every gap comes from registry updates admitted before the gate that activate after it. Two such updates on one root recorded in reverse activation order are neither applied nor refused, and replay then fails one block later (as on `main`); an update that is "not live-applicable" is skipped, not refused, and an ADMIT of that kind is applied one block late without the pair check; a repair that removes a validator can carry any new active set; under Cobalt authority the repair at six validators stays impossible. The details are in my last comment on the pull request. **Not ready; do not merge it and do not switch the gate on with this branch.** I do not correct these case by case any further: the next step removes the class (below).
- [#468](https://github.com/postfiatorg/postfiatl1v2/pull/468) (`validator-service`), `Task: task_5fd0dccdfd84ec393f3382b49db0e0af`: the four points of its review are corrected in seven commits (to `c8bcdcb32`). The red test was a fault of the test (block 1's vote can ride block 4 only inside the 30 s window, and a slow runner needs longer), with a second race behind it (the resend note was stamped before signing). A read of the round found one point still open: on a chain without the block clock my last commit left relays uncharged, where `main` charges one unit per vote. `63fabe9da` restores `main`'s charge and limit there, with a test that failed before; a confirming read found it closed. Seven small notes of that read are open; it merges after them and green checks.
- #406, #409 (`validator-service`): the review points of 1 December are still open; not touched today.
- #469: the end-of-session part of the 2 December handoff, corrected to the facts of that evening; merged.

## Next decision or action

Ours, in order:

1. #492: the points its confirming read left, the runs at 16 and 25 again with the final head, the merge; then the baseline at 12, 16 and 25 on `main`. The restart fault (the signer's round floor after a restart of all validators).
2. #491: its small points, then the merge; then the proxy's own part (one request at a time per validator, the cap of 16) and the run with one validator off.
3. #490: wire the compact vote behind the genesis parameter (writers, checkers, the id functions against the spec's vectors, the SP1 guests), in slices; its paper.
4. #403: let the gate take effect only at a height where no registry update is pending and no key is shared (on the new chain: the first block), and refuse an amendment that schedules it otherwise. Then no update from before the gate can reach an activation after it, and the refused list, the repair rule and `84c1e00ce` are not needed. If the live chain must switch the rule on while keys are shared, tell me and I keep the repair path and close the open cases on it. #468: its seven small notes, then the merge. Then #406 and #409.
5. Started on the live slowdown lead (the table `fastpay_version_fences` that is never emptied): not run today.
6. #370 (the encrypted validator link): its ten review points; not started. It will need a rebase over #492.
7. The receipt paper's machine check.

Yours:

| What | First asked | What it blocks |
|---|---|---|
| Quorum-only votes in a certificate, and which certificates a block keeps (the facts and the bytes for each are in the spec's section 8: at 16 validators on ML-DSA-87 all votes 307,785 bytes, quorum only 215,145, without the block certificate 208,379, precommit only about 108,000) | 2026-12-03 | the final shape of the compact vote; the 250 KB budget at 16 is not met by the format alone |
| The budgets of the Network P0s page. From today's numbers at 16 validators with #492: one transfer at a time confirms in 4.7 s at the median and 6.0 s at the 95th percentile; under 20 senders it is 7.8 s and 10.6 s, a good part of it the proxy's own queue. So "6 s at the 95th percentile at 16 validators" holds for a single transfer and needs a stated load beyond that | 2026-12-03 | the pass mark of the runs at 16 |
| Whether the v2 committee root covers each validator's scheme (C6 of the compact vote spec, with R18 of the signatures spec) | 2026-12-03 | ML-DSA-87 for validators on the new chain |
| #371's first point: how a block's proposer is identified in the block clock | 2026-12-02 | the second half of the block clock repair |
| The three questions of #398 | 2026-12-01 | closing the gate |
| A release from `main` signed with your keys | 2026-11-30 | the test of an outside machine following the chain |
| The work server's GitHub sign-in | 2026-11-23 | pushes from the server; every push goes through my laptop |

## References

- The Network P0s page: `big_milestone/pillars/12-network-p0s.md` on `superstructure/manifests`.
- [#492](https://github.com/postfiatorg/postfiatl1v2/pull/492): `crates/node/src/transport_runtime.rs`, `crates/node/src/main_parts/cli_dispatch.rs`.
- [#490](https://github.com/postfiatorg/postfiatl1v2/pull/490): `docs/specs/consensus-compact-vote-v1.md`, `scripts/block-byte-account`, `scripts/compact-vote-size-model`, `crates/types/src/compact_vote.rs`.
- [#491](https://github.com/postfiatorg/postfiatl1v2/pull/491): `crates/node/src/rpc_read_summary.rs`.
- [#356](https://github.com/postfiatorg/postfiatl1v2/issues/356): the one-machine capacity numbers these runs are compared with.
- On the work server: `~/l1v2-testnet/results-main3/`, `~/.cache/testnet-scale-20261203.md`, `~/.cache/compact-vote-20261203.md`, `~/.cache/rpc-read-summary-20261203.md`, `~/.cache/transport-slots-20261203.md`, `~/.cache/fix-round-403-20261203.md`, `~/.cache/fix-round-468-20261203.md`.

## Not checked

- The validators' own timings, the byte counters and the CPU figures of the machine runs are the runs' own tables; I recomputed only the confirmation times at six validators.
- 12 validators were not run; nothing above 25.
- What ML-DSA-87 verification costs at a realistic validator count was not measured: no validator vote on ML-DSA-87 exists yet. Today's CPU per block at 6, 16 and 25 on ML-DSA-65 is the baseline for it.
- The machine sizes differ a little between the two hosting companies (2 or 3 CPUs).
- #492 and #491 were not run with two binaries on one network, and #491 not with one validator off.
- The live slowdown lead of 2 December (`fastpay_version_fences`) was not tested today.
- No pull request of today is read clean by a second reader yet; each says so in its text.

## On the map

Checked on the map at 12:45 UTC, each pull request and task named above.

- Tied to a part and a task: #492, #490, #491 and #467, and the tasks `task_4c79cc272ab8235b9bee1d88ab0d0673`, `task_d30c2707a24a6de556dde08c4e71bb5d`, `task_62b88aa0812ae3ff491a96cb89643133` and `task_5fd0dccdfd84ec393f3382b49db0e0af`.
- The map places a pull request by the folders it changes, so #492 and #491 show under `validator-service` (their code is in `crates/node`), and #490 under `execution-and-state` and `release-and-ops` (`crates/types`, `scripts`), not under `networking` and `consensus`. The task of #490 shows under the Network P0s priority.
- Tied to a part, no task shown yet: #403 and #468. Their `Task:` lines were added to the pull request text today; `task_a9f0558267402cd256ecb0c02eff8838` (#403) is not in the map's Task Node snapshot yet.
- No part and no task: #469 and this handoff (documents only), and #398.
- Open pull requests show as open; only merged work counts toward a part.
- A second check at 13:11 UTC found none of these pull requests: the map's feed then listed commits and tasks only, no pull requests (500 items, the newest of ours from 1 December). The list above is the check of 12:45 UTC.
