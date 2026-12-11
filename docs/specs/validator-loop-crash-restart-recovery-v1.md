# Real Validator-Loop Crash-and-Restart Recovery Verification v1

**Status:** Specification (normative engineering contract). The harness, cutpoint hooks, benchmark registration and Lean extension specified here are unmerged at `c845b0632`. No run or proof result is claimed.

**Version scope:** `postfiatl1v2` `main` at `c845b0632` (`c845b063211e3fe728813d6d34cfa17b9f028632`).

**Components:** `postfiat-node` (`validator_loop`, `validator_signer`, `validator_signer_guard`, `consensus_v2_store`, `consensus_v2_finality`, `vote_locks`, `storage_commit`, `storage_vote_guard`), `postfiat-storage` (`transactional`), `formal/lean/consensus-v2` and the SuperStructure Tier 2 catalog (`l1.consensus.crash_restart_soak`).

## 1. Problem, coverage and limits

A validator can spend a round without sending a vote. Its node can record a prepare authorization before its signer sees the request. Its signer can record the request before producing the signature. Its store can advance the chain before a reader sees the new tip. Recovery must preserve each decision already made, including one no peer observed, and still reach the same finalized history as the surviving validators.

**Boundary.** Run disposable committees on one Linux host, with separate processes, keys, sockets and stores, loopback TCP and real signatures. Kill processes at named instructions. Keep the filesystem and kernel running. This tests process death, restart, explicit write errors and the specified damaged-file controls. It establishes neither power-loss durability nor recovery from a rolled-back disk, loss of every copy of a required batch, or permanent loss of quorum. It gives no evidence of operator independence, cross-host timing or packet-loss resilience. WAN experiments belong to [Network Benchmark v1](network-benchmark-v1.md). Section 6 proves properties of an abstract machine under explicit hypotheses. It does not verify Rust, the kernel or the storage engine.

### 1.1 What the existing checks exercise

| Baseline at `c845b0632` | Boundary reached | Boundary left untested |
| --- | --- | --- |
| `crates/node/src/bin/postfiat_cobalt_liveness_simulation.rs:52`, `121-170`, `406`, `1252-1253` | Six `SimulatedDomain` instances serve `CobaltShadowService` on loopback threads. `restart` sends `CobaltShadowRpcRequest::Shutdown`, joins, drops and reopens with `CobaltShadowService::open`. The checks require `!probe.live_authority && !probe.controls_block_consensus` and set `"simulation_only": true`. | No `transport-validator-node` process or `SIGKILL`. The shadow restart never drives the live validator loop, signer guard, v2 safety store, proposal locks or ordered commit path. |
| `scripts/run-prod-soak:21-44`, `crates/node/tests/prod_soak_harness.rs:13-31`, `93-155`, `crates/node/tests/local_chain/mod.rs:372-450` | Four pairs of `transport-validator-serve` and `rpc-serve`. `place_key_in_data_dir` supplies a file key. Transport uses `--unsafe-devnet-file-signer`. After transfer finality and tip convergence at `h == stop_at`, the test kills both services for a validator distinct from the next two proposers (`p1`, `p2`), then restores it two blocks later. | No live proposer loop, separate signer, `state.json` or `lanes.wal` restart. The schedule forces no view change or timeout certificate (TC) and runs neither offline verifier. |
| `crates/node/src/consensus_v2_delayed_certificate_tests.rs:179-275`, `crates/node/src/validator_signer_guard/tests.rs:75-114`, `666-743`, `876-878`, `crates/node/src/validator_signer_guard.rs:57-83` | In-process delayed precommit, restored round floors, phase order and test-only `faults::FAIL_SYNC`. | No kernel kill in an executing multi-process round with concurrent lane traffic. |
| `crates/node/tests/validator_signer_six_chain.rs:468-563`, `1192-1259` and `crates/node/tests/fastswap_local_six.rs:1233-1304` | Real signer outage, restart and conflicting request checks already exist, including payment and swap cases. | Killing a signer from the driver does not place death between a particular write and its corresponding signature or send. |
| `crates/node/tests/cold_start_same_dir.rs:190`, `438-474` | A debug fault returns `storage_writer_busy` during local apply. Peers receive the certified block and all services restart. | This tests a returned error and catch-up through `transport-validator-serve`. It leaves the mid-write death of the proposer loop untested. |
| `formal/lean/consensus-v2/Main.lean:101-190` and `formal/lean/consensus-v2/README.md:46-54` | In-memory 1701/1707 replay, proposal-lock burn at 1707, timeout-QC merge and same-view timeout followed by precommit. | The model explicitly excludes networking, timers, delivery, the validator loop, storage and restart. |

### 1.2 How to read the contract

Section 2 describes existing behavior. Sections 3–7 prescribe work. Source locations in those sections identify existing insertion points or comparison cases. All new names, paths, selectors, measurements and theorem signatures are requirements. Section 5 pins the separate catalog checkout independently. In source citations below, Rust source paths without a `crates/` prefix start at `crates/node/src/`. Subsequent bare line ranges refer to the last named file. QC means quorum certificate. WAL means write-ahead log.

**Notation**

| Symbol | Meaning |
| --- | --- |
| `P_node`, `P_signer` | The `transport-validator-node` and `validator-signer-serve` processes. A suffix `/<index>` identifies the validator. |
| `H_start`, `N_blocks` | Final offline setup height of the fixture and number of requested primary blocks, respectively |
| `H`, `v`, `B` | Target height, view and v2 block reference |
| `n`, `f`, `q` | Committee size, tolerated unavailable validators and quorum |

## 2. Durable state across a crash at `c845b0632`

### 2.1 Proposal, vote, safety record and signer

There are three distinct serialization boundaries. The proposal mutation guard ends after directory sync. The node’s height guard spans vote signature construction. The signer's directory lock lasts for the process, and each reservation takes only its own record's mutex. No single transaction spans the node and signer.

| Order | Predicate and write | Source |
| --- | --- | --- |
| 1. Check the proposed view | In `transport_peer_certified_batch_round` the local proposer first calls `consensus_v2_proposer_view_spent`. A different recorded proposal hash or a prepare, precommit or timeout at or above the round spends it. Then `consensus_v2_required_reproposal` compares the whole reconstructed block reference with the TC's `high_qc.block` when present, before signing locally or requesting a remote proposal. | `transport_runtime.rs:7146`, `7295-7349`, `block_finality.rs:5728-5782`, `consensus_v2_finality.rs:203-235` |
| 2. Check the parent before reserving or signing | `storage_vote_guard::require_unambiguous_storage_for_vote` checks genesis, ledger profile and governance. Before activation the extra parent checks return early. At activation the selected backend must authenticate the parent at `H−1`, including the expected hash when supplied. | `storage_vote_guard.rs:3-146`, `block_finality.rs:3040-3045`, `5624-5629`, `consensus_v2_finality.rs:114-124`, `304-308`, `356-360`, `511-512` |
| 3. Reserve a proposal hash | For a target with a proposal hash, `acquire_vote_lock_mutation_guard` locks `block_proposal_vote_locks/.vote_lock_index_mutation.v1` exclusively. After the index and any existing lock are checked, `write_new_block_proposal_vote_lock` atomically writes a temporary name and hard-links it to the v2 slot `<H>.<v>.<lock_id>.json` derived from height, view and validator. The caller rechecks any competing entry. Even on retry, `sync_lock_directory` must complete before the guard is released and proposal signing begins. | `vote_locks.rs:17-23`, `84-91`, `158-252`, `602-677`, `764-767`, `block_finality.rs:5671-5686` |
| 4. Authorize a v2 vote | `with_safety_guard` calls `guard.lock()` for an exclusive file lock on `consensus-v2-safety/height-<H>.guard`. The guarded operation reads `ConsensusV2SafetyState`, authorizes the vote, persists any required QC and safety state, then calls `after_persist` before releasing the lock. Prepare has no precommit QC write. Precommit first calls `write_verified_consensus_v2_qc_locked` for the **prepare** QC, then `write_consensus_v2_safety_state` with the new lock. | `consensus_v2_store.rs:249-282`, `297-358`, `904-912`, `965-976`, `consensus_v2_finality.rs:297-380` |
| 5. Reserve at the daemon | `SignerGuard::reserve` checks the decoded slot, chain, genesis, minimum height, sibling floors, family mark and advance allowance. A fresh reservation writes the next sealed state before replacing the in-memory state and returning success. The daemon then invokes `signer.sign`. | `validator_signer_guard.rs:700-835`, `903-965`, `validator_signer.rs:843-883` |
| 6. Release the signed artifact | The daemon fills the signature response. The node obtains the signed artifact before `write_transport_frame` sends the vote response or certified delivery begins. The loop selects local apply before deferred certified sends. A queued job is distinct from peer receipt. | `validator_signer.rs:869-877`, `consensus_v2_finality.rs:730-753`, `transport_runtime.rs:4754`, `7980-8051`, `8125-8240`, `validator_loop.rs:2578-2604` |

**Storage refusal.** The transactional branch checks configuration, domain, activation, a full verification mark, tip, parent block and last ordered batch where applicable. The ordinary path checks for conflict between the cached and authenticated ledger. Ledger, governance, shielded, bridge and validator registry must all exist. The keyed branch checks the engine parent and registry. The JSONL branch checks tip, history count, state root and registry. Failure is `storage_vote_blocked_ambiguous_local_state` (`storage_vote_guard.rs:3-146`). A missing generation pointer and a lagging reader sidecar have different remedies.

**Round floor.** For a fixed height and committee domain, omit absent marks and require \(r \ge \max(r_P,r_C,r_T)\). At equality, fresh signatures follow `prepare < precommit < timeout`. The following inequalities apply to every present mark. They impose order without requiring that every preceding phase occurred.

| Fresh authorization at `r` | Prepare mark | Precommit mark | Timeout mark |
| --- | --- | --- | --- |
| Prepare | `r > r_P` | `r > r_C` | `r > r_T` |
| Precommit | `r ≥ r_P` | `r > r_C` | `r > r_T` |
| Timeout | `r ≥ r_P` | `r ≥ r_C` | `r > r_T` |

See `docs/architecture/consensus-signing-rounds.md:3-28` and `crates/ordering_fast/src/consensus_v2.rs:1073-1093`, `1120-1155`, `1187-1243`, `1459-1505`. `authorize_consensus_v2_prepare_vote`, `authorize_consensus_v2_precommit_vote` and `authorize_consensus_v2_timeout_vote` call `require_consensus_v2_monotone_round`. Precommit advances `highest_precommit_round`, sets `locked_qc` and raises `high_qc` when appropriate. An authorization consumes the node round even if the callback fails.

**Node files.** The prefix is `epoch-<committee_epoch>-<committee_root>`. Safety lives at `consensus-v2-safety/<prefix>-height-<H>.json` and QCs at `consensus-v2-qcs/<prefix>-<certificate_id>.json`. `atomic_write` creates a temporary file, writes and calls `sync_all`, checks, renames and calls `sync_parent_dir`. A malformed safety file or wrong schema, domain or height fails the read. Absence triggers a legacy `height-<H>.json` lookup, then initial safety only if both are absent. `read_stored_consensus_v2_qc` checks the certificate ID, domain, full reference and historical evidence. A missing namespaced QC triggers a legacy lookup. Missing legacy evidence or another legacy domain yields no QC. A mismatched reference fails. Protect the directory against deletion. See `consensus_v2_store.rs:24-26`, `183-228`, `330-358`, `426-489`, `904-962` and `crates/storage/src/lib.rs:3076-3104`, `3181-3183`.

**Signer files.** Initialization creates the guard directory with mode `0700`. `checked_directory` and `owned_private` check effective ownership, type and zero group/other bits. Ancestors must be owned by the signer or root, with a root-owned sticky exception for writable directories. `take_lock` opens `<guard>/lock` with `O_NOFOLLOW`, takes the exclusive lock and removes orphan `state.*.tmp` files. Reopen checks the seal, state shape, key set and domain. A configured minimum can only rise (`validator_signer_guard.rs:319-420`, `497-594`).

For guarded consensus slots, `decode_slot` precedes domain and `min_height` checks. `refuse_cross_phase_regression` compares four sibling families, prepare and precommit votes plus the two timeout phases. A newer sibling round refuses even an old exact request. A later phase in the same round permits an existing slot retry. Two different timeout phases cannot both sign. Proposals and legacy contexts have their own families. The same current slot and digest returns success. A different digest returns `validator_signer_double_sign`. Earlier rounds return `validator_signer_stale_round`. Fresh advances debit `Allowance` at `ALLOWANCE_STEPS_PER_SECOND = 8` with `ALLOWANCE_CAP = 28_800` (`validator_signer_guard.rs:37-38`, `755-849`, `886-965`, `1241-1250`).

`SignerGuard::reserve` persists the family mark through `persist`, which calls `write_state`. Encode `SealedState` with `hash_hex(SCHEMA, &encoded)` → create `state.<pid>.<ns>.tmp` exclusively, `0600` and `O_NOFOLLOW` → write → `sync_file(false)` → rename to `state.json` → `sync_directory`. Only then update memory and allow ML-DSA signing (`validator_signer_guard.rs:71-87`, `424-454`, `609-611`, `829-835`). This is a snapshot of family maxima. It cannot by itself establish a complete history of emitted messages.

### 2.2 Timeout, view recovery and the locked batch

