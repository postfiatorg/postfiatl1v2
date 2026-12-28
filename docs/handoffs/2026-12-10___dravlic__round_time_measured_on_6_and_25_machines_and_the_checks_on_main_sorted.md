# Round time measured on 6 and 25 machines, and the checks on main sorted

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-10 UTC

## BLUF

With the late attendance relay sent over the open session ([#677](https://github.com/postfiatorg/postfiatl1v2/pull/677)) and the ML-DSA-87 hello ([#630](https://github.com/postfiatorg/postfiatl1v2/pull/630)), 25 validators on 25 machines run a round in 3.1 s at the median (p90 4.8 s), against 16.0 s without them: 117 blocks in 20.2 minutes, no view change, no stall, 614 link set-ups, 600 of them the first one of each directed pair and 14 repeats on 11 pairs. On six validators in New York, London and Singapore, main `84a71dad5` takes 2.75 s at the median against 4.09 s at `fbbf809df` (the commit r7 is built from), so Wave 4A and 4B took 1.33 s off. With both changes on six machines the median is 2.88 s, while p90 falls from 4.27 s to 3.34 s and one validator uses about 81 % less CPU. On main about 90 % of one validator's CPU (172 of 191 core-seconds) went to SLH-DSA signing in that relay; with both changes no SLH-DSA function shows in its profile, and 54 % of what is left is the re-hashing of store files, the next step of the plan toward your 1.5 s.

All four check workflows on main have failed on every commit since the night merges. I sorted all 44 failing tests: 24 come from three faults in the merged code, 20 are tests that were not updated to intended changes (one of them only slow on the runner). [#675](https://github.com/postfiatorg/postfiatl1v2/pull/675) repairs all of it and records the new lane export identity; it is read twice and its checks are still running. I merged your [#628](https://github.com/postfiatorg/postfiatl1v2/pull/628) at 08:54 UTC (`9e06a5f97`).

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | The round measured on 6 and 25 machines, with CPU profiles; research record ([#678](https://github.com/postfiatorg/postfiatl1v2/pull/678)) | `consensus`, `networking`; Network P0s, latency | measured; the record open as a draft against `superstructure/manifests`, its numbers not yet checked by a second reader | us: a second reader checks its numbers, merge |
| 2 | Late attendance relay over the open session, sessions kept through refused requests, the link key kept in memory ([#677](https://github.com/postfiatorg/postfiatl1v2/pull/677)) | `networking`, `signatures`; Network P0s, latency | open draft at `eeffe4bb9`, measured on 25 and 6 machines; not read by a second reader yet, do not install | us: two reads, merge after #675; you: the rollout in block 2 |
| 3 | Main's four check workflows green again after the merges of 9 and 10 December ([#675](https://github.com/postfiatorg/postfiatl1v2/pull/675)) | `validator-service`, `execution-and-state`, `consensus`, `mempool-and-ordering`, `wallet-proxy`, `pfusdc-bridge` | open draft at `b7eefa440`, read twice, no serious finding; checks running | us: merge when its checks pass; you: the inventory entries and deploy steps in block 3 |
| 4 | Keyed commit counts a direct FastPay fee burn once ([#673](https://github.com/postfiatorg/postfiatl1v2/pull/673)) | `validator-service` | open draft at `ba47a4eed` (the repair with #675 merged in), read twice, plus an outside review with no blocking issue; checks running | us: merge after #675 |
| 5 | The isolated signer's request limit ([#633](https://github.com/postfiatorg/postfiatl1v2/pull/633)) | `validator-service`, `release-and-ops` | open draft at `36ecc45e1`; a fourth round of corrections in work, not read to the end yet, do not install | us: the reads, merge |
| 6 | The listener keeps a validator session when its event log cannot be written ([#674](https://github.com/postfiatorg/postfiatl1v2/pull/674)) | `networking` | open draft at `72157fcc3`, read once, plus an outside review with no blocking issue | us: merge after #675 |
| 7 | A connection gets the long session limit only after its first valid sealed request ([#676](https://github.com/postfiatorg/postfiatl1v2/pull/676)) | `networking` (the map also lists #675's parts while #675's branch is merged into it) | open draft at `701712528`, read twice with no correctness fault; small fixes in work | us: the fixes, merge after #674 |
| 8 | Validator session hello signed with the ML-DSA-87 vote key ([#630](https://github.com/postfiatorg/postfiatl1v2/pull/630), now only this) | `networking`, `validator-service`; order of work 1 | open draft at `c72678440`, read twice; the fix for a vote key at a configured path in work, do not install | us: the fix, its re-read, merge after #676; you: the rollout in block 4 |
| 9 | Compact recovery filing, 25 validators and 64 inputs from a genesis switch-on height ([#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)) | `execution-and-state`, `wallet`, `validator-service`; Network P0s, performance | open draft at `bc58ee6b9`, main `9e06a5f97` merged in, the last repairs from the 9 December review pushed; two more rounds and a read to come, do not install | us: the rounds, the reads, its own identity record, merge |
| 10 | Your #628 | `formal-proofs` | merged by me at 08:54 UTC (`9e06a5f97`) | nothing |

## Current state

State at 13:15 UTC. Nothing live was touched today. All rented test machines are deleted (13:06 UTC).

### 1. `consensus` and `networking`: Network P0s, latency (your target: a round of 1.5 s or less)

**[#678](https://github.com/postfiatorg/postfiatl1v2/pull/678)**, open draft against `superstructure/manifests`: the research record with every number and how it was measured (`docs/research/validator-round-time/2026-12-10-round-after-wave-4.md`). `Task:` none yet.

Six validators of the root-key profile, two each in New York, London and Singapore, 4 vCPU machines, empty blocks, 5 s heartbeat:

| Run | Blocks | Round, median (p10 / p90) | Time between blocks, median / p90 |
|---|---|---|---|
| `fbbf809df` (r7's commit) | 81 in 15 minutes | 4.09 s (3.29 / 7.20) | 10.2 / 15.0 s |
| main `84a71dad5` | 118 in 20 minutes | 2.75 s (2.25 / 4.27) | 8.8 / 17.9 s |
| main `9e06a5f97` with #677 and #630 (`4b5411a4e`), both settings on | 136 in 20.2 minutes | 2.88 s (2.22 / 3.34) | 8.8 / 9.8 s |
| 9 December, `739d8b859` with links kept open, Amsterdam instead of London | 169 in 35 minutes | 5.8 s | 12.1 s |

In every run all six agreed on every block, with no view change. Four of the six machines of the third run were new ones, so its median is not a clean comparison with the second; its tail and its CPU are: p90 3.34 s against 4.27 s, time between blocks p90 9.8 s against 17.9 s, and about 81 % fewer CPU samples on validator-0 (7,433 against 38,483 in 5 minutes).

Where the 2.75 s go on main (medians): prepare votes 0.93 s, precommit votes 1.07 s, the certificate's own work 0.16 s, proposal 0.15 s, saving the block 0.17 s, outbox 0.04 s; about 0.24 s is in no timer. Distance costs about 0.25 s per voting step (the fifth vote for a New York proposer comes from Singapore), so about 0.5 s of the round. Between blocks the 5 s heartbeat is about half of the time.

Where the CPU goes, from 5-minute profiles of one validator:

- On main, when a block's certificate did not count a validator's vote, `broadcast_own_attendance_after_apply` (`crates/node/src/transport_runtime.rs:3090-3138` at `84a71dad5`) sends its attendance vote to each peer on its own thread over a new one-shot connection, each with a link-key envelope signature (`transport_protocol.rs:211-229`; the link key is SLH-DSA-SHA2-256s and is read and rebuilt from its file for every signature). That is one SLH-DSA signature per peer per missed certificate, about 4.2 s of CPU each on a 4 vCPU machine: about 90 % of the validator's CPU (172 of 191 core-seconds).
- A session is closed after any refused request (`transport_runtime.rs:2672`), and opening it again costs two more link-key signatures.
- The round does not wait for this work in the code, but it shares the cores: rounds proposed during such a burst took 4.3 to 4.8 s instead of 2.7 s.
- With #677 and #630 no SLH-DSA function shows in the profile. Of the CPU that is left, 54 % is SHA-256 under `postfiat_state_engine::store::publication::verify_file`, the re-hashing of freshly written store files on each `TransactionalStore::meta` read. Disk syncs stay small.

25 validators, one per machine (10 with 4 vCPU, 15 with 2 or 3 vCPU), built from #604's branch with main `9e06a5f97` merged in (`289e1e1b1`), empty blocks:

| Run | Blocks | Round, median (p90) | Time between blocks, median |
|---|---|---|---|
| #604's branch | 20 in 20.7 minutes | 16.0 s (31.4 s) | 22.8 s |
| with #630's hello (`c72678440`), `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` on all | 72 in 20.7 minutes | 3.6 s (21.3 s) | 10.7 s |
| with the relay over the session, first version, before its fixes | 69 in 20.7 minutes | 3.6 s (15.9 s) | 11.1 s |
| with #677 and #630, both settings on | 117 in 20.2 minutes | 3.1 s (4.8 s) | 10.1 s |

- All 25 agreed in every run. On the first run some blocks took long to arrive (5 gaps of 83 to 418 s, 8 view changes); a 4 vCPU validator had about 3 of its 4 cores busy, 95 % of it SHA-2 and SLH-DSA. With 17 of 25 votes needed, about 8 validators miss each certificate and each of them signs 24 relays.
- With the hello alone the first block came after 12.7 s instead of 90 s, but the relay signatures were still most of one validator's CPU.
- With the first version of the relay over the session, one validator fell 16 blocks behind, and most relay errors involve it.
- With both changes: no view change and no stall, first block after 8.5 s, time between blocks p90 12.3 s, 614 link set-ups, 600 of them the first one of each directed pair and 14 repeats on 11 pairs; the machines' highest 1-minute load during the run was 1.3 to 2.2, against 16 and rising on the first run.

### 2. `networking` and `signatures`: Network P0s, latency; the change built for it

**[#677](https://github.com/postfiatorg/postfiatl1v2/pull/677)**, open draft at `eeffe4bb9`, seven commits on main `9e06a5f97`. `Task:` none yet.

- The parsed link key is kept in memory per key file instead of being read and rebuilt for every signature.
- A session stays open after a request it carried correctly is refused for its content, or because the store is busy; a refusal no longer depends on a fresh state read that could close the connection unanswered, and the sender's warning carries the refusal reason.
- A node setting `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY` (`one-shot` by default, `session`) sends the late attendance relay over the open session without the per-target link-key signature. The attendance vote itself stays signed with the ML-DSA-87 vote key and fully checked on admission.
- Checked: 13 new tests, each new behaviour with its failure line on the code before it; GitHub's checks at 13:12 UTC fail only in jobs that also fail on main `9e06a5f97` (it does not carry #675 yet); the `validator_session_` tests pass; clippy shows no warning in the touched files with and without `new-devnet-accounts`; measured as above. Written and tested, not read by a second reader yet, do not install.
- Not checked: a mixed-version run; a test with a real chain in which a relayed vote is recorded (the session fixture has no chain).

The plan from 2.75 s toward 1.5 s, in the order I would build it. Steps 1 and 2 are measured; every other gain is estimated from the profiles and the code.

1. #677, read twice and merged: measured above.
2. #630, the ML-DSA-87 hello: a new link costs 0.75 s instead of 9.9 s (measured 9 December); at 25 validators it alone took the round from 16.0 s to 3.6 s.
3. No re-hashing of freshly written store files: 54 % of the CPU left with steps 1 and 2 (measured share); up to about 0.3 s of CPU per block (estimated).
4. The voter's minimum interval measured from the block's time instead of the moment the voter first saw it: about 1.3 s less time between blocks on main. A local voting policy, not a consensus rule; 20 to 40 lines.
5. Timers for the 0.24 s no timer covers, and local work split from waiting inside the two voting steps. About 15 lines; changes no behaviour.
6. The block run once per round instead of up to three times (the vote step's result reused for the apply and for the engine's evidence): 0.2 to 0.6 s. It drops a second check against engine divergence, so it needs a careful read.
7. The apply prepared while the precommit votes come in: 0.3 to 0.5 s, with crash tests.
8. The validator list and context built once per height: 0.06 to 0.3 s.

Steps 3 and 6 to 8 together are estimated at 0.6 to 1.7 s off the round, so 1.5 s is reached only if the estimates hold toward their upper end. The two voting steps carry about 0.5 s of distance that no local change removes.

### 3. `validator-service`, `execution-and-state`, `consensus`, `mempool-and-ordering`, `wallet-proxy`, `pfusdc-bridge`: the checks on main after the merges of 9 and 10 December

**[#675](https://github.com/postfiatorg/postfiatl1v2/pull/675)**, open draft at `b7eefa440`. `Task:` none yet.

From #650 (`product-security-ci`), #651 (`rust-ci`, `pft-lane-export-identity`) and #652 (`docs-build`) on, all four workflows failed on every commit of main. On `84a71dad5`: 44 failing tests in 7 jobs, `cargo fmt` in 26 files, the runtime default scan on one wallet-proxy test (`wallet-proxy/test_p0_crash_and_resource_caps.js:353`), two docs links to `benchmarks/prod-soak/*.json`, the proof public-input inventory, one frozen keyed-ledger codec hash and the lane export identity record.

Three faults in the merged code, 24 tests, each repaired in its own commit with a test:

| From | What the code did on main | Repair | Tests |
|---|---|---|---|
| #651 | `build_consensus_v2_genesis_for_init` (`crates/node/src/lifecycle_queries.rs:595-597`) and the consensus v2 topology writer built the PQ rehearsal chain with `Genesis::for_new_chain`, so its genesis no longer matched the pinned rehearsal genesis hash and the fixtures stopped at `pq_fixture_wrong_genesis` | the rehearsal chain id keeps its earlier constructor; a test pins that every other chain id gets exactly the genesis it got before (`a8eeccdcf`, `b58250e67`, `744867a61`, `e60ca49f8`) | 22 |
| #658 | `pfusdc_arc_recovery_v1_activation_height` was missing from Cobalt's accepted kind list (`crates/consensus_cobalt/src/internal_validation.rs`, plain-kind match of `validate_amendment_kind`), so ratifying it was refused | the kind is added (`2ea400ce1`) | 1 |
| #660 | the wallet proxy's burn field list (`wallet-proxy/private-actions.js:72`, `UNSIGNED_BURN`) lacked the optional signed `orchard_delivery`, so the proxy refused a wallet-built ingress burn with 400 | the field is added, with a proxy test (`6658f56bf`, `53b4cf58c`) | 1 |

The other 20 tests: 19 were not updated to intended changes and are updated with every check kept: #659's FastPay pruning on new chains (8 replay and recovery tests, the fence recovery count, the keyed-ledger codec hash with the new mint version row), the governance kind lists after #651, #656, #659 and #664, the legacy AssetOrchard ingress tests after #660 (the wan-devnet Orchard swap test among them, compiled here and run by CI), the two appointed-account Orchard binding tests, the committed operation schema after #658, the lane export refusal message after #672. One, `b23_rpc_serve_offer_create_cancel_finality_returns_literal_receipts` ("transport listen timeout"), is unchanged: it passed three times in a row on a build machine, so the CI failure looks like runner load; not proven.

From checks that had not run on main since the merges, #675 also clears four clippy findings in production code (#659, #666, #667) without a change of behaviour, and adds account fixtures for #658's `arc_header_sync_v1` and `arc_deposit_cancel_v1` to the appointed-account inventory.

Its last commit records the lane export identity, from two hosted builds at `a8eeccdcf` (runs 48533985105 and 48533999274) with the same result: ELF sha256 `1dbbee2f2752ca4c33930c09eafd7c4c819f12d2e3138a8b8743026d7644c61f`, verifying key `0x002f7fa1a195867af45ff7abb1e46e2c7fdc70f530699c993147316c785f58c9`. No guest input changed after `a8eeccdcf`. Before: #631's `1a868c387c0b…` / `0x007c8d50…1d30`; main `9e06a5f97` builds `18e8c423a1ee…` / `0x008fd0f7…34ea`. The guest's own statement did not change; it moved because the merges change crates the guest links (`crates/types`, `crates/ordering_fast`, `crates/pfusdc_proofs`, `crates/consensus_cobalt`). The identity jobs of #673 and #633, which carry #675's branch, build exactly this identity.

The proof public-input inventory: 7 of 117 pinned sources changed since #631. #675 re-pins them with a refresh record of what changed. Per source, what changed and what follows on your side:

| Source | What changed | Rebuild, recompute or redeploy |
|---|---|---|
| `crates/node/src/execution_actions.rs` | dispatch of the new activation heights (#651, #655, #656, #658, #659, #660, #664); no proof layout | none; nodes need the rules at activation |
| `crates/privacy_orchard/src/verify.rs` | #660: a signed funding binding of the native deposit (domain `postfiat.privacy.orchard.deposit.funding-binding.v1`); the Halo2 instance layout and keys are unchanged | wallets and deposit builders sign the binding before activation; no circuit or key rebuild |
| `crates/types/src/pfusdc_tier4_types.rs` | #656: Arc state tags 13 to 18; #658: tag 19, the 142-byte Arc header-sync statement, the rejection leaf and mixed exit trees; existing deposit, withdrawal and checkpoint encodings kept | witness builders for mixed exit trees; the two new recovery guests and their keys |
| `crates/types/src/account_owned_asset_types.rs` | #658: a `cancelled` status for Arc-finality deposits | none for proofs; ledger readers and validators updated |
| `crates/ethereum-contracts/src/PFTLFinalityVerifierV1.sol` | #658: `verifyDepositRejection(bytes,bytes)` and `ARC_REFUND_PROGRAM_VKEY` (`0x00715b7fb990295ea83cbcf6fbba3eb5537c3ee7b04a974385c78b1605c046c9`) | refunds need this verifier deployed with a refund-capable vault and bound; existing withdrawals and checkpoints keep working on the deployed contracts |
| `crates/types/src/market_nav_asset_types.rs` | #659: an optional `fastpay_mint_version` in committed ledger state; #655: escrow digest check; #658: `cancelled` | none for proofs; nodes agree on the state at activation |
| `crates/execution/src/nav_vault_asset_execution.rs` | #658: header sync verified on the node under `0x00de79ddc341a717f40c7334c027652cf8713c62fd33c54514874ed28c1d65ee`; #664: the 10^6 valuation scale | private settlement proofs and reserve packets whose values change after activation are recomputed; no new proof key |

The two new Arc recovery guests (header sync, refund) are not classified in the inventory's systems yet. They need their own entries (guest entry points, statement sources, consuming checks, ELF identities); if they become new top-level systems, the checker's exact-nine rule changes too (`scripts/test-proof-public-input-inventory:39-50`). Their committed ELF file hashes are `6c657b7c…0f507` (header sync) and `80f79ada…4c187` (refund); I did not derive their keys. As the owner of the inventory, that classification is yours.

One open point from #660: from the binding height (height 1 on every chain built with `Genesis::for_new_chain`) the node refuses an ingress burn without the signed `orchard_delivery` (`crates/execution/src/entrypoints.rs:1285-1290`). No wallet code builds that field yet: the shielded navswap preflight burn template (`wallet-proxy/navswap-shielded.js:1337-1343`) has none, and `wallet-web/src` does not mention it. Not reproduced; no app call site outside tests uses this path today. I can open a separate pull request in which the preflight exposes the delivery digest and the binding height and the wallet signs the field, if you want it.

Noted from the reads, older than the merges and not changed in #675: the Rust SDK's archive validator (`crates/rpc_sdk/src/response_validation.rs:3521`) accepts only four governance amendment kinds (`validator_set`, `crypto_policy`, `bridge_witness_epoch`, `authority_mode`), so a client that validates a `batch_archive` or `archive_window` holding any activation amendment refuses it.

Checked: each group with the workflows' own commands; two independent reads, with no serious finding (their minor points fixed on the branch); `scripts/test-proof-public-input-inventory` passes. GitHub's checks on `b7eefa440` at 13:12 UTC: 16 passed, 3 skipped, 4 still running, none failed.

### 4. `networking` and `validator-service`: the validator links

The keep-open part of #630 (four of its commits) reached main through #662 and is in r7, with most of the fixes from my first read of it. #630 now holds only the ML-DSA-87 hello. The merge order is #674, #676, #630.

**[#674](https://github.com/postfiatorg/postfiatl1v2/pull/674)**, open draft at `72157fcc3` (#675's branch merged in). `Task:` none yet. On the listening side, after the hello reply had gone out, the HELLO event and the session-established event were written with `?`, so a log that could not be written (a full disk, a poisoned lock) closed a session the dialer already counted as open. This is the point `citadelculture` raised on #630 (review 6266754341). Both writes are now best-effort, as on the dialing side. Three tests: the production handler keeps the session with an unwritable log (fails on main, passes with the change), the dialer's request succeeds with an unwritable log, and the 4,096-request limit with the hello counted as the first. `transport_` tests pass with and without `new-devnet-accounts`. Read once with no finding in the change; the outside review (6278239263) found no blocking issue. On the head, one six-validator loop test (`validator_loop_six_validators_finalise_fifty_rpc_transactions_in_few_blocks`) failed with "pending file changed during admission; retry submission", in code the change does not touch; not run again yet. The listener's event writes for vote, batch and refusal answers still use `?`; that is older and goes in a follow-up.

**[#676](https://github.com/postfiatorg/postfiatl1v2/pull/676)**, open draft at `701712528`. `Task:` none yet. A connection gets the long session limit only after its first valid sealed request.

**[#630](https://github.com/postfiatorg/postfiatl1v2/pull/630)**, open draft at `c72678440`. `Task:` none yet. Main is merged in (no rebase); the diff to main is five files (`transport_protocol.rs`, `transport_session.rs`, `transport_runtime.rs`, `validator_loop.rs`, the tests), and the keep-open code stands exactly as main has it, with main's 60 s idle value. Measured on 9 December on six machines: a session opens in 0.75 s at the median instead of 9.9 s, the hello is 16,750 B instead of 62,036 B; today at 25 validators it took the round from 16.0 s to 3.6 s (block 1). Two reads today: the signer is bound to its committee entry as a vote is, a key outside the list or another validator's vote key is refused before any key is used, and the form is bound into the session keys. One read found that a validator in file mode with its vote key at a non-default path could not sign the v2 hello; the fix is in work and is read again before the merge. Do not install before that.

I would close #603 once #676 is merged and the rollout reaches `v2-only`; #606 then needs only its tests adapted.

### 5. `validator-service`: the keyed commit's supply check

**[#673](https://github.com/postfiatorg/postfiatl1v2/pull/673)**, open draft at `ba47a4eed` (the repair with #675's branch merged in). `Task:` none yet.

- On a root-key chain whose blocks are committed through the keyed ledger, a block with a direct FastPay transfer or unwrap that pays a fee was certified and then refused at commit. `keyed_ledger::certified::execute` applied the block's FastPay pre-state effects before reading the "live before" supply; the payload then settles the same effects again and its receipt reports the fee, so `verify_native_pft_transition` subtracted the fee twice.
- Now the early apply runs only on chains without a root-key hash, as ordinary replay already does; on root-key chains a read-only check that every effect input exists in the certified parent at its exact version takes its place. The keyed commit runs the same functions, in the same order, on the same parent as the validators that certified the block. Chains without a root-key hash are unchanged. No activation height: the certifying path does not change.
- Test: `keyed_commit_burns_a_direct_fastpay_fee_once` (fee 0 and 1, validator directory and fresh copy, equal receipts, ledgers and keyed roots), in the `release-node` job. On main `9e06a5f97` it fails with "block 4 native supply conservation failed: live before 999998498, receipt fee burn 1, expected live after 999998497, observed 999998498"; with the change it passes. The change itself does not move the lane export program.
- Read twice, both found the repair right; the outside review (6278793431) found no blocking issue. GitHub's checks on the head at 13:12 UTC: 14 passed, 3 skipped, 6 still running, none failed.

### 6. `validator-service` and `release-and-ops`: the isolated signer's request limit

**[#633](https://github.com/postfiatorg/postfiatl1v2/pull/633)**, open draft at `36ecc45e1`. `Task:` none yet.

The isolated signer refused any request over 1 MiB before reading it, while block proposals and certificate votes carry the block's full list of FastPay effects. The signer's request limit now follows the largest legal block record of either profile, plus the fields a proposal adds: 134,414,336 B, still checked on the length prefix before the body is read. At most 4 bodies over 1 MiB are held at once, and a large request waits for a free slot until its deadline. Signer tests pass with and without `new-devnet-accounts`. A fourth round of corrections from the reads is in work; not read to the end yet, do not install. The outside review of the first round (6262471376) found no blocking issue.

### 7. `execution-and-state`, `wallet`, `validator-service` and others: Network P0s, performance

**[#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)**, open draft at `bc58ee6b9`. `Task: task_4b14803a9d2242db987c0c16739856f7`.

- I merged main `9e06a5f97` into it (seven files conflicted; main's new genesis fields, #659's mint-version floor and both wallet imports kept; the two packaged wallet WASM bundles rebuilt from the merged source, and main's source alone rebuilds to main's committed bundles byte for byte).
- The two `fastpay_profile_limits` failures were in the tests: they decoded 25-vote and 255-byte-id frames with the legacy limits after the decoder started to take its limits from the chain. They now decode with the chain's rules and check that the legacy limits refuse the same frames (`819c8d220`). `fastpay_profile_limits` (10, including a real 25-validator chain with 64 inputs in one process) and `cold_start_same_dir` (2) pass.
- A proposer declines a filing of the wrong form at the switch-on height; its test fails on the code before the repair and passes after.
- The last repairs from the 9 December review are pushed (`bc58ee6b9`). The first read of the repairs found two medium points in #604's own code: one historical replay call still reads block files with the 64 MiB limit on a profile chain without the switch-on field (`crates/node/src/governance.rs:2856`; main reads them with 8 MiB), and the FastPay RPC v2 server reads the chain tip from the store for every frame (`crates/node/src/fastpay_rpc_v2.rs:1433-1443`). Both are fixed in #604 before the merge, with #675's branch merged in, followed by a read of those rounds.
- Today's 25-validator runs (block 1) were built from this branch with the switch-on height 1, and all 25 validators agreed in every run.
- Two notes on #659 and #604 together, from reading the code, not from a test; main behaves the same for the text filings. With pruning active, a cancellation accepted at height H keeps its fence through H; the same signed order sent again naming H+1 is admitted to the mempool against the ledger of H and then refused by the block at H+1 on stale inputs. Nothing settles twice; admission and candidate selection could use the same pruning boundary as block execution (`crates/node/src/mempool_proposals.rs:1067`, `crates/node/src/execution_actions.rs:238`, `crates/execution/src/owned_transfer_recovery.rs:2054`, at `257e87187`). After its records are collected, the recovery status of a settled lock can read `open_or_unknown` (`crates/node/src/fastpay_recovery_node.rs:3789`, `:3867`); the status could say that a record was pruned, or keep a small terminal marker.
- The change moves the lane export program, so #604 records its own identity as its last step before the merge.

## Next decision or action

Ours, in order:

1. #675 merged as soon as its checks pass, so main is green again; then #673 and #674 on a green main.
2. The round: #677 read twice and merged; #676, then #630 after its fix and re-read; then step 3 of the plan in block 2 (the store re-hashing), measured on the same six machines.
3. #633: its corrections read, merge.
4. #604: two more rounds and their read, its identity record, merge.
5. A follow-up that makes the listener's other event writes best-effort; #603 closed after #676 and `v2-only`.
6. The full benchmark at 6, 12, 16 and 25 validators under payment load, once #604, #630, #677 and a green main are in. Today's 25-validator runs with empty blocks are its first part.

What your side does after each merge (no genesis or governance change unless named):

- #675: any prover or verifier pin of the lane export program takes the identity in block 3 when a network moves to that main; the steps per source in the table of block 3.
- #673, #674, #676, #633: nodes and isolated signers built from the new main; no setting.
- #677 and #630, once both are merged: all validators on the new binary with both settings unset; then `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` and `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session` on each validator, restarted one at a time. A validator without #677 refuses a relay inside a session and closes it, so `session` waits until all of them run the new binary. Later `v2-only` on all stops accepting the old hello.
- #604: a root-key network with more than 7 validators needs `fastpay_compact_recovery_activation_height: 1` in its genesis (with a later height the genesis set is capped at 7, `crates/types/src/validator_profile.rs:236-241`), nodes and wallets built from that code, and isolated signers started with `--genesis-file`.
- The Task Node's FastPay builder fixes 7 validators and 16 inputs (`src/features/wallet/l1/lib/fastpay.js:8-11`, `server/l1/fastpay-order.js:26-32` in `postfiatorg/tasknode`). A chain that switches on 25 and 64 can be used by the Task Node only up to those numbers until they come from the chain.

Yours to decide:

| What | First asked | What it blocks |
|---|---|---|
| Your list of 10 December (Tier A, B, C) names no owner. Which items do you want from me? My lean: I stay on the round time and on finishing #604, #630 and the repairs above; the Tier C items in `networking` and `mempool-and-ordering` fit after that | 2026-12-10 | the order after this week |
| The Task Node's 7 validators and 16 inputs taken from the chain: on my side, or with your Task Node work? | 2026-12-10 | the Task Node on a 25-validator chain |
| The signed `orchard_delivery` in the wallet (block 3): do you want the pull request from me? | 2026-12-10 | wallet-built ingress burns from the binding height |
| The two Arc recovery guests in the proof inventory (block 3) | 2026-12-10 | a complete inventory |
| When should ML-DSA-87 in the bridge proofs start, against the next Lean suites? My lean is still to finish order of work 1 first | 2026-12-09 | the order of the next week |
| Must the new bridge programs still prove older ML-DSA-65 networks, or do those keep their existing releases? | 2026-12-09 | the shape of bridge pull request B |
| Has the validator set of `postfiat-testnet-1` changed since its genesis? The first phase follows the genesis set only | 2026-12-09 | whether the first phase is enough |
| Must the bridges follow a `Retire` switch to SLH-DSA-SHA2-256s votes, and must the guest check the genesis registration proofs again? | 2026-12-09 | the second phase |
| Hold the bridge deploy for #586 and #608 until ML-DSA-87 is in the bridge proofs | 2026-12-09 | one deploy for all |
| Is devnet-2 (`v0.5.0-devnet2`) switched off? If so, I drop the port of #601 to its release branch | 2026-12-09 | the port of #601 |
| An independent read of #622 from me? | 2026-12-09 | nothing now |
| Research as its own kind on the map, or `[[docs]]` entries as in #585? | 2026-12-07, #585 | how research records are listed |
| With an activation height above 1, one rule for the committee below it everywhere? | 2026-12-07, #547 | nothing while the value is 1 |
| #506: close or re-cut? #403, #406, #409, #468, #398: carry or close? | 2026-12-07 | which we rebuild |

## References

- The handoff this one answers: your handoff of 10 December ([#663](https://github.com/postfiatorg/postfiatl1v2/pull/663)) and the stand-up agenda of 9 December; your research request [#635](https://github.com/postfiatorg/postfiatl1v2/pull/635) (the 1.5 s target).
- Ours today: [#678](https://github.com/postfiatorg/postfiatl1v2/pull/678), [#677](https://github.com/postfiatorg/postfiatl1v2/pull/677), [#675](https://github.com/postfiatorg/postfiatl1v2/pull/675), [#673](https://github.com/postfiatorg/postfiatl1v2/pull/673), [#674](https://github.com/postfiatorg/postfiatl1v2/pull/674), [#676](https://github.com/postfiatorg/postfiatl1v2/pull/676), [#630](https://github.com/postfiatorg/postfiatl1v2/pull/630), [#633](https://github.com/postfiatorg/postfiatl1v2/pull/633), [#604](https://github.com/postfiatorg/postfiatl1v2/pull/604). Stopped: [#603](https://github.com/postfiatorg/postfiatl1v2/pull/603), [#606](https://github.com/postfiatorg/postfiatl1v2/pull/606).
- Yours named here: [#628](https://github.com/postfiatorg/postfiatl1v2/pull/628), [#662](https://github.com/postfiatorg/postfiatl1v2/pull/662), #650 to #672, [#622](https://github.com/postfiatorg/postfiatl1v2/pull/622).
- Main's failing runs on `84a71dad5`: `rust-ci` 48474901862, `product-security-ci` 48474901864, `pft-lane-export-identity` 48474901883, `docs-build` 48474901955.
- Priority pages: The new chain and Network P0s (`big_milestone/pillars/12-network-p0s.md`), on `superstructure/manifests`.
- Yesterday's handoff: [`2026-12-09___dravlic__validator_links_kept_open_on_six_machines_and_the_fastpay_and_link_repairs_merged.md`](2026-12-09___dravlic__validator_links_kept_open_on_six_machines_and_the_fastpay_and_link_repairs_merged.md).

## Not checked

- The round: all blocks were empty; no payments. The main profile's call stacks stop above the signature library, so the caller comes from the code; the 25-validator CPU samples have no call stacks. Four of the six machines changed before the third six-machine run.
- #677: no mixed-version run, no real-chain test of a recorded relayed vote; its two reads.
- #675: the full CI run on `b7eefa440` (still running when this was written). The inventory read compared source behaviour only: no guest rebuilt, no key derived, no contract or deployment checked.
- #673: a chain with real FastPay load.
- #674: no run with a log that really fills up (the tests use a log file that refuses writes); the failed six-validator loop test not run again. #630: no network running v1 and v2 side by side.
- #604: a 25-validator network under FastPay load with 64-input filings; the full wallet-web and extension suites after the bundle rebuild.
- #633: the reads of its last rounds.

## On the map

Checked at 13:10 UTC (`bin/superstructure.py check`): on the live map 8 of the 40 named items show tied to a part and a task. #676 and #677, opened at 12:41 and 12:46 UTC, are not on the live map yet; the map run from its repository with today's GitHub data shows both. The live map is behind, so nothing needs changing on our side.

- Tied to a part and a task: #604 (`validator-service`, `wallet`, `execution-and-state`, `release-and-ops`, `consensus`, `networking`) and its task `task_4b14803a9d2242db987c0c16739856f7`; for context #586, #608, #547, #506, #403, #468.
- Tied to a part, no task, because no Task Node task exists for them yet: #675 (`validator-service`, `execution-and-state`, `wallet-proxy`, `consensus`, `mempool-and-ordering`, `pfusdc-bridge`), #673 (`validator-service`), #674 (`networking`), #630 (`networking`, `validator-service`, `network-p0s`), #633 (`validator-service`, `release-and-ops`), #603, #606; on the map run from its repository, #677 (`networking`, `signatures`) and #676 (the parts of #675's branch merged into it). Yours and for context: #628 (`formal-proofs`), #635, #662, #622, #650, #651, #652, #655, #656, #657, #658, #659, #660, #664, #666, #667, #672, #631, #601, #585, #406, #409.
- No part and no task: #663 (a handoff) and #398.
- #678, the research record, is not on the live map yet; the map run from its repository shows it under `consensus` and `networking`, no task.
