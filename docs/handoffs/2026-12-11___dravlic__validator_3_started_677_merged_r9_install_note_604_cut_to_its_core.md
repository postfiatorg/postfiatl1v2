# validator-3 started, #677 merged, the r9 install note, #604 cut to its core

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-11 UTC

## BLUF

`validator-3`'s validator service was stopped cleanly at 00:14 UTC and not started again; its status service kept answering height 1700. I started it at 12:04 UTC and it was level with `validator-1` at 12:15 UTC (height 2189, same tip); at 12:55 UTC all six validators were at the same height. [#677](https://github.com/postfiatorg/postfiatl1v2/pull/677) is merged (`bdbb11942`), so `pq-testnet-1-r9` can be built from main; the install note is in block 2. [#685](https://github.com/postfiatorg/postfiatl1v2/pull/685) and [#686](https://github.com/postfiatorg/postfiatl1v2/pull/686) are merged.

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | `validator-3`: service started, level again | `validator-service`; Network P0s | done: level at 12:15 UTC, all six level at 12:55 UTC; nothing else changed on any validator | nothing |
| 2 | Late attendance relay over the open session, kept sessions, link key in memory ([#677](https://github.com/postfiatorg/postfiatl1v2/pull/677)); install note for `pq-testnet-1-r9` | `networking`, `validator-service`; Network P0s, latency | merged (`bdbb11942`, 12:43 UTC), 18 checks passed on its last head, read again on each fix commit | you or me: build r9 from main and roll it by the note; us: a small follow-up with tests only |
| 3 | Compact recovery filing, 25 validators and 64 inputs from a genesis switch-on height ([#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)) | `fastpay`, `consensus`; Network P0s, performance | open draft; core only; main merged in; state at 13:00 UTC | us: push, checks on the new head, merge after 14:30 UTC |
| 4 | Main's lane export identity record after #682 ([#685](https://github.com/postfiatorg/postfiatl1v2/pull/685)) | `release-and-ops`, `bridge-core` | merged (`b899c317f`); main's identity check green on it | nothing |
| 5 | The two tests promised on #681 ([#686](https://github.com/postfiatorg/postfiatl1v2/pull/686)) | `execution-and-state` | merged (`6613d9390`) | nothing |

## Current state

State at 13:00 UTC unless a time is named. Of my pull requests only #604 is open. One live step today: the start of `validator-3`'s validator service (block 1). Nothing else on any validator was changed.

### 1. `validator-service`: Network P0s: `validator-3`

`Task:` none. No pull request: nothing in the code was changed.

Found with a read-only login on `validator-3` (`149.28.63.106`): `postfiat-validator-3.service` was inactive since 2026-12-11 00:14:07 UTC. The stop was clean (stopped by the service manager, result success, exit status 0); no start followed. Its rpc service (`postfiat-validator-3-rpc.service`) and the signer service kept running, which is why its status still read height 1700. The clock was in sync, the disk 49 % used, memory free; the data folder's last validator writes were at 00:14, nothing half done. On the five other hosts I ran only `hostname` and, at 12:55 UTC, the `status` request.

Before (12:03:55 UTC): service inactive, height 1700, tip `49fbb990aa43…`; `validator-1` at height 2180 (both read from the host's local rpc port with a `status` request). Step (12:04:05 UTC): `systemctl start postfiat-validator-3.service`, exit 0, active since 12:04:06. After: height 1715 at 12:04:32, 1956 at 12:08:18 (about 64 blocks a minute), and 2189 at 12:15:47 with tip `90c58f55d48af56a` on both `validator-3` and `validator-1`. The process runs from `/opt/postfiat/releases/pq-testnet-1-r8`. Way back, not needed: `systemctl stop postfiat-validator-3.service`. Between 12:54:44 and 12:55:28 UTC all six answered the `status` request on their local rpc port: validators 0, 1 and 2 at height 2225 with tip `fb2241f9baed`, validators 3, 4 and 5 at 2226 with tip `46451d766f0d` (one block was committed while I read them).

The copy test still stands as the reason the code is not the cause: on six validators of `84a71dad5` (r8) on one test machine, a validator held back during a burst of five FastPay wraps caught up every time, in 40 seconds or less (paused before the burst: 20 s; paused in the middle: about 40 s; stopped and started in the middle: 15 s), also on main `247b96904` (11 s after a restart, 43 blocks behind). No crash, no storage error, no endless catch-up loop. Limits of that test: all six on one machine, the recovery committee switched on at block 1, no pruning.

Not checked: which command stopped the service; whether new blocks carry six votes; the services and settings of the other five hosts beyond their height.

### 2. `networking`, `validator-service`: Network P0s, latency: [#677](https://github.com/postfiatorg/postfiatl1v2/pull/677) and the install note for r9

`Task:` none. Merged by squash at 12:43 UTC as `bdbb11942` on top of `6613d9390`. Final head `48df3646b`: 18 checks passed, 1 skipped (rust-ci 48769318559, product-security-ci 48769318483, identity 48769318595, docs-build 48769318847). The identity job builds ELF `e675d665…be98` / key `0x000797f0…83c3`, main's program after #682, so #677 needs no record of its own. The diff against main is nine files in `crates/node` and the lock file.

What it changes:

1. The parsed link signing key is kept in memory in the node (`crates/node/src/transport_protocol.rs`); `crates/crypto_provider` is as on main. The key file is opened once per use; a key enters the cache only after the registration and algorithm checks; the cache holds at most 8 keys.
2. In a validator session, a request refused before its handler keeps the session only when the store refused it as busy (`storage_writer_busy`) and the refusal went out in full. Any other error closes it. Every request a session opens counts toward the per-connection limit, also when refused. A refusal or answer whose write fails or is cut short closes the session.
3. Every build with this change accepts a late attendance vote relay inside a validator session: the sender is the session's authenticated peer, and a relay that carries any `auth` is refused. The vote inside stays ML-DSA-87-signed and goes through the same checks as on the one-shot path. A session relay has its own pooled session, a 5 s deadline, and at most one relay in flight per peer.
4. `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY` is `one-shot` (default) or `session`. `session` needs `POSTFIAT_VALIDATOR_SESSION_HELLO` set to `v2` or `v2-only`, and registered validator profile links on the chain; otherwise the node refuses to start with a message naming both settings.

Measured on the version before the read fixes, on six validators (two each in New York, London, Singapore, empty blocks): round median 2.88 s with this change and #630's hello, both settings on, against 2.75 s on main; p90 3.34 s against 4.27 s; one validator's CPU about 81 % lower. On 25 validators the round went from 16.0 s to 3.1 s ([#678](https://github.com/postfiatorg/postfiatl1v2/pull/678)). The read fixes change refusal handling, not the relay path's cost; not measured again.

Checked: 29 new transport tests (120 in that file); each fix's test was run with the fix undone and failed; the connection tests ran three times in parallel without a failure. Read twice on 10 December; today the merge and each of the three fix commits were read again. No serious finding open; the mediums were fixed or shown not to hold (`crates/storage/src/transactional/generation.rs:399-417`). Open are test gaps only, for a follow-up pull request with tests only on the next working day: a relayed vote recorded through the session path on a real chain; a busy refusal from a really held store lease; the two start checks through the real start path. A network with r8 and r9 validators together was not run.

**Installing `pq-testnet-1-r9`** (install note; it works for either side):

*What to build.* Build from `main` at or after `bdbb11942` with the line r7 was built with: `cargo build --release --locked -p postfiat-node --bin postfiat-node --features new-devnet-accounts` (the feature is not a default). All six validators get the same build, with the same `postfiat-node` SHA-256, under the signed deployment manifest (`docs/runbooks/signed-deployment-manifest.md`). The isolated signer (`postfiat-node validator-signer-serve`) runs from the same binary and is restarted together with its node; #633 raised the signer's request limit, and a signer left on r8 keeps the old 1 MiB limit.

*What r9 contains beyond r8 (`84a71dad5`) that changes what a node does.* #673: the keyed commit counts a direct FastPay fee burn once in its supply check (no activation height). #681: on a chain with a root-key hash, the governance receipt check requires the header's receipt count to equal the number of receipt ids (no activation height; no receipt, state or root changes). #674: a validator session stays open when the listener cannot write its event log line for the hello. #676: a validator connection gets the long session limit only after its first sealed request. #633: the isolated signer's request limit follows the largest legal block record. #630: the validator session hello can be signed with the ML-DSA-87 vote key (`POSTFIAT_VALIDATOR_SESSION_HELLO`, default `v1`). #677: above. #675: repairs to the 9 December merges that main's checks found. Your merges in the same range: #682, #683, #615, #395, #532, #461, #460 and tooling (#495, #592, #594, #344).

*Order of the roll.*

1. Before the first validator: all six at the same height, tip and state root (`postfiat-node status --data-dir <dir>` on the host, or the rpc `status` request), read twice a few blocks apart; each connected to its five peers; the r8 units and binary backed up per host (as the r6 units were for r7, under `/etc/postfiat/releases/pq-testnet-1-r8/rollback-units/`). A validator that is behind is brought to the tip first, or rolled last.
2. One validator at a time, both settings unset: stop node and signer, install the r9 binary and units, start signer and node.
3. After each, before the next: it reports the r9 binary, catches up and commits at least 10 new blocks with the other five; its stderr shows `INFO validator session hello setting=v1` and `INFO validator attendance relay setting=one-shot`; its peers show it connected; no view change.
4. When all six run r9 with both settings unset, run like that for an hour before switching any setting.

*The two settings.* Both are read at start. A setting is either left out or valid; any other value, including an empty one in a unit file, stops the node at start. `POSTFIAT_VALIDATOR_SESSION_HELLO` is unset, `v1`, `v2` or `v2-only`; `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY` is unset, `one-shot` or `session`. Every r9 node accepts a v2 hello and a relay over the session whatever its own setting; the settings only choose what it sends.

1. `POSTFIAT_VALIDATOR_SESSION_HELLO=v2`: only when all six run r9; one validator at a time: set it, restart, check it reconnects to all five peers and commits, then the next. An r8 node refuses a v2 hello. (`v2-only` is not needed.)
2. `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session`: after step 1 is done on all six and they run cleanly; same order. A node on r8 closes a session that carries a relay. r9 enforces the order: with `session` and the hello unset or `v1`, the node refuses to start and names both settings (a v1 hello is signed with the slow link key, so the relay session would not open inside its 5 s deadline). On a chain without registered validator profile links, `session` stops the node before it binds its port.

With both settings unset, r9 sends the same messages as r8 (`transport_session.rs:112`, `transport_runtime.rs:3292`). A run with r8 and r9 validators together was not done and is the open test of this release, so the roll keeps that time short: one validator after the other, no pause between them beyond the checks above. What was run: a six-validator network on `84a71dad5` and one on main with #677 and #630 (both settings on), each with all six on the same build ([#678](https://github.com/postfiatorg/postfiatl1v2/pull/678)).

*Way back for one validator.* While both settings are unset: stop node and signer, put the r8 binary and units back from the backup, start, check it catches up; the data directory is used as it is (no change to the storage format was found between `84a71dad5` and r9). After a setting was switched: first take the settings back on all validators (relay, then hello), one restart at a time, and only then put r8 on the one validator. A return to r8 on a running network was not tried.

*The first hour.* Height, tip and state root equal on all six; block time and round time near the values before the roll; no view change. One session per peer and no repeated hellos to the same peer (with the relay on, one more session per peer). Refusals `late vote relay refused by validator-X: <reason>` and `storage_writer_busy` counts against the values before; repeated skips toward one validator point at that validator. The isolated signer answers no "request too large". Late attendance votes recorded for every validator.

### 3. `fastpay`, `consensus`: Network P0s, performance: [#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)

`Task: task_4b14803a9d2242db987c0c16739856f7`. Open draft; core only. Not merged.

The browser wallet filing and the isolated signer's FastPay guard are taken out and wait on branches `fastpay-compact-filing-browser-wallet` and `fastpay-compact-filing-signer-guard` (no pull request yet); together with #604 they give exactly the tree of `ad3c7bb1a`. Main `247b96904` was merged in (`ad3c7bb1a`): in `crates/node/src/keyed_ledger/certified.rs` #673's rule stays as it is, and #604 only passes it the FastPay rules of the block's height; `wallet-proxy/test_private_actions.js` is main's version; the proof inventory keeps #604's reason record. All 20 checks passed on `ad3c7bb1a` (3 skipped); its lane export identity job builds ELF `e6fc89f5…f6db` / key `0x00c4b908…3941`, so #604 moves the program and gets its own record as the last commit. Main `bdbb11942` (#677) is merged in before the push; the new head goes to GitHub at about 13:15 UTC, the record as a second push, the merge after the 14:30 UTC meeting.

Fixes today, each with a test that fails without it: mempool admission takes its height and ledger snapshot from the same parent, and a block committed in between is a retryable conflict (`dd1b089f6`); a text filing whose finality lookup fails on storage gets a retryable error, not "must be compact" (`69ee6a0ea`); the form check reads no chain tip on a chain that cannot switch (`0901585d7`); the FastPay RPC v2 server answers a tip of another chain with a permanent error and opens its store once per connection (`f5883f60c`, `432e0b191`); the anchored-effect test checks the expiry refusal on the proposal path (`404f5ada5`). The two medium review points are fixed and were read by two readers. The last small points (a stale usage line, a store error mapped to a non-retryable code, a second height read on a chain without the field) are written and tested and not read by a second reader yet.

Known limits this change does not widen, written into #604's text: a text filing admitted just before the switch-on height can stay pending at that height; the proposer drops it, and a block that carries it gets a rejected receipt that applies nothing. After an operator prunes history below the default window of 50,000 blocks, a retried recovery filing for a lock settled before the prune gets the form refusal; no value moves. Until the signer guard is merged, a network that sets the switch-on height and keeps validator keys in the isolated signer refuses orders with 17 to 64 inputs at the signer; such payments wait for recovery, and no wrong block is signed.

Tested: the keyed commit tests of #673 and #681; the whole `fastpay_profile_limits` file (10 tests, including the 25-validator chain with 64 inputs); the signer, RPC and validator-loop tests; the wallet tests; fmt and the workspace clippy.

The benchmark: round time is measured on 6 and 25 machines with empty blocks ([#678](https://github.com/postfiatorg/postfiatl1v2/pull/678)). With payments on 25 validators it needs #604's core merged; next week.

### 4. `release-and-ops`, `bridge-core`: the lane export identity record

[#685](https://github.com/postfiatorg/postfiatl1v2/pull/685), merged as `b899c317f` (11:04:57 UTC). `Task:` none. Since #682 (`797bd1040`) the `pft-lane-export-identity` check failed on every commit of main: #682 added fields to `crates/types/src/core_chain.rs`, which the lane export program builds from, so the program no longer matched its record. #685 records the new identity, ELF `e675d665888dd3ba5879d4fca6a146364aa2116cf8c6c5949363a7160c81be98` and key `0x000797f05ed82e4e0b7069da4821224cd4f9e1bc068de72489fa5635bf3b83c3`, from the push run 48664223679 and the dispatch run 48751172908 on `247b96904`, which built the same ELF and key. Only the record files changed (the ELF, `program-info.json`, `releases.json`, the proof inventory entry, the README). After the merge, main's identity workflow succeeded (run 48769691787): committed and rebuilt identity are equal. Nothing pins a lane export key yet (`verifier_pins` is empty); any prover or verifier you set up for this program should take the new identity.

### 5. `execution-and-state`: the governance receipt count tests

[#686](https://github.com/postfiatorg/postfiatl1v2/pull/686), merged as `6613d9390` (11:21:55 UTC). `Task:` none. In the review of #681 I promised one ordinary test for each of the two branches of the governance receipt count check in `verify_archived_payload` that #681 left as they were: the keyed engine without a root key, and no keyed engine. Both use the existing registry rotation fixture in `crates/node/src/tests/consensus_history.rs`: each checks that the stored governance block passes and that the same block with its receipt count changed by one either way is refused. The keyed caller of that fixture (`live_and_replay_execution_parity_at_registry_activation`) ran in no CI step until now; it gets one in `release-node`. Tests only, no production line. 18 checks passed, 1 skipped; both new tests ran in CI; read by a second reader, nothing to fix. The follow-up comment on #681 is posted ([comment](https://github.com/postfiatorg/postfiatl1v2/pull/681#issuecomment-7618794051)).

### Your handoff of 11 December, item by item

- Unstick `validator-3`: block 1, done.
- Finish and merge #677, then roll r9: #677 is merged (block 2); the roll is open, see the table below.
- The dormant activations after r9 (`orchard_delivery` #660 and others): after r9 runs on all six; no change from me.
- Ops housekeeping on your machines: yours.
- `validator-2`'s host (`66.42.48.39`) applying blocks 2 to 3 times slower: not looked at today.
- #604 for review and merge: block 3.

## Next decision or action

Ours, in order:

1. #604: push the new head with main merged in (about 13:15 UTC), checks, its own lane export identity record as the last commit, merge after 14:30 UTC; then the browser wallet and the signer guard pull requests; the FastPay spec sync for the 25-validator and 64-input details after #604 merges.
2. #677: a follow-up pull request with tests only (next working day).
3. The benchmark with payments on 25 validators once #604's core is merged: next week.
4. A test that sets `fastpay_pruning_v1_activation_height` and the switch-on height in one genesis.

What only your side can do:

| What | First asked | What it blocks |
|---|---|---|
| Who rolls `pq-testnet-1-r9`, and when: build from main at or after `bdbb11942` and follow the install note in block 2; it works for either side | 2026-12-11 | the speed changes and the repairs on the network |
| The activations after r9 (`orchard_delivery` #660 and others), once all six run r9 | 2026-12-11 | those features |
| Ops housekeeping on your machines; `validator-2`'s slow host | 2026-12-11 | nothing of mine |
| After #685: prover or verifier pins of the lane export program take the new identity in block 4 | 2026-12-11 | your proofs on the new main |
| After #604: a root-key network above 7 validators sets `fastpay_compact_recovery_activation_height: 1` in its genesis, builds nodes and wallets from that code, and starts isolated signers with `--genesis-file` | 2026-12-08 | more than 7 validators |
| Which items of your list of 10 December (Tier A, B, C) do you want from me? My lean: the round, #604 and my drafts first; Tier C in `networking` and `mempool-and-ordering` after | 2026-12-10 | the order after this week |
| The Task Node's 7 validators and 16 inputs, taken from the chain: mine, or with your Task Node work? | 2026-12-10 | the Task Node on a 25-validator chain |
| The two Arc recovery guests (header sync, refund) in the proof inventory | 2026-12-10 | a complete inventory |
| When should ML-DSA-87 in the bridge proofs start, against the next Lean suites? My lean: finish order of work 1 first | 2026-12-09 | the order of the next weeks |
| Must the new bridge programs still prove older ML-DSA-65 networks? Has the validator set of `postfiat-testnet-1` changed since its genesis? Must the bridges follow a `Retire` switch to SLH-DSA-SHA2-256s votes? Hold the deploy of #586 and #608 until ML-DSA-87 is in the proofs? | 2026-12-09 | the bridge pull requests |
| Is devnet-2 (`v0.5.0-devnet2`) switched off? If so, I drop the port of #601 to its release branch | 2026-12-09 | the port of #601 |
| Research as its own kind on the map, or `[[docs]]` entries as in #585? | 2026-12-07 | how research records are listed |
| With an activation height above 1, one rule for the committee below it everywhere? | 2026-12-07 | nothing while the value is 1 |

## References

- The handoff this one answers: your handoff of 11 December ([#684](https://github.com/postfiatorg/postfiatl1v2/pull/684)).
- Ours today: [#677](https://github.com/postfiatorg/postfiatl1v2/pull/677), [#604](https://github.com/postfiatorg/postfiatl1v2/pull/604), [#685](https://github.com/postfiatorg/postfiatl1v2/pull/685), [#686](https://github.com/postfiatorg/postfiatl1v2/pull/686); named: #673, #674, #676, #633, #630, #681, #675, [#678](https://github.com/postfiatorg/postfiatl1v2/pull/678).
- Yours named here: #682, #683, #660.
- Runs: 48664223679 and 48751172908 (lane export identity on `247b96904`); 48769691787 (main after #685); for #677 `48df3646b`: rust-ci 48769318559, product-security-ci 48769318483, identity 48769318595, docs-build 48769318847.
- Priority pages: The new chain and Network P0s (`big_milestone/pillars/12-network-p0s.md`), on `superstructure/manifests`.
- Yesterday's handoff: [`2026-12-10___dravlic__round_time_measured_on_6_and_25_machines_and_the_checks_on_main_sorted.md`](2026-12-10___dravlic__round_time_measured_on_6_and_25_machines_and_the_checks_on_main_sorted.md).

## Not checked

- `validator-3`: which command stopped the service; whether new blocks carry six votes; the other five hosts' services and settings (their heights were read at 12:55 UTC).
- #677: a network with r8 and r9 validators together; a return from r9 to r8 on a running network; the 5 s relay deadline on the live machines; the three test gaps in block 2.
- #604: GitHub's checks on the new head; the node FastPay suites in debug; a 25-validator network under FastPay load with 64-input filings.

## On the map

Result of `bin/superstructure.py check` on this file at 12:48 UTC: 4 of 30 named items show on the map tied to a part and a task. Of the work of today, #677, #685 and #686 are merged and on the map with a part but no task; #604 is open and ties to a part and to `task_4b14803a9d2242db987c0c16739856f7`. The map places #685 under `bridge-core` only (this handoff names `release-and-ops` too) and #686 under `validator-service` (this handoff names `execution-and-state`); it places #604 under more parts than `fastpay` and `consensus`, and `fastpay` does not appear for it. The validator-3 step has no pull request and no task: it shows only as this handoff's block 1. The other items without a task are the earlier merges named for reference (#673, #674, #675, #676, #678, #681 and others).