| Artifact below the data directory | Producer and ordering | Restart rule |
| --- | --- | --- |
| `consensus-v2-safety/<prefix>-height-<H>-view-<v>.timeout-vote.json` | Under the height guard, `consensus_v2_timeout_vote_once` authorizes using the current high QC, writes safety, calls the signer, then atomically writes the signed v2 vote (`consensus_v2_store.rs:786-870`, `consensus_v2_finality.rs:505-549`, `crates/types/src/consensus_v2_types.rs:171-192`). | A cache hit requires matching domain, round and validator, `highest_timeout_round ≥ requested round`, resolved QCs and a verified signature. A valid hit returns the stored vote. A malformed or inconsistent hit fails. A crash after safety but before cache publication leaves no cached retry entitlement. |
| `validator-loop/timeouts/h<H>/v<v>/own-<node>.json` | `send_timeout_vote` calls `create_block_timeout_vote`. The ordinary wrapper signs its own timeout before obtaining the v2 vote, carries the referenced QC, validates and atomically writes the file. The loop records the local vote and broadcasts `VALIDATOR_LOOP_TIMEOUT_SCHEMA` with any prior TC (`block_finality.rs:3663-3723`, `storage_commit.rs:1926-1932`, `validator_loop.rs:114`, `1159`, `2303-2391`). | A retry reuses the **inner** cached vote. On the storage ambiguity error the loop immediately calls `read_tip_height_authoritative` and returns to the loop (`validator_loop.rs:1372-1397`, `2340-2357`). |
| Same directory, `vote-<validator>.json` and `certificate.json` | `try_form_timeout_certificate` tries the highest quorum first. Vote inputs use `std::fs::write` without explicit sync. The aggregate uses `write_block_timeout_certificate_file` and **atomic replacement** (`validator_loop.rs:2166-2221`, `block_finality.rs:4001`, `storage_commit.rs:1938-1944`). | Death during the temporary write leaves an absent or previous canonical TC. Partial temporary bytes never count as a TC. |
| Same directory, `received-certificate.json` | `absorb_inbox` verifies the incoming TC in memory before creating files. The canonical received copy uses `std::fs::write` without explicit sync (`validator_loop.rs:2073-2114`, especially `2102`). | A short received file is possible. Reparse and reverify before use. |

`adopt_certificate` rejects an older view or wrong height, records `view_change`, broadcasts the TC, advances to `certificate.view.saturating_add(1)`, trims older votes and failed aggregations, sets the heartbeat position and retains the TC, path and new timer (`validator_loop.rs:2255-2301`). The test excludes view overflow.

At startup `run_validator_loop` reads status and calls `reconcile_transactional_tip_sidecar`. `enter_height` starts at view zero, prunes and invokes `adopt_saved_timeout_certificates`. The retention constant is 16 heights. The sweep removes parseable height artifacts strictly below `H.saturating_sub(16)` and handles orphan requests separately (`validator_loop.rs:102`, `1421-1547`, `1620-1633`, `1775-1810`). It scans both canonical TC names at the current height in descending view order, checks the path against the contents, calls `verify_block_timeout_certificate` and adopts the first valid candidate. Each rejected candidate produces `saved_certificate_refused` (`validator_loop.rs:1813-1881`).

This path needs no fresh view-zero signature. After every loop loses its in-memory view, a surviving verified TC covering the persisted floors lets one restarted validator advance and carry its peers with it. Without a sufficient saved TC, progress requires peer evidence, a quorum of usable timeout votes or finalized catch-up. Merely skipping a torn file supplies none of those.

For a TC with a high QC, `find_reproposal_batch` searches each `validator-loop/rounds/h<H>-*/` for the pair `round/block-proposal.json` and `batch.json`, then the newest `MAX_REPROPOSAL_REQUEST_FILES_SCANNED = 512` files matching `<vote-dir>/requests/*.proposal.json` with paired `*.batch.json`. Height and `proposal_payload_commitment == qc.block.payload_hash` must match. The raw proposal payload field alone is insufficient. The proposer copies the batch or emits `reproposal_batch_missing`. It cannot substitute fresh mempool contents (`validator_loop.rs:111`, `2396-2455`, `2500-2527`).

### 2.3 Ordered commit and partial writes

At the proposer, prepare QC → precommit collection → precommit QC → commit assembly precedes local application (`transport_runtime.rs:7867-7918`, `7994-8051`). A voting validator has already advanced its own floors at `(H,v)` before the corresponding signature. A follower that missed the round can apply a certified block without having voted. Never infer its signing history from the tip.

`write_ordered_commit_with_journal_timed_locked` takes an existing `StorageMutationLock`, builds the delta and calls `pq_pool::persist_pending` if it contains shielded state. Backend and scheduled activation select one of two paths (`storage_commit.rs:2798-2886`).

**Activated transactional store.** Require a configured generation. The delta is an in-memory input here. The code does not first publish an ordered commit journal.

1. `apply_transactional_ordered_commit_delta` derives the expected and new tips, ordered history and optional registry bytes. `remove_rpc_read_summary` must succeed before the database transaction starts. This prevents a stale summary and a stale generation sidecar from agreeing on an obsolete tip (`storage_commit.rs:2929-2968`).
2. For the keyed engine, `prepare_commit` precedes `commit_engine_domains`. The ordinary path calls `commit_with_encoded_ledger` (`storage_commit.rs:2973-3012`). Both enter `commit_and_encode`. One redb write transaction with `Durability::Immediate` checks the expected tip, writes the block, receipts, archive entry, ordered history, updated domains and new metadata, then commits. A matching new tip takes the verified idempotence branch. A commit error requires reauthentication. The keyed path records redo in the transaction and separately advances its engine parent. See `crates/storage/src/transactional.rs:1693-1749`, `1751-2070`, `3226-3242`, `3254-3259`.
3. On the ordinary path, given the required metadata, ledger and governance, the order is `prune_fastpay_speculative_wal_after_block_commit` → `write_fastpay_ledger_snapshot_sidecar` → `write_rpc_read_summary` → drop the transactional handle → `write_chain_tip_generation_sidecar` → `invalidate_fastpay_ledger_cache`. These derived writes do not define commit success. The keyed branch calls `commit_parent`, prunes, drops its handle, attempts the tip sidecar and invalidates the cache before returning (`storage_commit.rs:3013-3116`).
4. Write the ordinary compatibility registry mirror when supplied, then `append_account_tx_index_after_durable_commit` and `record_snapshot_point_after_durable_commit`. A lagging `account_tx` index leaves the archive scan available (`storage_commit.rs:2832-2855`, `2888-2907`).

**Journal and dual write.** Before activation, or on a nontransactional backend, `write_ordered_commit_journal` publishes `ordered_commit_journal.json` through a bounded, authenticated atomic write. `apply_ordered_commit_delta_journal_timed` validates the delta and parent, then applies the following order (`storage_commit.rs:2857-2885`, `3372-3557`, `crates/storage/src/lib.rs:82`, `1047-1052`, `1073-1090`, `1195-1212`).

| Stage | Writes, in order |
| --- | --- |
| State | Changed ledger and cache invalidation → governance → shielded → bridge |
| History | Receipts → ordered batch → bounded history index when active → archive entry |
| Tip | Block record → `write_chain_tip` → bind JSONL checkpoints and, when active, ordered history index → optional validator registry |
| Completion | Configured transactional copy when selected → `remove_ordered_commit_journal` and parent sync → account index and snapshot point |

**On restart.** `status` reaches `recover_ordered_commit_journal` before reading the local tip (`lifecycle_queries.rs:1620-1639`). Recovery reads the schema, obtains the store lease or configured handle before the commit lock, then rereads under lock. A delta follows the backend and activation checks again. A legacy full journal is refused with configured transactional storage. Malformed or unsupported journals fail before removal. Only successful recovery unlinks the journal and refreshes the delta's derived indexes (`storage_commit.rs:3190-3291`). The JSONL `already_committed` check requires equal height **and** block hash. Otherwise the block must extend the tip by one with the recorded parent. Matching tips skip history appends while allowing state and checkpoint repair (`storage_commit.rs:3436-3551`). With an intact pre-activation tip and matching history base, the reader returns that tip even if individual logs have advanced (`storage_commit.rs:3575-3588`, `crates/storage/src/lib.rs:950-962`). The append routine chains a fresh envelope to the tail, syncs the line and updates its head without testing for equal payloads (`crates/storage/src/lib.rs:1225-1281`). Thus replay at `H−1` can repeat an existing prefix. C6b-history requires an exactly-once result that the pinned code does not guarantee.

For active transactional state, `reconcile_transactional_tip_sidecar` compares `chain_tip_generation.v1` against authenticated height and hash. If absent or stale, it reacquires the lease then commit lock, rereads metadata and writes the sidecar (`fastpay_recovery_node.rs:214-249`). The first serve pass sets `catch_up_on_start = true`. `ValidatorCatchUpWorker::start` requests a pull for missed finalized blocks (`validator_loop.rs:3321-3339`, `3369-3376`, `transport_runtime.rs:1365-1373`, `validator_catch_up.rs:1130-1168`). A crash during commit can leave the tip at `H−1` or at `H` with stale derived files. Recovery advances the store or repairs the reader's view of it. Neither operation lowers a signing floor.

### 2.4 FastPay and FastSwap share one signer WAL

`SignerGuard` holds `consensus: Mutex<State>` and `lanes: Mutex<FastPayLedger>` separately. A consensus reservation takes no lane mutex during a lane sync. Both lane protocols share `FASTPAY_WAL`, the file `<guard>/lanes.wal`. This file is separate from the node's speculative ledger WAL (`validator_signer_guard.rs:228-238`, `validator_signer_guard/fastpay.rs:42-72`, `validator_signer_guard/fastswap.rs:1-40`, `71-78`).

| Request | Protected facts |
| --- | --- |
| Owned v2 and FastPay v3 transfer or unwrap, apply acknowledgement, fence status, cancel attestation | One order per key and owned input version across committees. Acknowledgements constrain the order digest. A terminal fence gives one answer. Cancellation attestations reserve inputs. An acknowledgement alone does not establish a terminal fence (`validator_signer_guard/fastpay.rs:1-35`, `312-344`, `543-778`). |
| FastSwap round-zero prepare, later precommit, commit, new round, effects, cancel-apply, exit, checkpoint and control | Input reservations bind the signing key and object version. Swap and exit IDs already bind the epoch. Control slots name the epoch directly. A confirm and a cancel for the same swap conflict. Later marks can legitimately replace earlier round values (`validator_signer_guard/fastswap.rs:1-78`, `208-260`, `284-399`, `405-418`, `617-632`). |

For a nonempty change, `append_lanes` calls `FastPayLedger::encode`. Encode `Record { schema, entries, digest }` as JSON, at most `MAX_ENTRIES_PER_RECORD = 2_100` entries and `MAX_RECORD_BYTES = 1 MiB` before appending LF. `FastPayLedger::append` performs `write_all(line)` → `sync_file(&self.file, true)` (`sync_data`) → in-memory `entries.insert`. The daemon signs only after the reservation succeeds. An unchanged reservation needs no new line (`validator_signer_guard/fastpay.rs:56-88`, `215-247`, `770-778`, `validator_signer_guard.rs:71-83`, `484-495`, `validator_signer.rs:843-871`).

The WAL is created once with mode `0600`. On reopen, `FastPayLedger::read` checks the private regular file, finds the byte after the last LF (zero if absent), truncates any later bytes with `file.set_len(committed)` and calls `sync_file(false)`. It parses every nonempty complete line, checks `record_digest`, accepts `postfiat.validator-signer.fastpay.v2` or `postfiat.validator-signer.fastpay.v1`, rejects crossed `input|` and `in|` prefixes, normalizes legacy input keys and rejects conflicting reservations. A complete line can survive even when no signature escaped. Replay keeps that reservation. Missing WAL with `state.lanes_record == true`, bad committed JSON, checksum failure or conflicting input history returns `validator_signer_state_invalid`. Only a legacy guard lacking the flag takes the one-time migration branch (`validator_signer_guard/fastpay.rs:97-208`, `validator_signer_guard.rs:549-572`).

| Failure | In-process effect | Evidence after failure |
| --- | --- | --- |
| `persist(&next)` fails in `reserve` or `import_consensus_marks` | Set `consensus_poisoned` with `SeqCst`. Subsequent `consensus()` calls refuse. | `validator_signer_guard.rs:469-474`, `618`, `692-695`, `829-832` |
| `ledger.append` fails in `append_lanes` | Set `lanes_poisoned` with `SeqCst`. Subsequent `lanes()` calls refuse. A pre-append encoding error takes a different path. | `validator_signer_guard.rs:476-495` |
| Either flag set | `SignerGuard::available()` is the conjunction of both negated flags. `describe` returns a `ValidatorSignerDescription` with `durable_double_sign_protection == false`. The other mutex remains usable. Fresh `SocketSigner::connect` checks aggregate health. | `validator_signer_guard.rs:464-481`, `validator_signer.rs:364-375`, `748-767`, `785-787`, `1407-1419` |

A poisoned record returns `validator_signer_state_unavailable`. On the wire, check `ok == false`, absent `signature_hex`, `error.code == "validator_signer_sign_failed"` and the guard code in `error.message` (`validator_signer_guard.rs:44-55`, `validator_signer.rs:394-421`, `873-883`). Both flags start false on a successful reopen. The checks precede mutex acquisition. C8 tests requests started after failure and separately tests an already queued waiter.

## 3. Eight deterministic cutpoint families to build

### 3.1 Build and firing protocol

Add `crash-injection` to `crates/node/Cargo.toml`, forwarding to a new, default-off feature of the same name in `crates/storage/Cargo.toml`. The baseline tables are `crates/node/Cargo.toml:93-99` and `crates/storage/Cargo.toml:22-27`. Put the single helper in new `crates/storage/src/crash_injection.rs` so the node library, binary and atomic writer use the same instance. Compile out the module and every call site without the feature. Add `[profile.crash-soak]` to the workspace `Cargo.toml` with `inherits = "release"`, `debug-assertions = true` and `overflow-checks = true`. Both crates must issue `compile_error!` under `all(feature = "crash-injection", any(not(debug_assertions), not(target_os = "linux")))`. New `scripts/check-no-crash-injection-in-release` must also reject any resolved deployment feature graph enabling the feature, including builds overriding debug assertions. Never distribute the test binary.

Use `crash_cutpoint(id: &'static str)`. Read `POSTFIAT_CRASH_CUTPOINT=<cutpoint_id>[:height=<H>][:view=<V>][:occurrence=<K>]` once per launch. The long names in Section 3.2 are the only fault selector IDs. Parse unsigned decimal fields in order, default `K=1`, reject zero occurrence, duplicates, trailing text, overflow or unknown IDs before serving. No fault selector means no fault injection. Barriers arm independently. Set `POSTFIAT_CRASH_CASE` to the base case name from Sections 3.2 and 4.5 (for example `C4b-received`). Reject an incompatible pair.

- Install a scoped thread-local context at the operation boundary with case, process role, directory, validator, height, view, phase and request digest. Pass the context explicitly into worker threads. Match decoded consensus coordinates, never the last polled tip. For a lane request without a consensus round omit both filters and bind the case to the driver's designated request digest. For storage use the journal block header. Only matching calls increment the process-local atomic occurrence counter.
- The supervisor arms one selector per target generation. To change a selector without restarting a healthy process, send the same validated tuple over a private inherited control socket at a drained height barrier. Replace the active tuple and reset the counter under one mutex. On restart supply the last tuple in the environment. No public RPC controls the hooks.
- At occurrence `K`, exclusively create `<data_dir>/.crash-fired-<id>` for a node or `<guard_dir>/.crash-fired-<id>` for a signer. Record the case, PID, generation, height, view, occurrence and digest. Sync the marker and its parent, then notify the supervisor. For a kill, wait for its timestamped release acknowledgement and immediately raise the signal. An existing marker suppresses firing. Any other marker error fails the run. Only the supervisor re-arms by archiving and removing the marker under a drained barrier after verifying the previous restart. Never sync the file being interrupted to record the marker.
- The default action is `unsafe { libc::raise(libc::SIGKILL) }`. Fail the run if it returns. Require the marker, matching supervisor record and child wait status `SIGKILL`. No panic, unwind or graceful stop counts. The kernel closes descriptors and releases process locks. Rust destructors, including `LoopLifecycleGuard::drop`, do not run, so `validator-loop/heartbeat.json` can remain (`validator_loop.rs:37-41`, `1269-1295`, `1583-1601`). Save it before restart. Require a new process and a fresh heartbeat update, never readiness by file existence.
- C7 uses synchronized self-kills at a supervisor barrier. C8 substitutes a one-shot sync error, leaving the daemon alive for inspection. For C4b-local, C4b-received and C5 split just the selected write into two writes at `floor(length/2)`. Keep the original path, descriptors, final sync and rename semantics. The unarmed path uses the original write unchanged. For C8 the helper sets a thread-local failure token consumed immediately by the selected sync call. For C7 and the all-node C4c run it waits for the common kill release after writing the marker.

#### 3.1.1 Hold/release message-parking barrier hooks

These IDs are a closed set. Guard the helper, socket handling, state and **every** call with `#[cfg(feature = "crash-injection")]` and the same compile errors and deployment check as the kill hooks. Unarmed execution takes the original path. A barrier never increments a fault counter or creates a marker.

| Barrier ID | Exact boundary at `c845b0632` | Only permitted delay |
| --- | --- | --- |
| `proposal_entry` | `validator_loop.rs:1966-1973`, at the leader branch before `propose` | Defer this unsigned opportunity. While held, skip the branch and fall through to the real timer on each tick. Do not insert into `state.proposed`. On release reevaluate eligibility on the next tick. A view change expires the old opportunity. |
| `prepare_request`, `precommit_request` | `transport_runtime.rs:6044-6061`, entry to `transport_block_vote_request_with_retries`, before any attempt | Park one remote worker for the matching `consensus_v2.phase`, proposal and peer, including late responders entering the same function. The existing phase deadline keeps running. |
| `local_prepare`, `local_precommit` | `transport_runtime.rs:7477-7485`, `6399-6405`, before `create_consensus_v2_prepare_vote` and `create_consensus_v2_precommit_vote` respectively | Park only the local v2 vote callback before authorization. C3 gates the local precommit independently of remote dispatch. |
| `prepare_reply`, `precommit_reply` | `handle_transport_block_vote_line`, `transport_runtime.rs:4743-4754`, after serialization, before `write_transport_frame` | Hold one signed response by v2 vote phase. The commit vote here is a precommit. A held response already has a signature. |
| `timeout_vote`, `timeout_tc` | `send_validator_loop_message`, `validator_loop.rs:440-476`, after envelope serialization and before connect, only for `VALIDATOR_LOOP_TIMEOUT_SCHEMA` | Hold one destination's entire envelope. Nonempty votes select the first ID even with a prior TC. Certificate-only bodies select the second (`2284-2289`, `2381-2389`). Preserve per-peer FIFO, including any following shared work on that worker (`1141-1165`). |
| `rpc_probe` | `handle_rpc_serve_connection`, `rpc_cli.rs:1012-1019`, after ID and method extraction, before service checks or dispatch | Park a matching JSON request, including a status probe, before any cache or store read. For C6 close client admission to the target, drain earlier handlers and children, then gate all new reads and writes there. |
| `certified_delivery`, `catch_up_start` | `prepare_transport_batch_ack`, `transport_runtime.rs:503-510` before the store lookup, and `ValidatorCatchUpWorker::start`, `validator_catch_up.rs:1154-1156` at worker entry | Hold one certified delivery before apply or the new worker before its first pass. The original wake request at lines 1143–1145 remains pending. |
| `signer_dispatch`, `poison_waiter` | `validator_signer.rs:785-787` before method dispatch, `validator_signer_guard.rs:473` or `480` immediately before locking | Gate the selected signing request, or pause exactly the C8 waiter that passed its poison check. Keep describe and authorized probe traffic available. |

**Control protocol.** Use the inherited private arming socket and a separate barrier sequence. Before releasing work, send `ARM(run, cycle, case, generation, token, id, predicate, limit)` and require `ARMED`. Install restart gates before the first eligible callback. Match the exact process and validator, direction, peer, domain, height, view and phase where present. Bind a known digest in advance or capture it on first match and check it against the trace. For RPC use method and request ID. For unsigned callbacks use the available coordinates. Declare inapplicable fields explicitly and enumerate any allowed peer or request set. Reject unknown IDs, ambiguous matches, stale generations, reused tokens and zero or exceeded limits. Count matches atomically in arrival order. A repeated tick for the same held opportunity is one match.

For each match emit `PARKED(token, ordinal, coordinates, digest)`, retain the work locally and accept at most one `RELEASE(token, ordinal)` or `DROP(token, ordinal)`. The proposal hook retains only the opportunity in harness state and returns control to the loop. Every match requires one terminal disposition. Release resumes once through ordinary validation and deadlines. Drop may discard only a scheduled unsent network frame through the normal transport error path or suppress an unsigned proposal for its remaining view. Local callbacks and RPC must resume unless their process dies. Acknowledge release, drop or proposal expiry on view advance. On scheduled death the supervisor records cancellation against the wait status. No parked work crosses generations. Record all transitions on the supervisor clock. An independent watchdog fails and tears down the run on socket loss outside a scheduled death, a missing disposition, a protocol error or a hold reaching 15 seconds or the height deadline, whichever comes first. No timeout auto-releases work into a passing run.

**Observer effects.** Delayed or absent sends are admissible asynchronous network schedules. Local callback deferral models thread scheduling and RPC gating isolates observation. Neither establishes natural latency or a packet-loss rate. Keep the loop, inbox, clocks and unrelated workers running. No message barrier may wait while its thread holds a safety guard, signer record mutex, inbox mutex or commit lock. Never edit payloads, safety state, locks, signer marks, caches or timer state, fabricate acknowledgements or bypass a check. Record the digest again at release. Fail on mutation, queue overflow or unplanned interference. Section 4.3 excludes explicit blocking time from net overhead and retains the unadjusted wall clock. An unarmed preflight must exercise the same validator paths.

### 3.2 Fault matrix

Each row gives the base selectors and mandatory report cases, including controls. Section 4.5 defines the suffix mapping. A missing, late or extra firing fails the case.

| ID and selector | Case and target | Last completed operation | Required witness |
| --- | --- | --- | --- |
| C1 `wal_synced_pre_sign` | `C1a` `P_node`, `C1b` `P_signer` | Safety write or signer persist | Spent authorization, no signature, safe retry at the correct layer |
| C2 `signed_pre_send` | `C2a` `P_signer`, `C2b` `P_node`, `C2c` `P_node` | Signature, returned vote or signed proposal | No first send from the killed generation |
| C3 `locked_pre_reproposal` | `C3a` `P_node`, `C3b` `P_node` | Lock at `v`, then TC adoption by the next leader | Exact locked block committed in `v+1` |
| C4 `mid_timeout_qc_formation` | `C4a`, `C4b-local`, `C4b-received`, `C4b-truncated`, `C4c`, `C4c-all` `P_node` | Own vote, partial TC write or complete TC | Cache hit, refused damage, verified view jump |
| C5 `mid_lanes_wal_append` | `C5a`, `C5b` `P_signer` | Half an order or swap record | Exact previous WAL prefix and safe retry |
| C6 `mid_storage_commit` | `C6a-pre`, `C6a-post`, `C6a-post-missing`, `C6b-journal`, `C6b-state`, `C6b-history`, `C6b-tip` `P_node` | Database, journal, state, partial history or tip | Exactly one history extension and offline parity. C6b-history also requires the stopped prefix at `H−1`. |
| C7 `simultaneous_f_validator_kills` | `C7f`, `C7plus` `P_node` + `P_signer` | Common finalized tip | Progress, halt, restore and return to proposing |
| C8 `post_poison_restart_refusal` | `C8c`, `C8l`, `C8c-waiter`, `C8l-waiter` `P_signer` | Injected sync error | Local refusal, independent progress, checked reopen |

### 3.3 C1 — durable authorization before signing

**C1a.** Kill the preparing node in `persist_consensus_v2_prepare_authorization_with` between `consensus_v2_store.rs:279-280`. Its safety file includes the prepare round. The callback and the daemon request for this vote have not run. Process death discards the pending callback and releases the height guard. On restart require the same safety mark, refusal of fresh duplicate or conflicting node authorization and catch-up to the surviving quorum's view-zero commit. The daemon may legitimately have no mark for that round.

**C1b.** Kill the signer after successful `self.persist(&next)` and before `*state = next` at `validator_signer_guard.rs:829-834`. Both records survive, with no signature or reply. Hold later requests for this key until probing the reopened daemon. Replay the exact context and message, verify the returned signature, then submit a well-formed different block in the same slot. Require `validator_signer_double_sign`, no signature and unchanged mark (`validator_signer_guard.rs:778-794`). After traffic resumes, the surviving quorum must commit in view zero and the target must converge. This detects a mark written only in memory and accidental treatment of retry as new authority.

**Scope of C1.** Both cases select a fresh prepare. Version 2 of the harness must address two distinct windows. Between timeout safety persistence and cache publication (`consensus_v2_store.rs:850-854`), the round is spent but the inner vote may be unavailable. C4a starts with a complete cache. Testing the gap requires separate schedules for peer-assisted progress and insufficient surviving votes. Between proposal-lock reservation and signing (`block_finality.rs:5676-5679`, `vote_locks.rs:198-208`), a proposal hash can be bound without a signer mark. C2c already has a signature. A lock-only test needs its own matching-hash retry and conflicting-hash refusal before the proposer advances. Neither window earns v1 coverage or a sample.

### 3.4 C2 — signed but unsent

**C2a** kills `P_signer` on a successful prepare signature at `validator_signer.rs:869-876` before constructing the response. **C2b** kills the responding voter `P_node` just after `signer.sign` at `consensus_v2_finality.rs:753`, before returning the vote to the handler. **C2c** kills the proposer `P_node` after its v2 proposal signature at `consensus_v2_finality.rs:178` before the proposal returns to `transport_runtime.rs:7341-7353`. Observe the transport boundary at `transport_runtime.rs:4743-4754` and the certified delivery path at `8125-8240`.

The signer mark survives all three cuts. Votes also have node safety, while a proposal has a proposal lock and its own signer family. The killed process loses its in-memory signature or unsent response. Record signature completion before firing, require no matching outbound artifact from that generation and no matching daemon reply in C2a. Probe the conflicting slot before further advances as in C1b. Retry only the identical message at the signer. For C2a and C2b the remaining voters must complete the round. For C2c withhold a second view-zero proposal with `proposal_entry` and require a TC before the view-one commit. Each height must finalize exactly once. Compare message digests, since signing the same message twice need not produce identical signature bytes.

### 3.5 C3 — lock, lose the proposer, recover the exact block

Run both deaths at one height, starting at `v=0`. Use `leader_for_view` for both leaders (`crates/ordering_fast/src/lib.rs:353-362`). The local precommit thread races peer requests (`transport_runtime.rs:6395-6455`). Use `prepare_reply` to include the next leader in the first prepare quorum. Bound the precommit race with the following barriers.

1. Before releasing the first leader's local precommit, require the next leader to have prepared and retained the matching request pair. Allow that peer to persist the prepare QC and lock. Hold every other remote precommit request before dispatch. The next leader can report the QC and fewer than `q` precommits exist.
2. **C3a** kills the current leader inside `persist_consensus_v2_precommit_authorization_with` after `consensus_v2_store.rs:321-322` and before line 323. Its verified QC and `locked_qc` survive. The callback, collector and unissued requests vanish. Assert no precommit QC or commit at `v`. Restart it immediately. Require a real quorum TC including a vote reporting the saved prepare QC. Gate other timeout sends until the reporting vote has reached the intended aggregator, leaving that validator's own vote path open.
3. **C3b** kills the next leader after `adopt_certificate` updates its state (`validator_loop.rs:2290-2300`), before `propose` at `2492-2527`. Require its canonical TC and matching saved proposal/batch pair before firing. The in-memory view and any unsent worker jobs vanish. Record any broadcast that escaped before death. Reopen the same directory. Require adoption from disk and a hit in `find_reproposal_batch` before any new proposal lock.
4. Supply a wrong candidate to the read-only guards at `transport_runtime.rs:7298-7317` before releasing the right one. Require refusal with unchanged lock, floor and signature count. The right proposal must be the first reservation at `(H,1)`. Require the `block` event with `kind = "reproposal"` and the exact `high_qc.block` in the committed header as specified in Section 4. A missing batch, a different first reservation, a later unrelated commit or view two fails.

### 3.6 C4 — timeout formation and adoption

Use `proposal_entry` to withhold the view-zero proposal before signing, including after any restart in that view. The timer and inbox must keep running. Keep pending work at every survivor. Hold the view-one proposal until the required view-zero recovery witness is recorded. For local formation hold incoming TCs until the selected aggregator publishes. For received-file cases hold back enough individual votes at the target to prevent local formation. Use separate heights for the following cases.

| Case and site | Disk at death and lost work | Required restart behavior |
| --- | --- | --- |
| C4a, `validator_loop.rs:2359-2389` immediately before `broadcast_timeout` | Both own-vote files and floors exist. The in-memory vote is lost before the send is queued. | Hold peer TCs and enough votes to prevent local aggregation until the restarted node requests the same round. Keep the other validators below TC quorum until the cache hit. Require a cache hit, byte-identical inner vote, no second v2 signature and successful quorum aggregation. |
| C4b-local, `validator_loop.rs:2210-2218` → `storage_commit.rs:1938-1944` → `crates/storage/src/lib.rs:3089-3102`, `3181-3183` | Split the temporary write for this exact `certificate.json` destination before sync. The aggregation result is lost. | The canonical file must remain absent or intact. Restart must ignore the temporary file. Keep at least `q` other validators in view zero by gating cross-peer votes and TCs. Allow their ordinary timeout resends from cache to reach the restarted aggregator and require re-aggregation before releasing peer TCs. For C4b-truncated at its own height, let the target form a complete TC, stop it cleanly, truncate its only canonical candidate halfway and require `saved_certificate_refused` followed by recovery from a peer TC. |
| C4b-received, `validator_loop.rs:2084-2104` | Split the direct write at line 2102. Only the verified TC's short prefix remains. No adoption occurred. | Make this the only saved candidate. Require `saved_certificate_refused`, no view advance from damaged bytes, then a verified peer rebroadcast and adoption. |
| C4c, `validator_loop.rs:2219-2221` | Kill after atomic publication and before adoption or broadcast. The complete TC survives and the in-memory collector is lost. | Require `view_change` with `certificate = "saved"`, the correct `to_view` and a peer broadcast before the next proposal. |

For C4c-all, repeat the publication cut with an all-node restart at view one. First advance normally by TC from view zero to view one. Suppress the view-one proposal. At each view, let every validator send its own vote before releasing deliveries that could form a quorum. Let every validator form and save its own view-one TC, park all at the same pre-adoption site, then kill all loops. Reopen all from their own stores. With both views on disk, each must choose the view-one TC and start view two without a fresh view-zero or view-one vote. Release the next proposer only after recording the jumps. The common kill barrier is inside the success arm before line 2220, so no view-one TC broadcast can be required before death. For the damaged-file controls, release a healthy peer's parked TC only after the damaged node is listening and has refused the file. Do not inject a fabricated certificate. Fail on permanent stall, acceptance of torn bytes or an unexplained new timeout digest.

### 3.7 C5 — partial lane append

Populate the selected signer with a FastPay order, acknowledgement and terminal fence and a FastSwap decision lock and effects answer. Record the full WAL prefix through its last LF. In **C5a** select a fresh FastPay v3 input reservation. In **C5b** select a new swap's round-zero prepare. Kill `P_signer` inside `FastPayLedger::append` at `validator_signer_guard/fastpay.rs:240-247` after the first half of `write_all`, before the LF, `sync_data`, memory insertion or signature.

Read the stopped file. Require the exact previous prefix followed by a nonempty, unterminated fragment. On reopen, before further traffic, require byte equality with the saved prefix and the same replayed entries (`validator_signer_guard/fastpay.rs:145-208`). Submit the interrupted request again and verify one new complete reservation. Probe conflicting prior inputs and opposite terminal decisions and require refusals. Preserve independent copies of this stopped guard. Run the committed-line bit flip and missing-WAL controls in Section 3.10 after the timed run with the original signer stopped. A signer that discards an earlier complete line or accepts committed corruption fails even if the chain progresses.

### 3.8 C6 — commit interruption

Target a voting follower that has returned its precommit. Require the proposer to hold the finalized block. Delay competing certified deliveries until the kill so only the proposer and possibly the target have applied `H` (at most two, below every `q`). Drain and park the target's RPC reads and writes before the cut. Otherwise a concurrent status read can recover the journal before the supervisor observes it. Inspect raw files before any status or verification command on the target. Restart `P_node` alone. Gate inbound redelivery and its catch-up worker until startup recovery is recorded, then release both and RPC. Observe recovery in the store itself because both the loop and serve pass start concurrently (`validator_loop.rs:3363-3376`, `transport_runtime.rs:1329-1334`).

| Case and exact insertion site | Surviving state, with the committing thread lost | Required result |
| --- | --- | --- |
| C6a-pre, `storage_commit.rs:2963-2968`, immediately after summary removal | Tip `H−1`, no matching read summary, no new redb commit | Peers must supply `H` without a second vote. A stale summary must never answer for `H`. |
| C6a-post, `storage_commit.rs:3009-3012`, immediately after successful return, before line 3108 | Authenticated tip `H`, old generation sidecar, unfinished cache work | The sidecar must disagree before reconciliation and match height and hash afterward. Repeat with the stopped node's sidecar removed. Neither run may apply the block again. |
| C6b-journal, after `write_ordered_commit_journal` at `storage_commit.rs:2858`, before line 2861 | Published delta, unapplied state at `H−1` | Replay, finish the transactional copy and remove the journal. |
| C6b-state, require a ledger delta and cut after cache invalidation at `storage_commit.rs:3475`, before line 3476 | Updated ledger, old tip and surviving journal | Reapply state and append each receipt, ordered batch, archive entry and block once. |
| C6b-history, inside `apply_ordered_commit_delta_journal_timed` on the first `!already_committed` application, immediately after `store.append_batch_archive_entry(journal.archive_entry.clone())?` at `storage_commit.rs:3526`, before `append_block_record` at 3532 and `write_chain_tip` at 3534 | State and synced receipts, ordered batch and archive entry for `H` survive. The block log and authoritative tip still end at `H−1`. The delta journal survives. Death discards the live apply context before block append, tip publication, checkpoint binding and transactional copy. | Recovery from this journal must complete the missing suffix, publish `H` and finish the copy exactly once. The prefix and parity checks below are mandatory. |
| C6b-tip, immediately after `write_chain_tip` at `storage_commit.rs:3534`, before line 3539 | Block and new JSONL tip, surviving journal, unfinished checkpoints and transactional copy | Exercise `already_committed`, rebind checkpoints, finish the copy without duplicate appends. |

**C6b-history witness.** Before dispatch, capture the parent tip and each base file, append log and authenticated head. With the target dead and RPC drained, capture them again plus `ordered_commit_journal.json` and `chain_tip.json`, before opening any recovering reader. Retain file lengths, hashes, verified envelope counts and decoded identities in the evidence. Use the four `*.append.jsonl` logs in order `receipts`, `ordered_batches`, `batch_archive`, `blocks` and their `.head` files (`crates/storage/src/lib.rs:70-82`, `741-743`, `942-948`, `1002-1007`, `1043-1045`, `2048-2055`). Authenticate the journal and hash the exact body returned by `read_ordered_commit_journal_raw` (`crates/storage/src/lib.rs:1064-1071`). Require height `H`, parent hash equal to the unchanged tip hash at `H−1` and a block matching the proposer's finalized block.

Let `r = receipt_delta.len()` and require `r > 0`. Require unchanged earlier bytes and count increments **`(r,1,1,0)`** over the parent. Compare the suffix in order with the journal's receipts and transaction IDs, ordered batch ID and archive entry. Reject a torn line, extra row or advanced block even if the tip is old. Trace the same journal digest through locked replay (`storage_commit.rs:3214-3280`) before peer repair. After replay and again after the second status read, require increments **`(r,1,1,1)`** over the same parent, one copy of every expected record, the exact block at `H`, matching hash and root in both stores, rebound heads (`crates/storage/src/lib.rs:2345-2405`) and no journal. Count physical rows before any deduplication. Any duplicate, startup refusal, fallback to peer reconstruction or failure of either offline parity check fails C6b-history. The harness must never trim or repair the prefix.

Require the stored precommit floor to survive each case. After recovery read status twice before the next height. Require identical tips, counts and roots, absent journal, no repeated storage refusal on a matching parent, and a subsequent successful vote. Require both offline parity checks. Report a transient stale-parent refusal and the reconciliation result separately. Never delete a journal to make startup succeed.

### 3.9 C7 — lose the fault budget and then quorum

Use `q = floor(2n/3)+1` (`crates/ordering_fast/src/lib.rs:343-351`). The tuple `(n,f,q)` is `(4,1,3)`, `(6,1,5)` or `(7,2,5)`. Each roster has `n−f = q` and `n−f−1 = q−1`. The agreement margins `2q − (n+f)` are 1, 3 and 1 respectively.

1. At a common tip, arm `proposal_entry` before the next proposal and drain signing requests. For `C7f` choose its leader and, for seven validators, the leader two views later. The view-one leader remains live. Arm each selected `P_node` at the height barrier and `P_signer` at the idle request boundary before dispatch (`validator_signer.rs:770-787`, `1236-1258`). Use a feature-only control thread at each process to rendezvous while the work is parked. After every marker is acknowledged, release all self-kills on one barrier. Require all `2f` wait statuses and at most 50 ms from release to the last observed death. Keep RPC up but route submissions to surviving validators only.
2. Maintain all three workloads. Require every height in the `f` window to commit, including the skipped leader's height via a verified view change. No replacement processes during this window. Archive the common survivor tip and require no outstanding proposal, vote, QC or delivery for the following height.
3. **C7plus.** At that barrier kill the next height's still-live view-zero leader and its signer before any signature for that height. Require both wait statuses within the same 50 ms release bound. Retire the dead leader's gate and continue requests against the survivors. For 10 seconds after both deaths require no new commit certificate, no finalized-height increase and no conflicting head at any survivor. Keep this interval out of the stall denominator. Do not count delayed delivery of an earlier certificate as new finality.
4. Restore all missing signers, then their nodes, in parallel within each group. Do not change keys, floors or data directories. Require missed-block pull, verified saved-TC adoption wherever applicable, a new quorum commit, full convergence and a subsequent successful proposal by each killed validator within `2n` further committed heights after the first restored commit. With that commit at offset 52, the inclusive deadlines are offsets 60, 64 and 66 for four, six and seven validators. For seven, the second C7f victim also leads offset 51 at view zero by the rotation in `crates/ordering_fast/src/lib.rs:353-362`. Require a verified move to view one there too. The recovery command `validator-signer-lower-marks` (`main_parts/cli_dispatch_parts/group_03.rs:681-744`) is forbidden.

### 3.10 C8 — poison, refusal and checked restart

Inject a single `EIO` result in the selected `sync_file` call (`validator_signer_guard.rs:71-83`). **C8c** targets the new state temp at line 451 before rename. **C8l** targets the complete new lane line at `validator_signer_guard/fastpay.rs:242` before successful sync. Do not intercept initialization, marker writes or the independent record. The first operation must return the unavailable refusal without a signature. Confirm the selected `consensus_poisoned` or `lanes_poisoned` flag through the test observation stream and require the other flag to stay clear. The old consensus snapshot is authoritative. A visible complete lane line is conservatively replayed.

Immediately issue `describe_validator_signer`, bypassing cached descriptions (`validator_signer.rs:1668-1690`). Require false protection. Send three well-formed requests to the failed record, including an exact retry. Require three unavailable refusals and zero signatures. Through the already connected test client, complete a valid independent reservation and verify the signature. In a second interleaving park one same-record waiter after the poison check but before lock acquisition (`validator_signer_guard.rs:469-481`). Release it after the failing writer sets poison. Require refusal before mutation. If the waiter succeeds, fail the gate and require a poison recheck under the mutex before any new reservation.

Stop the daemon. For each row start the real signer once on a fresh isolated copy with unchanged keys and domain, no initialization flag and its own socket. Never run a second signer for the same key concurrently. These destructive controls operate only on disposable copies.

| Stopped copy | Required startup outcome |
| --- | --- |
| Change one hex digit of the `state.json` digest while preserving valid JSON | Nonzero exit, `validator_signer_state_invalid` |
| Flip one bit of a digest digit in a complete nonempty WAL record, retaining LF | Nonzero exit, `validator_signer_state_invalid` |
| Delete `lanes.wal` with `lanes_record = true` | Nonzero exit, `validator_signer_state_invalid` |
| Change `state.json`, then separately `lanes.wal`, to `0644` | Nonzero exit, `validator_signer_state_permissions` |
| Untouched original | Successful open, protection true, orphan temp removed, every prior durable reservation still enforced |

A failed startup must never reach signing readiness. Reissue the interrupted request against the intact original before any higher round. Require a valid signature, refusal of a conflict, monotone marks and restored participation. A process restart clears volatile poison only after the checks in Sections 2.1 and 2.4 succeed.

## 4. Real-process soak to build

### 4.1 Entrypoint and topology

Implement the ignored Linux integration test `validator_loop_crash_restart_soak` in new `crates/node/tests/validator_loop_crash_restart_soak.rs`. Its Python wrapper has this interface.

```text
scripts/run-crash-restart-soak --output <path> [--profile local-4v|local-6v|local-7v] [--seed <u64>] [--blocks <N_blocks>]
```

Default to `local-4v`, decimal or hexadecimal seed `0x5046_4352_5348_0001` and 80 measured blocks. Extended profiles default to 240. Accept only 80 and 240, with extended profiles requiring 240. Reject invalid arguments before spawning. A 240-block run repeats the complete 80-height schedule three times on the same chain. Use new case generations each cycle.

| Profile | Topology | Validators × resident services | `f` | `q` |
| --- | --- | ---: | ---: | ---: |
| `local-4v` | `local-4v12p` | 4 × 3 = 12 OS processes | 1 | 3 |
| `local-6v` | `local-6v18p` | 6 × 3 = 18 OS processes | 1 | 5 |
| `local-7v` | `local-7v21p` | 7 × 3 = 21 OS processes | 2 | 5 |

Counts exclude the supervisor, transient workers and offline commands. For each `i ∈ [0,n)` launch the following three real services, using absolute paths and a fresh private root. `D` is that validator's data directory, `G` its separate guard, `KEY` its one-validator key file outside `D`, `U` its Unix socket, `V` its vote directory, `T` the shared topology, `P` its RPC port and `E` its transport log. Use the test user's numeric effective UID. No mock service, shadow domain or `--unsafe-devnet-file-signer` is permitted.

```text
postfiat-node validator-signer-serve --key-file KEY --state-dir G --chain-id C --genesis-hash X
  --socket U --allow-peer-uid UID --initialize-state
postfiat-node transport-validator-node --data-dir D --topology T --vote-dir V
  --finality-signer-socket U --bind-host 127.0.0.1 --view-timeout-ms 3000
  --max-view-timeout-ms 30000 --round-timeout-ms 3000 --poll-ms 50
  --heartbeat-ms 15000 --event-log E
postfiat-node rpc-serve --data-dir D --bind-host 127.0.0.1 --port P
  --finality-topology T --finality-signer-socket U --allow-mempool-submit-finality
  --max-requests 1000000 --max-mempool-submit-per-peer 10000
  --max-mempool-submit-total 10000 --timeout-ms 120000 --child-timeout-ms 120000
```

Each indented continuation belongs to the preceding command. Use `C = postfiat-crash-soak` and the actual genesis hash `X`. Initialize once at genesis, with `G` absent and its parent private. The signer creates `G` as `0700`. Omit `--initialize-state` on every later launch. Reuse the same socket path and check its new PID (`validator_signer.rs:757-766`, `917-935`). Flag sources are `main_parts/cli_dispatch_parts/group_03.rs:322-361`, `386-425`, `456-470`, `622-669`, `main_parts/cli_dispatch.rs:602` and `validator_loop.rs:3248-3349`. `--event-log` goes to transport. Capture `D/validator-loop/events.jsonl` independently (`validator_loop.rs:1233-1256`, `1637-1642`, `3313-3338`).

Wait for the expected signer identity and protection, the new loop's `started` event, refreshed heartbeat, listening transport and RPC status on the expected genesis before driving a validator (`validator_loop.rs:1655-1657`, `1717-1727`). Require initial readiness within 60 seconds. During a node outage stop routing submissions to its RPC. The heartbeat age check alone permits a stale positive and an expired heartbeat changes finality routing (`validator_loop.rs:1286-1295`, `2972-3013`). No RPC-driven substitute round counts.

### 4.2 Seed and traffic

Use `ChaCha8Rng::seed_from_u64`, adding `rand_chacha = "=0.3.1"` as a direct test dependency (`crates/node/Cargo.toml:84-93`, `Cargo.lock:3882-3883`). Draw the sender permutation, nonleader targets and object selection in schedule order before launching workers. Sort validator IDs before sampling, use rejection sampling for bounded indices and never draw from completion order. Keep key generation independent. The seed reproduces choices and barriers, not key material, signatures or OS scheduling.

**Primary chain and journal rehearsals.** Use one primary chain for all `N_blocks` measured heights, storage active from height one. For C6b use an additional five-height pre-activation rehearsal per cycle on a fresh chain of the same size, run serially before starting the primary chain. Set storage activation to `H_start+10` for these fixtures, where `H_start` is the planned setup height below. Require a transactional backend with a configured generation and add `--unsafe-devnet-json-storage` to `P_node` and RPC only for these pre-activation runs. This acknowledges legacy storage, leaving socket signing mandatory (`main_parts/runtime_helpers.rs:166-219`). Run the same evidence and parity gates on each fixture, never compare hashes between different genesis domains or add setup and journal heights to the primary sample count.

Construct the offline seed before running the loop. Adapt `LocalChain::create_with` (`crates/node/tests/local_chain/mod.rs:154-205`) with matching `init-consensus-v2` and `topology-consensus-v2` activation settings. Use a non-keyed ML-DSA-65 committee, no block clock, consensus and heartbeat activation at `H_start+1`, matching storage heights in both commands (`main_parts/cli_dispatch_parts/group_01.rs:88-145`, `262-282`, `lifecycle_queries.rs:609-650`, `959-1018`, `1533-1555`). The loop builds transparent batches (`validator_loop.rs:2529-2548`). Install the lane committees through signed governance batches before activation.

- Plan one setup batch per height. Bootstrap FastPay at height one, active at two, then issue and fund two distinct test assets, install their FastSwap committee, issuer approvals, asset rules and 1:1 policy, then deposit independent inputs for two owners plus PFT fees. Use the actual validator roster and `q`. Set policy and committee validity through the last scheduled height plus 100. Construct the setup list before genesis, splitting deposits into groups of at most 16 operations. `H_start` is the length of this list. Abort on a rejected receipt, an unexpected batch split or a setup tip other than `H_start`.
- Reuse the construction patterns in `crates/node/tests/validator_signer_six_chain.rs:865-1044` and `crates/node/tests/atomic_swap_local_six.rs:716-854`. Fill the governed policy using `bin/fastswap_bootstrap_payload.rs:369-441` and deposit and intent encodings from `bin/fastswap_wallet_payload.rs:107-156`, `213-304`. Check roster quorum, canonical parties and distinct assets against `crates/types/src/fastpay_recovery_types.rs:326-328` and `crates/types/src/fastswap_types.rs:251-265`, `918-920`, `1350-1363`. Preallocate a disjoint input bundle per work item plus one retry bundle per fault. Verify the seed, copy it to separate stores with each node's own identity and remove all validator secret keys from serving data directories before launch. Never patch a ledger or synthesize a committed certificate.
- For each primary and journal rehearsal height offer one signed 1,000-atom transparent transfer via `mempool_submit_signed_transfer_finality`, one v3 order via `owned_sign_v3`, quorum application via `owned_apply_v3` and a signed `owned_fence_status` query, plus one two-owner `fastswap_preview` → `fastswap_prepare` → `fastswap_commit` → `fastswap_apply` sequence. Collect and verify votes, apply acknowledgements, fences and effects. See `validator_loop.rs:2719-2726`, `rpc_cli.rs:1274-1342`, `1567-1603`, `1645-1678`, `1880-1920`. Use three concurrent client workers, one outstanding logical operation per family. Dispatch to every live lane member and retain a quorum's answers. During C6 defer requests to the gated RPC until release and obtain quorum from the other members. Require both lane families to complete work in every fault phase with quorum, including C7f.
- Keep the transfer pending through view changes. During the intended halt retry outstanding work against live endpoints every 500 ms without changing signed bytes. After a lost reply query finality or lane status before resubmission. Require a single effect per logical operation. Drain all clients before shutdown. Never count a rejected or timed-out request as successful traffic.

### 4.3 Schedule and clocks

Primary height is `H_start + 80 × cycle + offset`, with cycles numbered from zero. Each fresh journal fixture starts at its own `H_start`. Run C6b-journal, C6b-state, C6b-history and C6b-tip at offsets 1, 2, 3 and 4 respectively, then require an unarmed vote and commit at offset 5. All five precede storage activation at offset 10. All other offsets below refer to the primary chain. Arm the next height before admitting work and gate proposal entry until all required selectors are acknowledged. For C5 fire on lane traffic before releasing the height's proposal. On ordinary heights require all live tips equal before advancing. Unless a case specifies a different target, preselect the first eligible nonleader in seeded order. Hold enough competing responses to prevent quorum until it reaches the required phase. Never retarget a missed hook.

| Primary offsets | Mandatory action |
| --- | --- |
| 1–4 | Unarmed readiness and workload checks. Establish signed lane history. |
| 5, 7, 9, 11, 13 | C1a, C1b, C2a, C2b, C2c respectively. |
| 15 | C3a and C3b in order on the same block. |
| 18, 20, 22, 24, 26, 28 | C4a, C4b-local, C4b-received, C4b-truncated, C4c, C4c-all. |
| 30, 32 | C5a and C5b with their stopped-copy controls. |
| 34, 36, 38 | C6a-pre, C6a-post (stale), C6a-post-missing. |
| 40, 42, 44, 46 | C8c, C8l, C8c-waiter, C8l-waiter. Run startup controls with the original stopped. |
| 49–51, 52 | C7f for three commits, C7plus before signing offset 52, then full restore. |
| 53–80 | Catch-up, return to proposing, steady mixed traffic and drain. Every unlisted offset also runs unarmed mixed traffic. |

Record time on the supervisor's monotonic clock. Observe durable commit notifications from the real commit path and confirm them against the final stored headers. A quorum commit time is the first instant `q` distinct validators have durably applied the same height and hash. Use a 120-second deadline per scheduled height, including restarts and barriers except the explicit C7plus halt. Missing progress increments `stall_count` once for that height and fails immediately.

#### 4.3.1 Recovery clocks

For each timed case record three instants on that clock. `t_kill` is the acknowledged kill release immediately before self-kill (the common release for a group). `t_quorum` is the first quorum commit of the scheduled height, strictly after `t_kill`. `t_end` is the later of `t_quorum` and verified rejoin of all targets of that case. A node must be ready on the matching tip with recovery complete. A signer must have reopened with protection and answered the designated valid probe. For C7f, success while the victims remain down is the test, so `t_end = t_quorum` at offset 49. C3a and C3b have distinct starts and the same commit. Never reset C3a's clock at C3b. An early quorum cannot hide a slow reopen.

- `total_view_recovery_ms = ceil_ms(t_quorum − t_kill)` is the unadjusted wall time, **including** timers and holds. Each event must satisfy `total_view_recovery_ms ≤ protocol_timer_budget_ms + net_recovery_overhead_slo_ms`.
- `net_recovery_overhead_ms = ceil_ms((t_end − t_kill) − duration(I_hold ∪ I_timer))`. Here `I_hold` and `I_timer` are sets of exclusion intervals defined below. The limit is **3,500 ms current / 1,500 ms launch**. Charge kill dispatch and observation, supervisor work, spawn, replay, verification, rejoin, ordinary delivery, retries and scheduler delay. Neither clock pauses for a slow machine.

Use half-open intervals at monotonic nanosecond resolution. Archive the endpoints and dependencies. Clip to the measured interval and union before rounding, counting overlaps only once. `I_hold` includes only explicit harness waits blocking the next required action, from `PARKED` until release, drop, expiry or death. Exclude the entire such wait from net overhead. A parked bystander, an armed selector or time spent doing real recovery while another worker waits gives no credit. Release immediately when the prescribed condition holds. Holds consume wall-clock headroom and never enlarge a ceiling.

For `I_timer`, trace `expected_since`, timer expiry, `timer_extended`, timeout sends and TC adoption at `validator_loop.rs:1950-2009`, `2023-2031`. The view duration is `D(v) = min(30000, 3000 × 2^min(v,16))` ms (`validator_loop.rs:176-179`). Credit only the part of a scheduled wait after the kill and before quorum that actually gates progress. For a TC use the vote that completes the first verified quorum at the required aggregator, with ties broken by observation sequence. For the C4a cache hit use the restarted voter's timer. Cap each interval at its nominal expiry and the union at the case budget. Require the exact prepare mark and extension event for the second interval. Concurrent voters share one budget per stage. Never credit polling overrun, extra resends, an unscheduled view, a timer reset by another crash or time overlapping actual restart work. Verify the required TC and view sequence even when its timers precede the kill.

#### 4.3.2 Per-case timing budget

All values are milliseconds. Pairs give current / launch. “Hold only” excludes only blocking barrier time from net in addition to the earned protocol credit. Supervisor exclusion is zero. Each wall ceiling leaves the full net allowance after the maximum scheduled wait, assuming no additional holds. This is a feasibility calculation, not a measured result.

| Case | Protocol timer budget after kill | Supervisor / barrier exclusion | Net limit | Wall ceiling |
| --- | ---: | --- | ---: | ---: |
| C1a, C1b, C2a, C2b | 0, view-zero quorum without the voter | 0 / hold only | 3,500 / 1,500 | 3,500 / 1,500 |
| C2c | 3,000, unprepared view zero | 0 / hold only | 3,500 / 1,500 | 6,500 / 4,500 |
| C3a | 6,000, base plus one prepared extension | 0 / hold only | 3,500 / 1,500 | 9,500 / 7,500 |
| C3b | 0, TC already adopted | 0 / hold only | 3,500 / 1,500 | 3,500 / 1,500 |
| C4a, C4b-local | 3,000, one restarted view-zero wait for cached vote or re-aggregation | 0 / hold only | 3,500 / 1,500 | 6,500 / 4,500 |
| C4b-received, C4c, C4c-all | 0, peer or saved TC available | 0 / hold only | 3,500 / 1,500 | 3,500 / 1,500 |
| C5a, C5b | 0, lane interruption | 0 / hold only | 3,500 / 1,500 | 3,500 / 1,500 |
| C6a-pre, C6a-post, C6a-post-missing, C6b-journal, C6b-state, C6b-history, C6b-tip | 0, certified block available | 0 / hold only | 3,500 / 1,500 | 3,500 / 1,500 |
| C7f | 3,000, absent leader at offset 49 | 0 / hold only | 3,500 / 1,500 | 6,500 / 4,500 |
| C7plus | Separate restore clock after quorum loss | None | — | 30,000 / 15,000 from restore |
| C4b-truncated and all four C8 cases | No injected death | None | — | 120,000 height deadline |

For example, if C3a incurs both full waits and 1,200 ms of serial recovery with no hold, the wall time is 7,200 ms and net is 1,200 ms. Both pass launch. C4c-all schedules `D(0) + D(1) = 9,000` ms before death. Record both stages and the full height separately, with zero post-kill credit. C4a requires the restarted node's first timeout. For C4b-local allow at most one view-zero interval for the required peer cache resend (`validator_loop.rs:2001-2009`), with no additional retry allowance. Fail an extra view in any timed case. At seven validators check offset 51 separately from release of work to commit against the C7f wall and net limits using the same deductions. Retain this interval in the C7f evidence and include its verdict in both gates. It adds no kill sample.

**Quorum loss.** The 50 ms release-to-last-death limit is one configured poll and 1/60 of the base timeout. It bounds skew without assuming simultaneous scheduling. The 10 s halt spans the initial timeout and two further 3 s resend opportunities even if no TC forms. Require the quorum arithmetic and absence of new certificates throughout. Start restore immediately afterward, just before the first replacement signer spawn, and stop at the first new quorum commit above the frozen tip. Allow 30 s current / 15 s launch, including all supervisor and protocol time. The current allowance equals the configured maximum view timeout. Launch allows the first two view waits (3 + 6 s) and 6 s for parallel startup, missed-block pull and commit. No holds or timer deductions apply to restore. Return to proposing has the separate height bound in Section 3.9.

Every missing case, stall, fork, conflicting signature, duplicate effect or commit during quorum loss fails both gates. Round final durations up to whole milliseconds. Report nearest-rank net p95 (sorted element `ceil(0.95 × count)`, one-based), maximum net and maximum restore across cycles. Every individual limit must pass, even for events above p95. The wrapper gates current targets and reports launch separately.

### 4.4 Evidence and pass gates

**Capture before pruning.** Add a feature-only observation stream to the supervisor over inherited Unix sockets. Sequence records under a per-process writer lock. Record run, generation, validator, request ID, stage, domain, public key, family, height, view, phase, canonical message digest and monotonic receipt time. Keep public signed artifacts and typed lane payloads in the run's private evidence directory. Record authorization, durable return, signature completion, reply, first network send, verified receipt, TC source, commit and exit. Synchronously acknowledge the pre-kill observation before firing. Never record private keys. Fail on a sequence gap or missing required stage. Capture loop events and round files each height. Keep the canonical pre-sign bytes in the private trace so the same-slot replay and independent signature verification use the original request. The loop's log is best effort and the signer retains only the latest mark per family.

1. **Double-sign audit.** For each validator and fixture scan `state.json`, `lanes.wal`, `block_proposal_vote_locks/`, `consensus-v2-safety/`, `consensus-v2-qcs/`, `validator-loop/events.jsonl` and every committed block. Join them to the captured history. Verify signatures and recompute the family from public key bytes, context, chain, genesis and phase (`validator_signer_guard.rs:769-794`, `1122-1128`). Group by family and round. Count each distinct message digest beyond the first as an equivocation. Also group v2 timeouts across phases, compare proposal locks to the unsigned proposal hash and check phase order for fresh signatures. Count once per offending artifact even when several checks identify it. Exclude refused probes. Require zero conflicts and no signed artifact without its applicable durable authorization.
2. **Lane audit.** Replay all complete WAL records in file order, including overwritten marks. Compare normalized `input|` reservations, order digests, acknowledgements, terminal fences, swap reservations, decision locks and terminal answers to the request trace. In particular `Claim::Ack` checks consistency without adding its own entry (`validator_signer_guard/fastpay.rs:653-674`, `770-778`). Require zero conflicting input holders, zero opposite terminal answers, no unauthorized release and no extra applied effect.
3. **Locked-block audit.** Match the next leader's `{"event":"block","kind":"reproposal"}`, exact height and `view = v+1 ≥ 1` in `validator-loop/events.jsonl`. The event contains no block ID (`validator_loop.rs:2641-2651`). Join by proposer, height and view to the committed header. Require `header.consensus_v2_commit.proposal.block` and both QCs' present block references to equal the archived prepare QC's block and the TC's `high_qc.block`, including `block_id` and `payload_hash` byte for byte. Compare `header.block_hash` separately for history parity (`crates/types/src/core_chain.rs:1216-1246`, `crates/types/src/consensus_v2_types.rs:37-52`, `78-82`, `116`, `157-169`).
4. **Progress and agreement.** Require each scheduled height exactly once with equal finalized hashes and roots on every store after convergence. Compare every common prefix during outages. Require all C7 witnesses, each latency bound and all traffic receipts. A healthy final tip cannot erase a divergent intermediate commit.
5. **Offline verification.** Close admission, drain work, hold the next proposal, require a common tip and record `status`. Gracefully stop the loops with `SIGTERM` and require normal exit and heartbeat removal (`transport_runtime.rs:1302-1305`, `validator_loop.rs:1594-1601`, `1745-1756`). Stop drained RPC services and signers, reap descendants and check no remaining journal before verification. `verify_blocks` itself invokes recovery (`block_replay_wallet.rs:61-64`). Run both commands below on **every** stopped validator and every fixture, retaining stdout, stderr and exit code even when another validator fails.

```sh
postfiat-node verify-blocks --data-dir "$D"
postfiat-node verify-state --data-dir "$D"
```

Require exit zero, exactly one JSON object per command, both top-level `verified` flags true and `block_log.verified` true. Use the following projections (`main_parts/cli_dispatch_parts/group_05.rs:1161-1181`, `node_types.rs:4031-4036`, `4543-4554`, `market_bridge.rs:41-66`, `block_replay_wallet.rs:492-497`, `lifecycle_queries.rs:1756-1758`).

| Normalized value | Final status | `verify-blocks` | `verify-state` |
| --- | --- | --- | --- |
| `block_height` | `block_height` | `block_count` | `block_log.block_count` |
| `block_tip_hash` | `block_tip_hash` | `tip_hash` | `block_log.tip_hash` |
| `state_root` | `state_root` | `state_root` | `block_log.state_root` |

Use full, unpruned histories starting at height one. Only then does count equal height. Require `H_start + N_blocks` for the primary and `H_start + 5` per journal fixture. Require identical integers and bit-for-bit identical hash and root strings across all three columns and all `n` validators within each fixture. No majority fallback.

### 4.5 Report and atomic publication

The following closed record grammar defines `postfiat-validator-crash-restart-soak-report-v1`. All fields are required, object keys unique, unknown keys forbidden. `uint` is a nonnegative JSON integer through `2^64−1`, `bool` a JSON Boolean, `T?` a value of type `T` or JSON null, and `[T]` an ordered array. Encode the seed as lowercase `0x` plus 16 hex digits to preserve every bit. `sha256` is 64 lowercase hex digits.

```text
Report = {
  schema: "postfiat-validator-crash-restart-soak-report-v1",
  profile: "local-4v" | "local-6v" | "local-7v", seed: string,
  validators: uint, requested_blocks: uint, measured_blocks: uint,
  cutpoints: { C1: Cut, C2: Cut, C3: Cut, C4: Cut, C5: Cut, C6: Cut, C7: Cut, C8: Cut },
  double_sign_count: uint, lane_conflict_count: uint, fork_count: uint, stall_count: uint,
  reproposal_verified: bool, verify_blocks_parity: bool, verify_state_parity: bool,
  commits_at_f: bool, no_commits_above_f: bool, resumed: bool, traffic_verified: bool,
  recovery_event_samples: uint, net_recovery_overhead_p95_ms: uint?, net_recovery_overhead_max_ms: uint?,
  restore_samples_ms: [uint], f_restore_resume_ms: uint?,
  evidence_sha256: sha256?, cleanup_complete: bool, launch_pass: bool, pass: bool, error: string?
}
Cut = { cases: [Case], pass: bool }
Case = { cycle: uint, name: string, height: uint, view: uint?, targets: [string],
         expected_firings: uint, observed_firings: uint, timing: Timing?, history: History?,
         pass: bool, error: string? }
Timing = { kill_ns: uint, quorum_ns: uint, end_ns: uint, holds: [Interval], timers: [Interval],
           protocol_timer_budget_ms: uint, net_recovery_overhead_ms: uint, total_view_recovery_ms: uint }
Interval = { start_ns: uint, stop_ns: uint, evidence_id: string }
History = { journal_sha256: sha256, parent_height: uint, stopped_height: uint, replayed_height: uint,
            receipt_count: uint, stopped_delta: Counts, replayed_delta: Counts }
Counts = { receipts: uint, ordered_batches: uint, archive_entries: uint, blocks: uint }
```

**Exact coverage.** Use the case names in Section 3.2 once each per cycle. Only the report adds `-missing`, `-all` or `-waiter` to a base injection case. C4b-truncated is an independent offline control with no selector. Keep C5 and C8 copy checks in their parent evidence. Order each cut's cases by cycle, journal fixture before primary, then scheduled height and C3a before C3b. Validate the fixture, height, view at the interrupted operation (null only without a consensus view), target and generation against the schedule and trace. C3b records the adopted view one. C4c-all records the interrupted view one. Bind each case to its fixture by cycle and name (C6b uses the journal fixture, all others use the primary chain). Targets are unique sorted `P_node/<index>` or `P_signer/<index>` strings with indices in `[0,n)`. Require one target except for C4c-all (`n` nodes), C7f (`2f` processes) and C7plus (two more processes). Expect one firing per target except C4b-truncated (zero). C8 counts injected errors.

| Per cycle | C1 | C2 | C3 | C4 | C5 | C6 | C7 | C8 | Total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Mandatory cases | 2 | 3 | 2 | 6 | 2 | 7 | 2 | 4 | 28 |
| Net and wall timing pairs | 2 | 3 | 2 | 5 | 2 | 7 | 1 | 0 | 22 |

**Validation.** For a passing run enforce all of the following.

- `measured_blocks = requested_blocks = N_blocks` counts primary heights only. Each cycle has 24 primary cases and four journal cases. Of the 23 cases with injected deaths per cycle, C7plus uses only the restore clock. A 240-block run has 84 cases, 66 timing pairs and three restores. The five journal heights per cycle never inflate block coverage.
- `timing` is present exactly for the 22 cases in the timed rows of Section 4.3.2, including the four journal deaths. Group kills count once, C3 contributes two correlated observations, and the offline control, C7plus and four poison cases have null timing. `recovery_event_samples` counts non-null pairs. Recompute both metrics, net maximum and nearest-rank net p95 from the cases. Require `kill_ns < quorum_ns ≤ end_ns`. Sort intervals by start time within each list. Require positive durations and resolve every `evidence_id` to its matching trace events. Check holds within `[kill_ns,end_ns)` and timers within `[kill_ns,quorum_ns)` after clipping. Reject unsupported credit, wrong budgets, double subtraction or any discrepancy after rounding. Empty exclusion lists are valid. Require one `restore_samples_ms` entry per cycle in order from C7plus evidence and `f_restore_resume_ms` equal to their maximum.
- C6b-history requires a non-null `history`. Every other case requires null. Require the Section 3.8 journal digest, parent and stopped heights `H−1`, replayed height `H`, positive receipt count and both exact count vectors. Reconcile the physical rows, original prefix, identifiers, hashes and both offline verification results against the manifest. An aggregate tip match cannot substitute for this evidence.
- Store the schedule, barrier and timer traces, stopped-store evidence, exits and verification outputs beside the report under `<output>.evidence/`. Sort manifest entries by relative path, verify each file SHA-256 and set `evidence_sha256` to the digest of the exact manifest bytes. Never publish stores or keys.
- A case passes only with matching firings, all its witnesses, applicable current bounds and null error. A cut requires every scheduled case. Aggregate Boolean gates by conjunction and violations by sum. `pass` requires exact coverage, all cuts, all safety, parity, progress and traffic gates, zero violations, complete evidence, current limits, successful Cargo exit, verified cleanup and null error. `launch_pass` requires `pass` and every stricter limit.

On failure preserve completed observations, use null for incomplete timing or history objects and unavailable aggregates or digest, zero for unobserved counts, false for unproved gates and empty arrays for unrun cases or restores. Require a nonempty error for each failed case and for the failed report. Never substitute zero for a missing duration. Both pass fields must be false on current failure.

Follow `scripts/run-prod-soak:18-44`. Create a temporary directory in the output's parent, pass an absolute temporary report path to the test in `PF_SOAK_REPORT` and send Cargo output to stderr. Pass validated profile, seed and count in new `PF_CRASH_PROFILE`, `PF_CRASH_SEED` and `PF_CRASH_BLOCKS`. On build failure, missing or malformed output publish a schema-complete failure. Force failure on nonzero exit. Serialize once with `json.dumps(data, indent=2, allow_nan=False) + "\n"`, write the temporary file, `os.replace` it onto the destination and echo the same bytes to stdout. Exit 0 only on current pass, 1 on test or publication failure, 2 on argument error. A publication error must preserve the previous complete file.

## 5. SuperStructure Tier 2 registration to build

The catalog is outside the L1 tree. The references in this section are relative to `superstructure-mvp` at `00117b7a62d5dafaaf0ad1c7c6022addbeed8452`. The comparison entries are `benchmarks/catalog/postfiatl1v2.toml:45-53`, `1312-1366` and `2208-2234`. Use a new topology because the four-validator production soak counts only eight resident processes.

**Integration prerequisite.** The present `lint` checks exact spec fields, registered metrics, predicates and a closed runner list (`ss_bench.py:255-368`). It rejects the requested runner as unavailable. Add one exact alternative at `ss_bench.py:338-351` requiring tier 2, this benchmark ID and equality with the entire `runner_ref` below. Register `net_recovery_overhead_ms` and `view_recovery_excess_ms` with the lower-is-better millisecond metrics in `ss_bench_eval.py:7-16`. Both are nonnegative. Register this document in the project map before database-backed lint. The following is the complete catalog addition for that extension.

```toml
[topologies.local-4v12p]
hosts = 1
validators = 4
processes = 12
chain = "postfiat-crash-soak"

[[specs]]
benchmark_id = "l1.consensus.crash_restart_soak"
project_id = "product:postfiatl1v2"
box_ids = ["module:postfiatl1v2:component:consensus", "module:postfiatl1v2:component:validator-service", "module:postfiatl1v2:component:ledger-state"]
action_name = "consensus · crash and restart soak"
category = "consensus"
tier = 2
class = "performance"
description = "Verify signing floors, locked proposals, timeout recovery, lane records and history parity across 28 cases in eight fault families."
execution_mode = "tier2_rehearsal"
topology_profile = "local-4v12p"
methodology = { clock = "client_monotonic", clock_start = "kill release or first restore spawn", clock_stop = "quorum commit for wall and restore, later of quorum and rejoin for net", leg = "local", cross_host_clock = false }
workload_params = { profile = "local-4v", workload = "Transfers, FastPay v3 and FastSwap with C1 through C8", blocks = 80, min_recovery_samples = 22, seed = "0x5046435253480001", view_timeout_ms = 3000, max_view_timeout_ms = 30000 }
slo_targets = { current = { net_recovery_overhead_ms = 3500, view_recovery_excess_ms = 3500, resume_s = 30, success_rate = 1, stalls = 0, forks = 0 }, launch = { net_recovery_overhead_ms = 1500, view_recovery_excess_ms = 1500, resume_s = 15, success_rate = 1, stalls = 0, forks = 0 } }
invariants = [
  { name = "safety_preserved", op = "eq", value = true },
  { name = "replay_equivalent", op = "eq", value = true },
  { name = "crash_recovery_ok", op = "eq", value = true },
  { name = "commits_at_f", op = "eq", value = true },
  { name = "no_commits_above_f", op = "eq", value = true },
  { name = "resumed", op = "eq", value = true }
]
regression_thresholds = { min_samples = 22, warn_pct = 10, fail_pct = 20, baseline_policy = "prev_release_median" }
runner_ref = { kind = "script", path = "scripts/run-crash-restart-soak", adapter = "crash_restart_soak" }
safety_caps = {}
headline_metric = "net_recovery_overhead_ms"
freshness_ttl_s = 0
gate = 0
readiness_stage = "soak"
legacy_bridge = []
owner = ""
visibility = "team"
spec_doc_refs = ["document:postfiatl1v2:docs/specs/validator-loop-crash-restart-recovery-v1.md"]
status = "active"
```

Implement `crash_restart_soak(report, exit_code=0)` in `ss_bench_ingest.py` following `ss_bench_ingest.py:193-245`. Add CLI dispatch and the adapter choice at `ss_bench.py:1521-1556` and `1587-1593`. Permit the embedded report for source `crash-restart-soak` only for this ID at `ss_bench.py:1150-1173`. Recompute the normalized result at ingestion. Require matching spec hash, local isolation, teardown, cleanup, schema, seed, four validators, 80 requested and observed primary blocks, one five-height journal fixture, all 28 cases including seven C6 cases, 22 timing pairs, one restore, successful exit and current pass. Apply every Section 4.5 check to the embedded report and its bound evidence files, including the C6b-history stopped and replayed rows. Reject missing evidence, an unverified manifest or a summary-only submission. Reject inconsistent derived values or metadata overrides. Keep failed runs as CI evidence. Do not register a passing observation for them.

Return the exact benchmark ID, `topology_profile = "local-4v12p"`, `is_rehearsal = true`, `sample_count = recovery_event_samples = 22` and the following `metrics`. Invariant names are Boolean keys inside `metrics`, evaluated by the catalog's `invariants` rules (`ss_bench_eval.py:7-44`, `305-329`).

| Output | Derivation |
| --- | --- |
| `net_recovery_overhead_ms`, `p95_ms` | Maximum and nearest-rank p95 (rank 21 of 22) of per-case net overhead |
| `view_recovery_excess_ms` | Maximum of `max(0, total_view_recovery_ms − protocol_timer_budget_ms)` computed **per case**. This enforces every wall ceiling at both tiers. |
| `resume_s` | `max(restore_samples_ms) / 1000` without integer truncation |
| `stalls`, `forks`, `success_rate` | `stall_count`, `fork_count`, `measured_blocks / requested_blocks` |
| `safety_preserved` | All of `double_sign_count`, `lane_conflict_count` and `fork_count` equal zero |
| `replay_equivalent` | `verify_blocks_parity && verify_state_parity` |
| `crash_recovery_ok` | All 28 cases and eight cuts pass, `reproposal_verified` and `traffic_verified` true, zero stalls |
| `commits_at_f`, `no_commits_above_f`, `resumed` | Corresponding C7 gates, checked against the phase evidence |

The adapter must enforce `workload_params.min_recovery_samples = regression_thresholds.min_samples = 22` for this ID. The fixed schedule requires exactly that many events in one run. Block coverage is an independent equality check. No pooling, padding with unarmed heights or counting individual victims. Treat any breach as a missed target even if the generic evaluator labels it a warning (`ss_bench_eval.py:230-243`). Require exact agreement with both wrapper verdicts. A current pass with a launch miss remains a current-only observation.

Run the 80-block profile on every CI change to the named components, harness or registration. At 02:00 UTC nightly run the same gate and both 240-block extended profiles serially. Require all three for a green nightly. Only the pinned four-validator run enters this comparison series. Retain the other topologies as separate rehearsal evidence.

### 5.1 CI runtime, flakiness budget and verification risk plan

Budget **10–20 minutes** for one warm-build four-validator run on a dedicated Linux worker. This planning estimate allows 2–5 seconds per primary or journal height for ordinary work (85 heights), about a minute for forced waits and halt, and 6–11 minutes for setup, restarts, controls, teardown and offline verification. Record actual phase times separately from compilation and Lean. Revisit capacity after the first ten runs without changing case deadlines.

Allow zero flaky passes and zero automatic retries. A missed hook, timeout, failed assertion or infrastructure interruption leaves the run failed. Retain the first trace. Permit one diagnostic rerun from fresh stores with the same seed, profile, binary and schedule. Never replace or pool the original result. Compare the first divergent event and fix the cause before a new qualifying run.

For Lean theorem 4, first prove the projection and index/time lemmas, then construct `SystemExecution` and apply the existing agreement theorem. If elaboration blocks integration, isolate the construction in separate lemmas for honest traces, QC vote provenance and consumed-QC timing. Use a finite four-validator trace to debug the composition. A narrower witness is interim evidence only. The milestone remains incomplete until the general theorem with its original hypotheses and the axiom checks pass.

## 6. Lean 4 extension to build

All paths in this section start at `formal/lean/consensus-v2/` unless stated otherwise.

### 6.1 Existing proof boundary

- `Main.lean:101-152` labels the devnet 1701/1707 case and instantiates height 1707. `proposeUnfixed` spends the lock on the wrong block, `proposeFixed` retains the slot for the right one. Lines 154–176 compare `highestTimeoutQc` with `highestTimeoutQcFixed`. Lines 178–190 contrast same-view precommit after timeout with `applyPrecommitVoteStrict`. The comments describing the permissive case as current Rust are historical. The pinned Rust predicate in Section 2.1 already refuses it.
- `ConsensusV2/ViewChangeLiveness.lean:48-171` contains `pre_fix_reproposal_burns_vote_lock`, `fixed_proposer_preserves_vote_lock_on_mismatch` and `fixed_proposer_preserves_vote_lock_on_spent_view`. `prepare_vote_ok_if_lock_dominated` starts at line 182, with its full hypotheses through line 196.
- `ConsensusV2/Invariants.lean:78-99`, `628-664` define `SafetyInvariant`, `StateMonotone`, `HonestAction`, `HonestStep`, `TraceEntry` and `ValidValidatorTrace`. `ConsensusV2/Safety.lean:98-148` defines `SystemExecution` and the timing and authenticity obligations. `bft_commit_agreement` and `bft_verifyCommit_agreement` are at lines 539–547 and 579–589.
- `README.md:7-10`, `46-54`, `58-62` describe the handwritten model, exclusions and proof gate. The `[theorems]` and `[definitions]` tables of `lean-check.toml` pin 183 theorem statements and 382 transitively referenced definitions. Preserve all existing statements. The only allowed axioms are `propext`, `Quot.sound` and `Classical.choice`.

### 6.2 Transition system

Add `ConsensusV2/CrashRestart.lean` under namespace `ConsensusV2`. Import `ConsensusV2.ViewChangeLiveness`. Reuse `View`, `Round`, `TimeoutCertificate`, `Proposal`, `SafetyState` and `VoteLockStore` (`ConsensusV2/Types.lean:26-37`, `293-321`, `355-357`) and `QcGraph` (`ConsensusV2/StateMachine.lean:57-60`). The following declarations are new.

```lean
structure DurableDiskState where
  safety : SafetyState
  voteLocks : VoteLockStore
  signerFloor : SignerGuardFloor
  savedTcs : List TimeoutCertificate
  qcGraph : QcGraph
  poisoned : Bool

structure VolatileLoopState where
  currentView : View
  pendingMsg : Option SignedArtifact
  inFlightAuth : Option PendingAuthorization

abbrev NodeState := DurableDiskState × VolatileLoopState
```

Fix one committee `c`, honest identity and positive height per trace. `SignerGuardFloor` holds four optional round/message pairs for the four vote families in Section 2.1. Represent a message by its typed contents, giving exact equality without a hashing assumption. `SignedArtifact` tags a vote or timeout with the validator and message. `PendingAuthorization` contains its `TraceEntry`, exact message and a Boolean recording signer persistence. `initialVolatile` has view zero and two empty options.

Define `CrashStep c : NodeState → Action → NodeState → Prop`. One step changes only the listed fields. Failed guards enable no step. Ordinary actions require an open, validated state. Model the crash of either process by losing all outstanding volatile work of the pair. Repeated identical wire transmissions reuse the original authorization. This abstracts away IPC retries and scheduling.

| Action | Premise and effect |
| --- | --- |
| `reserveProposal`, `saveQc`, `saveTc` | Use the lock result of `proposeFixed` (`ConsensusV2/StateMachine.lean:532-546`), including its unchanged locks for spent or mismatched views. Insert verified QCs without replacing an ID with different contents. Save a TC only after verifying its height, references and `verifyTimeoutCertificate` (`191-207`). A torn or invalid candidate adds nothing. |
| `persistSafety e` | Require empty pending work, `e.pre = disk.safety`, `HonestStep c e.pre e.act e.post` and the strict phase comparisons of Section 2.1. Require the precommit's prepare QC already in the graph. Write `e.post` and set `inFlightAuth` to its derived message with signer persistence false. |
| `persistSignerGuard` | Require that authorization still matches the current safety state. Enforce sibling order and exact same-slot equality. Advance the relevant mark and set the persistence bit. |
| `emitSigned m` | Require `disk.poisoned = false`, the exact current authorization, persistence bit and matching floor. Consume the authorization and set `pendingMsg = some m`. |
| `networkSend` | Require the pending message. Record its release and clear it. No safety or signer change. |
| `poison` | On a failed write retain the last validated durable prefix, set `poisoned := true`, discard pending work. A completed write whose reply was lost is represented by its successful persistence step followed by failure. |
| `crash` | `(d, loop) ↦ (d, initialVolatile)` at any boundary, including another crash. |
| `restart` | From `(d, initialVolatile)` require validated, unpoisoned `d`. Return `(d, adoptSavedTc c d)`. Select the greatest verified view at the current height, taking the first candidate on a tie, and start at its successor, or zero if none. |
| `cleanRestart` | The sole transition clearing poison requires fresh successful validation of the durable records from `initialVolatile`. Clear the bit and run the same adoption rule. Invalid storage enables neither restart. |

The model's `poisoned` bit is a conservative interlock for the modeled consensus record across a crash until validation. It is a logical field, not a serialized Rust flag. It blocks all modeled emissions. C8 tests the two independent runtime records. Filesystem byte encodings, lane semantics, redb atomicity and eventual network delivery remain external assumptions or harness checks.

### 6.3 Five required theorem signatures

Use `CrashRun c s xs t` for the inductive finite path with action list `xs`, including the empty path. `Reachable c H s` means a path from `initialSafetyState H`, empty floor, locks, graph and TC list, clear poison and `initialVolatile` (`ConsensusV2/StateMachine.lean:257-268`). `SignerFloorMonotone` compares each old mark to the new mark, requiring the same message at equal round. `SafetyMatchesSignerFloor` requires every mark to be bounded by its phase's node maximum, mapping both timeout families to the timeout maximum. A node lead is legal after C1a. Require agreement with the originating authorization in the trace, never equality of the two maxima as a premise.

**1. Durable invariants.**

```lean
theorem crash_preserves_durable_invariants
    {c : Committee} {H : Height} {s t : NodeState} {xs : List Action}
    (hs : Reachable c H s) (hr : CrashRun c s xs t) :
    SafetyInvariant t.1.safety ∧
    SignerFloorMonotone s.1.signerFloor t.1.signerFloor ∧
    SafetyMatchesSignerFloor t.1.safety t.1.signerFloor
```

Prove the initial case from empty marks. Strengthen induction with consistency of in-flight authorization and the pending message. Use `HonestStep.preserves` (`ConsensusV2/Invariants.lean:641-651`) for safety writes, a four-family split for signer advances and transitivity for paths. Crash and ordinary restart preserve disk by construction. Clean restart changes only the interlock.

**2. Poison exclusion.**

```lean
theorem poison_blocks_all_emissions
    {c : Committee} {s t : NodeState} {xs : List Action}
    (hp : s.1.poisoned = true) (hr : CrashRun c s xs t)
    (hn : Action.cleanRestart ∉ xs) :
    t.1.poisoned = true ∧
    ∀ (m : SignedArtifact) (u : NodeState), ¬ CrashStep c t (.emitSigned m) u
```

Induct over the path to retain the bit, then invert the emission premise. Include a positive example after checked reopen to rule out an always-disabled signer.

**3. Projection.**

```lean
theorem crash_restart_trace_projects_to_valid_trace
    {c : Committee} {H : Height} {s t : NodeState} {xs : List Action}
    (hi : InitialNode H s) (hr : CrashRun c s xs t) :
    ValidValidatorTrace c H (project xs) ∧
    EmissionOrder xs (project xs)
```

`InitialNode` is the initial predicate above. `project` keeps exactly the `TraceEntry` of each successful `persistSafety`. Erase crashes, restarts, other disk operations and volatile steps. **Keep an authorization whose signature never escaped.** Dropping it can break the adjacent post/pre equality required by `ValidValidatorTrace`. `EmissionOrder` gives a strictly increasing map from first emissions to earlier matching authorization indices, preserving validator, phase, round and block. Retransmissions point back to the same index. Induct on the path with the last projected post-state equal to current disk safety and a witness index for any pending work. Never infer emission from persistence.

**4. Agreement under crashes.**

```lean
theorem bft_commit_agreement_with_crash_restart
    (x : CrashExecution) {g₁ g₂ : QcGraph} {a b : Commit}
    {v₁ v₂ : View} {A B : BlockId}
    (ha : x.AuthenticQC a.precommitQc) (hb : x.AuthenticQC b.precommitQc)
    (ra : a.precommitQc.round = ⟨x.H, v₁⟩)
    (rb : b.precommitQc.round = ⟨x.H, v₂⟩)
    (va : verifyCommit x.c g₁ a = .ok A)
    (vb : verifyCommit x.c g₂ b = .ok B) :
    A = B
```

Define `CrashExecution` with `c`, `H > 0`, `n = c.validators.length ≥ 1`, `f`, `Byz.length ≤ f` and `2 * c.quorum > n + f`, honest initial paths and strictly ordered logical action times. Require `AuthenticQC` to imply verification, genuine matching honest emissions before formation and authentic consumed QCs formed before authorization. Construct `SystemExecution` using theorem 3. Assign projected step times from safety persistence, extending beyond the trace by consecutive times. For each honest QC vote use persistence before emission before formation. For consumed QCs use formation before persistence. Apply `bft_verifyCommit_agreement`, which uses `bft_commit_agreement`. Any two commits in an infinite execution occur in a finite prefix, so no bound on the number of earlier crashes is needed.

**5. One recovered prepare step.**

```lean
theorem saved_tc_restart_recovers_liveness_step
    {c : Committee} {d : DurableDiskState} {tc : TimeoutCertificate}
    {v : View} {hq : QcRef} {p : Proposal}
    (hd : ValidDisk c d) (hp : d.poisoned = false)
    (hs : SafetyInvariant d.safety)
    (hm : tc ∈ d.savedTcs) (ht : tc.round = ⟨d.safety.currentHeight, v⟩)
    (hv : verifyTimeoutCertificate c d.qcGraph tc = .ok ())
    (hsel : selectSavedTc c d = some tc) (hh : tc.highQc = some hq)
    (hqv : hq.phase = .prepare ∧ hq.round.height = d.safety.currentHeight ∧
           hq.round.view ≤ v)
    (hf : RoundsAtMost d ⟨d.safety.currentHeight, v⟩)
    (hl : ∀ l, d.safety.lockedQc = some l →
      l.round ≤ hq.round ∧ (l.round = hq.round → l.block = hq.block))
    (hr : p.round = ⟨d.safety.currentHeight, v + 1⟩)
    (hb : p.validQc = some hq ∧ p.block = hq.block)
    (hok : verifyProposal c d.qcGraph p (some tc) = .ok ()) :
    CrashStep c (d, initialVolatile) .restart (d, adoptSavedTc c d) ∧
    (adoptSavedTc c d).currentView = v + 1 ∧
    AboveSignerFloor d.signerFloor p.round ∧
    ∃ s', applyPrepareVote d.safety p = .ok s' ∧ SafetyInvariant s'
```

`ValidDisk` checks domain and height consistency, validated QC references, unique lock slots and safety/floor compatibility. `RoundsAtMost` bounds all three node marks and all four signer families. `AboveSignerFloor` requires a strict increase over every present signer mark. Membership alone cannot dictate the next view when a higher TC exists. Prove the maximum-selection lemma for `selectSavedTc`, reduce adoption using `hsel`, use the same-height successor inequality and apply `prepare_vote_ok_if_lock_dominated`. Check the proposal against the selected TC before taking this step. The conclusion concerns one local prepare. It gives no deadline for quorum progress.

### 6.4 Proof integration

Import the new module from `ConsensusV2.lean` and `ConsensusV2/Verify.lean`. Add the five axiom checks. Append executable section `[8]` after the compact checks beginning at `Main.lean:192`. Replay C1a, C1b, C2, the 1707 lock with a saved TC, two consecutive crashes, rejection of a conflicting mark, poisoned refusal and checked recovery. Include a successful four-validator commit trace with one Byzantine participant. Require a strict refusal for the historical timeout/precommit sequence. Regenerate the theorem and definition tables using the command in `lean-check.toml:1-5` (repository root `scripts/check-lean-formal-proofs:1685-1696`). Review the diff for added declarations only and run the repository proof gate.

## 7. Implementation and verification checklist

These are delivery gates for future work. All commands run at the L1 root except the two catalog commands. Compile the integration test with `--features crash-injection` only. Update the lockfile once when adding the direct dependency, before all `--locked` checks. A nonzero exit fails the milestone. Each negative test must additionally verify its expected refusal. A filtered test run executing zero tests fails.

1. [ ] **Isolate the hooks.** Add the profile, feature forwarding, shared helper, observation stream and release check from Section 3.1 in `Cargo.toml`, `crates/node/Cargo.toml`, `crates/storage/Cargo.toml`, `crates/storage/src/lib.rs`, `crates/storage/src/crash_injection.rs` and `scripts/check-no-crash-injection-in-release`. Add the test dependency from Section 4.2 and its `Cargo.lock` edge. Gate the exact sites in Sections 3.3–3.10. Test invalid selectors, occurrence counting, marker reuse, re-arm, barrier matching, release, drop, expiry, lost control sockets and digest preservation. The release check must prove ordinary release success and injected release rejection for the intended diagnostic.

   ```sh
   cargo check --locked -p postfiat-node --bin postfiat-node
   cargo test --locked -p postfiat-storage --features crash-injection --lib crash_injection
   scripts/check-no-crash-injection-in-release
   ```

2. [ ] **Prove the fixtures and observers.** Add `crates/node/tests/validator_loop_crash_restart_soak.rs` and use the test dependency from step 1. Implement the new ignored `crash_restart_preflight` test for both storage regimes, socket identity, signed traffic, heartbeat replacement and offline parity. Require a complete unarmed round and verified lane traffic before enabling faults.

   ```sh
   cargo test --locked -p postfiat-node --profile crash-soak --features crash-injection \
     --test validator_loop_crash_restart_soak -- --ignored --exact crash_restart_preflight --nocapture
   ```

3. [ ] **Run the fault matrix.** Implement `scripts/run-crash-restart-soak` and the Section 4 audits. The first command is the wrapper’s internal invocation with its private report environment. Resolve the child from Cargo’s `CARGO_BIN_EXE_postfiat-node` for this integration test (`crates/node/tests/local_chain/mod.rs:40`). The remaining commands are the operator entrypoints. Run the three wrapper commands and require exit zero, 28 cases and 22 timing pairs per cycle, the C6b-history prefix and exactly-once replay, equal histories, current bounds met and no orphan processes. Require a forced build failure and malformed test report to produce failure JSON and exit 1 in wrapper tests.

   ```sh
   cargo test --locked -p postfiat-node --profile crash-soak --features crash-injection \
     --test validator_loop_crash_restart_soak -- --ignored --exact validator_loop_crash_restart_soak --nocapture
   scripts/run-crash-restart-soak --output /tmp/crash-4.json --profile local-4v --blocks 80
   scripts/run-crash-restart-soak --output /tmp/crash-6.json --profile local-6v --blocks 240
   scripts/run-crash-restart-soak --output /tmp/crash-7.json --profile local-7v --blocks 240
   ```

4. [ ] **Check the formal extension.** Add `formal/lean/consensus-v2/ConsensusV2/CrashRestart.lean` and update the imports, executable and manifest in Section 6.4. Replace only the fingerprint tables with the printed tables. Preserve the source pins. Require the old fingerprints unchanged, all new statements checked, no new axioms and section `[8]` passing.

   ```sh
   scripts/check-lean-formal-proofs --print-theorems formal/lean/consensus-v2
   scripts/check-lean-formal-proofs
   ```

5. [ ] **Register and schedule Tier 2.** In `superstructure-mvp` update `benchmarks/catalog/postfiatl1v2.toml`, `ss_bench.py`, `ss_bench_eval.py`, `ss_bench_ingest.py` and `tests/test_bench.py`. Run the commands below there. Require lint, real-report round trip, exact metric units, rejection of missing cases, duplicate history rows, wrong sample units or counts, incorrect topology, overlapping credit counted twice, either current ceiling breached, failed cleanup and nonzero runner exits. Enable the cadence in Section 5 only after the four-validator report reproduces the local verdict.

   ```sh
   python3 ss_bench.py lint --json
   python3 -m unittest discover -s tests -p test_bench.py
   ```
