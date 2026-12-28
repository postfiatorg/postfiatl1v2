# Validator links kept open on six machines, and the FastPay and link repairs merged

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-09 UTC

## BLUF

With the validator links kept open across rounds, a round on six validators in New York, Amsterdam and Singapore takes 5.8 s at the median instead of 14.3 s on today's main on the same machines, and a link opened with the ML-DSA-87 hello takes 0.75 s instead of 9.9 s. Both are in draft [#630](https://github.com/postfiatorg/postfiatl1v2/pull/630); the three runs are in the research record [#632](https://github.com/postfiatorg/postfiatl1v2/pull/632), merged. Merged on main today: the FastPay repairs [#601](https://github.com/postfiatorg/postfiatl1v2/pull/601), the lighter first read of a validator link frame [#605](https://github.com/postfiatorg/postfiatl1v2/pull/605), the lane export identity after #601 [#631](https://github.com/postfiatorg/postfiatl1v2/pull/631), the cold start and FastPay lock order [#613](https://github.com/postfiatorg/postfiatl1v2/pull/613), and your handoff update [#629](https://github.com/postfiatorg/postfiatl1v2/pull/629). The smaller recovery filing [#604](https://github.com/postfiatorg/postfiatl1v2/pull/604) is not merged yet. The bridge deploy listed yesterday should wait for ML-DSA-87 in the bridge proofs (block 4).

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Validator links kept open across rounds; the link hello signed with the validator's ML-DSA-87 vote key ([#630](https://github.com/postfiatorg/postfiatl1v2/pull/630)); research record ([#632](https://github.com/postfiatorg/postfiatl1v2/pull/632)) | #630: `networking`, `validator-service`, `network-p0s`; #632: `networking`, `consensus`; Network P0s, latency; The new chain, order of work 1 | #630 open draft at `e50da648d`, measured on six machines; the keep-open part read once, its findings fixed; the ML-DSA-87 hello and the fixes not read by a second reader yet. #632 merged on `superstructure/manifests` (`6870167f6`), every number recomputed from the raw data by a second reader | us: two second reads, then merge; you: roll the validators after the merge |
| 2 | FastPay certificate accepted whatever its vote order, lane deposits refused at the fence limit, ledger saved on bridge blocks ([#601](https://github.com/postfiatorg/postfiatl1v2/pull/601)) | `execution-and-state`, `validator-service`, `networking`, `release-and-ops`; The new chain | merged (`a8b4634ce`), read twice | you: the validators get it when they move to this main |
| 3 | Lane export proof identity recorded after #601 ([#631](https://github.com/postfiatorg/postfiatl1v2/pull/631)) | `bridge-core` | merged (`050623fd4`) | you: the new identity for any prover or verifier pin (block 3) |
| 4 | First validator link frame read without building a JSON tree ([#605](https://github.com/postfiatorg/postfiatl1v2/pull/605)) | `networking`; Network P0s | merged (`6c80e2206`), read twice | nothing |
| 5 | Cold start: writer lease before the commit lock, and the same order on the FastPay request path ([#613](https://github.com/postfiatorg/postfiatl1v2/pull/613)) | `validator-service`, `execution-and-state`, `networking`; The new chain | merged (`6b2cf0c4f`), the FastPay change read twice | nothing |
| 6 | Compact recovery filing, 25 validators and 64 inputs from a genesis switch-on height ([#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)) | `execution-and-state`, `wallet`, `validator-service`, `consensus`, `networking`, `release-and-ops`; Network P0s, performance; The new chain | open draft at `a9ed0bb35`, every check passed; reviewed twice today, no serious fault in the compact form; repairs written and tested, not pushed | us: the repairs, their second reads, its lane export identity, merge |
| 7 | The isolated signer's request limit, found by the same review ([#633](https://github.com/postfiatorg/postfiatl1v2/pull/633)) | `validator-service` | open draft at `37e5d03a7`; written and tested, not read by a second reader yet | us: two reads, merge, before any network sets the switch-on height |
| 8 | ML-DSA-87 validators in the bridge proofs | `pfusdc-bridge`, `bridge-core` | design written, checked against main `6c80e2206` and corrected after an independent read; no code yet | you: three questions and holding the bridge deploy; us: two pull requests |
| 9 | Your Lean suite [#628](https://github.com/postfiatorg/postfiatl1v2/pull/628) and handoff update [#629](https://github.com/postfiatorg/postfiatl1v2/pull/629) | #628: `formal-proofs`; #629: no part (a handoff) | #629 merged (`739d8b859`); #628 held | #628: an answer to the review note of 03:22 UTC |

## Current state

State at 12:30 UTC. Nothing live was touched today. Six test machines were rented for the runs and are all deleted.

### Your last list (#629, "Remaining Follow-Up Items"), item by item

1. **#629 and #628.** I merged #629 at 09:36 UTC (`739d8b859`). #628 is held: the review note of 03:22 UTC on it names nine modeled Rust files while five are pinned, and it had no answer at 12:29 UTC; its 21 checks pass. I merge #628 once the note is answered. Main's checks at 12:29 UTC: `rust-ci` and `product-security-ci` passed on `a8b4634ce` and `739d8b859`. `pft-lane-export-identity` was red on `a8b4634ce` and `739d8b859`, because #601 moved the lane export program, and passed again on `050623fd4` (#631) and `6c80e2206`. On `050623fd4` and `6c80e2206`, `docs-build` and `product-security-ci` passed and `rust-ci` was still running; on `6b2cf0c4f` (#613, main's head), `docs-build` passed and the other three were still running. None had failed. `lean-models` runs on main only for changes under `formal/lean/` and once a night; its last run, 06:00 UTC on `bd2977c35`, passed, and the next nightly run is the first to cover today's merges.
2. **The Task Node deploy to Fly (`postfiatorg/tasknode` pull requests 513 to 519).** Not done. It needs access to the Fly account, which I do not have, so it stays on your side unless you give me access and want me to do it.
3. **The ZOZ NFT carry-over and switching off `postfiatd`.** These need the signed owner maps of the four owners and your hosts, so they stay on your side.
4. **ML-DSA-87 in the bridge proofs, and the next Lean suites.** The design for the bridge proofs is written (block 4). The next Lean suites are not started; I ask below which you want first.

### Order of work 1 on your map, item by item

| Item | Where it stands |
|---|---|
| Keep validator links open across rounds | done in draft #630, measured on six machines (block 1) |
| Sign validator links with ML-DSA-87 | in the same draft #630, measured (block 1) |
| #601 | merged (`a8b4634ce`) |
| #605 | merged (`6c80e2206`) |
| #613 | merged (`6b2cf0c4f`) |
| #604 | not merged: the repairs from today's reviews first (block 5) |
| #603 | stopped; I rebuild it after #630, because the ML-DSA-87 hello changes the same first message. With a fast signature and links that stay open, a copied hello costs the listener little: about 30 hellos an hour instead of about 850, and about 0.2 s of work each instead of about 3.8 s |
| #606 | after the rebuilt #603, since some of its tests check the hello's form |

### 1. `networking` and `validator-service`: Network P0s, latency; The new chain, order of work 1

**[#630](https://github.com/postfiatorg/postfiatl1v2/pull/630)**, open draft at `e50da648d`. `Task:` none yet.

Six validators of the root-key profile, two each in New York, Amsterdam and Singapore, 4 vCPU machines, the same kind as on 8 December; 5 s heartbeat, empty blocks.

| Run | Time | Blocks | Round, median | Link set-ups |
|---|---|---|---|---|
| Main `739d8b859` | 12 minutes | 35 | 14.3 s | 175, five per block |
| Links kept open | 35 minutes | 169 | 5.8 s | 30 in the first two minutes, then none |
| Links kept open, ML-DSA-87 hello | 30 minutes | 151 | 5.6 s | set-up 753 ms at the median instead of 9,855 ms |

- With links kept open a new block came every 12.1 s instead of 20.8 s. In every run all six ended on one tip, with no view change, stall or restart. The ML-DSA-87 hello is 16,750 B instead of 62,036 B, and the first block came 11.0 s after the start instead of 20.2 s.
- What changed. A connection with an established session waits up to 2 h for its next request; the 10 s limit stays for plain connections and the hello. The dialer retires a session after 1 h or 4,096 requests; there is no re-keying. A request on a session the peer closed is sent once more on a fresh one, and TCP keepalive notices a crashed peer in about 90 s. The second part adds hello v2 (`postfiat-validator-session-mldsa-v2`), signed under the transport context with the key the validator's votes verify under at the next block, and refused for a non-member or any other key. Every new binary accepts v1 and v2; the node setting `POSTFIAT_VALIDATOR_SESSION_HELLO` (`v1` by default, `v2`, `v2-only`) chooses what a node sends and whether it still accepts v1, and a bad value stops the node at start.
- Checked: 13 new tests, each failing on the code before it and passing after (one guards a derivation that was already right and fails when it is broken); on the head with main merged in they pass, with #605's 7 frame tests, `keyed_profile_transport` and clippy with `-D warnings` with and without `new-devnet-accounts`. GitHub's checks on `e50da648d` at 12:29 UTC: 14 passed, 1 skipped, 4 still running (`test`, `test-pq`, `test-workspace`, `open-reserve-proof-kit`), none failed.
- Read: the keep-open part once, with no serious finding; its two medium findings and one missing test are fixed on the branch. The ML-DSA-87 hello and the fixes are written and tested, not read by a second reader yet, do not install.
- For the budgets on Network P0s, which you set after the links stay open: the numbers above are the ones I have, all with empty blocks. Where the remaining 5.8 s go inside a round is not measured yet.
- The record of the three runs, with every number and how it was measured: `docs/research/validator-round-time/2026-12-09-validator-links-kept-open.md` on `superstructure/manifests`, merged as [#632](https://github.com/postfiatorg/postfiatl1v2/pull/632) (`6870167f6`); every number in it was recomputed from the raw data by a second reader.

**[#605](https://github.com/postfiatorg/postfiatl1v2/pull/605)**, merged at 11:20 UTC as `6c80e2206`. `Task:` none yet. The first line of a validator link was parsed into a full JSON tree only to learn its kind; it is now read with a small typed read, and every input is accepted or refused as before. Its one failed job, a port clash in a test it does not touch, passed when run again. The review of 8 December by `citadelculture`, on an older head, found no fault.

### 2. `execution-and-state`, `validator-service` and `networking`: The new chain, the FastPay code in the node

**[#601](https://github.com/postfiatorg/postfiatl1v2/pull/601)**, merged at 09:36 UTC as `a8b4634ce`. `Task:` none yet. As described yesterday: a fast payment certificate is accepted whatever the order of its votes, a lane deposit is refused at admission and at block building once the fence limit is reached, and a certified bridge block that changes the ledger saves it. Read twice; all 18 checks passed on its head, and the test merge with `bd2977c35` was clean.

**[#613](https://github.com/postfiatorg/postfiatl1v2/pull/613)**, merged at 12:21 UTC as `6b2cf0c4f`. `Task:` none yet. The cold start part is as described yesterday: recovery takes the store's writer lease before the commit lock, and debug builds stop when a thread opens the store's writer while holding the commit lock.

- The debug lock-order check this change adds found the same kind of ordering on the FastPay request path: on a ledger cache hit, `lock_and_load_fastpay_state` took `.ordered-commit.lock` without the store's writer lease, and the signer checks under that lock then opened the store. All five callers (sign, unwrap sign, cancel attest, apply, unwrap apply) went through it, and 13 unit tests in the debug test job stopped on the check. `8c12dc790` takes the lease first on every call; `bbb829542` makes the FastPay cache tests count store opens per call. The cost: none in the root-key profile, where the signer checks opened the store on every call anyway; in the older profile a cache hit now pays one store open and the lease wait.
- Checked: the 13 tests pass on `8c12dc790`, `54e12d2ee` and `bbb829542`; the read-summary, activation, engine-reload and catch-up groups (27) pass; all 18 checks passed on `bbb829542` (the `test` job: 967 passed, 0 failed), and its identity job builds the identity #631 records, so main's record stays valid. Two independent reads of the FastPay change found no fault. The review by `citadelculture` (6251340008) found no blocking fault; its three coverage notes are in our next steps.

### 3. `bridge-core`: the lane export identity

**[#631](https://github.com/postfiatorg/postfiatl1v2/pull/631)**, merged at 11:20 UTC as `050623fd4`. `Task:` none, as for every identity record.

#601 changed `crates/types/src/fastpay_recovery_types.rs`, which the lane export program is built from. On the pull request the identity job only warns, so the move showed first on main. #631 records the new identity from two hosted builds at `739d8b859`:

- ELF sha256 `1a868c387c0b4755ccaf48324addaedad357b121166688d102f8674498561baf`, verifying key `0x007c8d50c8d6291cd68582bc1aca13be935994bdbeb83fbc3037f35e19b21d30`;
- before: `24e763ead7f5a49e1b014b9093779126a097de82c1a53a01b6db5ba22592f640` / `0x008b482342887e828979bbee9304f78a8a5be025827c903cc0ffe74d42bfb768`.

A prover or a verifier pin built for the earlier identity needs the new one when a network moves to this main. No verifier pins a lane export key in `releases.json` today.

### 4. `pfusdc-bridge` and `bridge-core`: ML-DSA-87 validators in the bridge proofs

`Task: task_33d7eb43694e9894ab6bdc92dbba49d0`. The design is written and checked against main `6c80e2206`, and an independent read of it corrected the plan. No code yet; nothing was built or run for it.

- At `6c80e2206` the bridge proofs accept only ML-DSA-65 committee entries (`crates/pfusdc_proofs/src/lib.rs:509`), the node's witness builder does the same (`crates/node/src/pfusdc_tier4.rs:679`), and the guests are built without `new-devnet-accounts`, so they refuse a root-key genesis (`crates/types/src/core_chain.rs:605-614`) and ML-DSA-87 votes (`crates/ordering_fast/src/consensus_v2.rs:1477-1486`). The lane export proof uses the same finality check. The pfUSDC ingress proof follows Ethereum's sync committee and does not check our validators' votes.
- The proofs take the vote scheme by the node's own rule, from the authenticated genesis and the validator change journal (`crates/node/src/consensus_artifacts_compact.rs:305-360`); ML-DSA-65 networks keep today's public values byte for byte, and a mixed committee is refused as the node refuses it. The ML-DSA-87 verifier is already compiled into the guests, so no new dependency.
- On the root-key profile the proofs must follow three more node rules, now in the plan. The precommit signs `finality_payload_commitment` (the archive payload, the ordered receipts and the FastPay effects; `crates/node/src/consensus_v2_finality.rs:552-564`), which the Uniswap V2 proof does not open today (`crates/pftl_uniswap_proofs/src/v2.rs:60-83`). The vote domain carries the committee epoch, which the roster digest does not, so the first phase stops, with a check, at the first change of the validator set instead of assuming epoch 1. Block 1 signs a parent id derived from the domain, not the literal `genesis` (`consensus_v2_finality.rs:618-620`).
- In order: (A) the node's profile committee rule and payload commitment moved into shared code the guests can link; (B) the four proofs, the three prover tools and the witness builders use it, with the stop at the first validator change, ML-DSA-87 fixtures from a block the node finalised, ML-DSA-65 public values compared byte for byte with the old builds, and refusal tests (a mixed set, a wrong key, a segment across a validator change, a validator change in a V2 interior block); (C) the whole proof measured on the profile, including the checks of each validator's genesis registration (one ML-DSA-87 and two SLH-DSA signatures per validator); (D) the release artifacts, the ReceiptV2 constant and each contract's starting value. A and B get two independent reads. About 8 to 10 working days to merged code for this first phase, which follows the genesis validator set only. Real proofs through the pinned verifier, the V2 receipt exporter (still open in `docs/plans/active/MILESTONE-navcoin-metamask-roundtrip.md:61`) and the deploy come on top.
- The egress, Uniswap V1 and V2 and lane export programs all change, and the contracts take different starting values: `PFTLFinalityVerifierV1` the keccak of the roster digest, `PFTLReceiptFinalityVerifierV2` the keccak of the epoch and that hash, `PFTLReceiptFinalityVerifierV1` none. Yesterday's handoff said the bridge deploy for #586 and #608 can go ahead now; I take that back: the programs built from today's main cannot follow a chain whose validators sign with ML-DSA-87, so I suggest waiting until this work is merged and doing one deploy for #586, #608 and ML-DSA-87 together.

### 5. `execution-and-state`, `wallet` and `validator-service`: Network P0s, performance; The new chain

**[#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)**, open draft at `a9ed0bb35`, not merged. `Task: task_4b14803a9d2242db987c0c16739856f7`.

- I merged main into it (one conflict in `crates/node/src/block_replay_wallet.rs`: main's rollback of unanchored effects on a reordered certificate stays, and the fence rules of the block height are read after it) and repaired the two failing checks: the ledger engine network fixture lacked the new mempool field (`benchmarks/ledger-engine/network-fixture.rs:197`), and three calls in `crates/node/src/execution_actions.rs` moved a pinned proof inventory entry, re-pinned with the reason record `fastpay_compact_recovery_source_refresh`; none is on the Ethereum pfUSDC ingress path. Every check passed on `a9ed0bb35`.
- Two reviews today found no serious fault in the compact form itself. They found places where a chain without the switch-on field did not behave exactly as main, and points in the switch-on path.
- Four places of the first kind are repaired, each with a test that fails before and passes after: the isolated signer keeps 16 inputs unless it is given the genesis (`validator-signer-serve --genesis-file`) and the height is reached; the FastPay RPC v2 decoder keeps 7 votes and 128-byte requester ids before the height; both finality submit paths check the filing form before they unpack a compact filing; the 64 MiB proposal and block reader applies only with the field. Written and tested, not read by a second reader yet, do not install. They are not pushed yet; they go up together with the second set.
- The second set, for the switch-on path, is in work: a proposer leaves out filings of the wrong form at the switch-on height; the compact decoder checks lengths before it allocates and refuses one byte over the limit when it parses; the narrower compact decision stated and tested; every encoder keeps a quorum of votes, so a full certificate always fits; the browser wallet keeps a recovery pending instead of sending the old form after the height; a pruned node takes the checkpoint height for pending effects; cached FastPay state bound to the stored genesis and the durable tip; one height per mempool admission; the anchoring test drives the real block path.
- The change moves the lane export program (`a9ed0bb35` builds key `0x00bdc707…5a5a`), so #604 records its own identity as its last step before the merge.
- The specs [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573) and [#607](https://github.com/postfiatorg/postfiatl1v2/pull/607) now describe the switch-on height and the larger reader as built; both are drafts, for your scoring.

**[#633](https://github.com/postfiatorg/postfiatl1v2/pull/633)**, open draft at `37e5d03a7`. `Task:` none yet. The isolated signer refused any request over 1 MiB before reading it. Block proposals and certificate votes carry the block's full list of FastPay effects, and the socket request carries that message as hex, so it counts twice; on the root-key profile at today's caps one large effect adds about 144 KB, so a block with eight of them goes over the limit (computed). The message limit is now the block storage record limit (16 MiB) and the request limit twice that plus 64 KiB (33,619,968 B), still checked on the length prefix before the body is read; the sending side refuses a request over the limit before it writes. No signing message, format or consensus rule changes. A real socket signer signs a proposal and a certificate vote over 1 MiB; both tests failed on main with "request too large". Written and tested, not read by a second reader yet, do not install. GitHub's checks at 12:29 UTC: 5 passed, 13 still running, none failed.

## Next decision or action

Ours, in order:

1. #630: two second reads of the ML-DSA-87 hello and of the fixes, GitHub's checks on the head, then the merge.
2. #604: the second set of repairs, then one push with both sets and main merged in, second reads of both, its own lane export identity record, checks green, merge.
3. #633: two reads and the merge, before any network sets the switch-on height. After #604, the browser wallet's compact filing in its own pull request, built on the root-key signers now in `crates/wallet_wasm`.
4. #603 rebuilt on top of #630, two reads, merge; then #606.
5. A run with payments on the same six-machine setup; then your step 3, the measurements at 6, 12, 16 and 25 validators under payment load, once #630 and #604 are merged.
6. ML-DSA-87 in the bridge proofs: pull request A, then B, in the place in this list your answer below gives it.
7. After #613: a process test for recovery with a journal present, the certified-block restart case in CI and per-peer send errors kept for diagnosis (from its review); a busy store reported by the FastPay RPC v2 as a condition to retry, not as invalid input (`fastpay_rpc_v2.rs:1133` and `:1163`).

What your side does:

- After #630 is merged, nothing before. Part 1 (links kept open) needs no setting: roll the validators to the new binary; the gain comes when all six run it. Part 2 (ML-DSA-87 hello): first roll all six to that binary with the setting unset, then set `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` on each validator and restart them one at a time, in any order; later `v2-only` on all six closes the old form. No genesis or governance change.
- The lane export identity in block 3, for any prover or verifier pin, when a network moves to this main.
- Hold the bridge deploy for #586 and #608 until ML-DSA-87 in the bridge proofs is merged (block 4).
- After #604 and #633 are merged, a root-key network that should run more than 7 validators needs the switch-on height in its genesis, nodes and wallets built from that code, and isolated signers started with `--genesis-file`.
- The Task Node fixes 7 validators and 16 inputs (`src/features/wallet/l1/lib/fastpay.js:8-11`, `server/l1/fastpay-order.js:26-32` in `postfiatorg/tasknode`); these change when #604 is merged and a network sets its switch-on height.
- After #601 the source fingerprints in `formal/lean/fastpay-v3/lean-check.toml` for `crates/execution/src/owned_transfer_recovery.rs` and `crates/types/src/fastpay_recovery_types.rs` no longer match main. Gate 12 only warns, so nothing fails; the refresh is yours, as the code owner of `formal/lean/`.

Yours to decide:

| What | First asked | What it blocks |
|---|---|---|
| Which commit do the validators of `postfiat-testnet-1` run? | 2026-12-09 | knowing which of today's merges they have, and what a roll to this main brings them |
| Is devnet-2 (`v0.5.0-devnet2`) switched off? If so, I drop the port of #601 to that release branch | 2026-12-09 | the port of #601 |
| After step 1 of the order of work, which first: ML-DSA-87 in the bridge proofs or the next Lean suites? My lean is to finish step 1 (#630, #613, #604, #603, #606) before the Lean suites, because #613 and #604 change code that `keyed-ledger-v1` and the FastPay model cover | 2026-12-09 | the order of the next week |
| Must the new bridge programs still prove older ML-DSA-65 networks, or do those keep their existing releases? | 2026-12-09 | the shape of pull request B |
| Has the validator set of `postfiat-testnet-1` changed since its genesis (a profile validator change or a `Retire`)? The first phase follows the genesis set only | 2026-12-09 | whether the first phase is enough for that network |
| Must the bridges follow a `Retire` switch to SLH-DSA-SHA2-256s votes, and must the guest check the genesis registration proofs again, or is the genesis hash pinned in the contract enough? | 2026-12-09 | the second phase |
| #622 (the ML-DSA-87 message protocol, the wallet's FastPay exports and the x402 quorum fix) has no review on GitHub. Do you want an independent read of it from me? | 2026-12-09 | nothing now; the Task Node deploy builds on it |
| Research as its own kind on the map, or `[[docs]]` entries as in #585? | 2026-12-07, #585 | how later research records, such as #632, are listed |
| With an activation height above 1, one rule for the committee below it everywhere? | 2026-12-07, #547 | nothing while the value is 1 |
| #506: close or re-cut? #403, #406, #409, #468, #398: carry or close? | 2026-12-07 | which we rebuild |

## References

- The handoff this one answers: [#623](https://github.com/postfiatorg/postfiatl1v2/pull/623) with its update [#629](https://github.com/postfiatorg/postfiatl1v2/pull/629), and `docs/status/new-chain-work-state.md` on `superstructure/manifests`, "Order of work" 1.
- Ours today: [#601](https://github.com/postfiatorg/postfiatl1v2/pull/601), [#605](https://github.com/postfiatorg/postfiatl1v2/pull/605), [#613](https://github.com/postfiatorg/postfiatl1v2/pull/613), [#630](https://github.com/postfiatorg/postfiatl1v2/pull/630), [#631](https://github.com/postfiatorg/postfiatl1v2/pull/631), [#632](https://github.com/postfiatorg/postfiatl1v2/pull/632), [#633](https://github.com/postfiatorg/postfiatl1v2/pull/633), [#604](https://github.com/postfiatorg/postfiatl1v2/pull/604); updated: [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573), [#607](https://github.com/postfiatorg/postfiatl1v2/pull/607). Stopped: [#603](https://github.com/postfiatorg/postfiatl1v2/pull/603), [#606](https://github.com/postfiatorg/postfiatl1v2/pull/606).
- Yours named here: [#622](https://github.com/postfiatorg/postfiatl1v2/pull/622), [#628](https://github.com/postfiatorg/postfiatl1v2/pull/628); for context [#586](https://github.com/postfiatorg/postfiatl1v2/pull/586), [#608](https://github.com/postfiatorg/postfiatl1v2/pull/608), [#610](https://github.com/postfiatorg/postfiatl1v2/pull/610).
- Priority pages: The new chain and Network P0s (`big_milestone/pillars/12-network-p0s.md`), on `superstructure/manifests`.
- Yesterday's handoff: [`2026-12-08___dravlic__six_validators_on_six_machines_the_bridge_proofs_merged_and_a_recovery_filing_for_25_validators.md`](2026-12-08___dravlic__six_validators_on_six_machines_the_bridge_proofs_merged_and_a_recovery_filing_for_25_validators.md).

## Not checked

- #630: blocks with payments, more than six validators, other machine sizes, main's default heartbeat of 300 s; a validator crashing and coming back while links are kept; a mixed v1 and v2 network; the separate signer process for the v2 hello (only file mode ran); where the time inside the 5.8 s round goes; the full `transport_` unit suite on the merged head (it passed on the keep-open commit).
- #613: the release cold-start test was not run again after the FastPay change (CI's `release-node` job runs it); the cost of the lease on a FastPay cache hit in the older profile is not measured; production paths outside `lock_and_load_fastpay_state` that take the commit lock and then reach the store.
- #604: the full Orchard and archived-chain replay suites after the merge of main; the wallet JavaScript tests; the strict docs build for #573 and #607. The second set of repairs is not finished, and neither set has had its second read.
- #633: its reads, and its hosted checks beyond the 5 that had passed at 12:29 UTC.
- ML-DSA-87 in the bridge proofs: the cost of a whole proof on the profile; whether the lane export proof needs its own verifier instance on Ethereum; whether `serde_json/arbitrary_precision`, which the feature brings in, changes any older witness parse or genesis hash; whether the profile chain's block headers carry every root the proofs bind; the copies of `PFTLReceiptFinalityVerifierV2.sol` under `ops/`.
- The Lean drift after #601: I compared the two fingerprints with main; I did not run `scripts/check-lean-formal-proofs`.

## On the map

Checked against the live map at 12:31 UTC: 11 of the 29 named items show tied to a part and a task.

- Tied to a part and a task: #604 (`validator-service`, `wallet`, `execution-and-state` and others), #573 (`consensus`), #607 (`fastpay`), the tasks `task_33d7eb43694e9894ab6bdc92dbba49d0` (with `pfusdc-bridge` and `bridge-core` among its parts) and `task_4b14803a9d2242db987c0c16739856f7`; for context #586, #608, #547, #506, #403, #468.
- Tied to a part, no task, because no Task Node task exists for them yet: #630 (`validator-service`, `networking`, `network-p0s`), #632 (`consensus`, `networking`), #601 (`validator-service`, `execution-and-state`, `networking`, `release-and-ops`), #605 (`networking`), #613 (`validator-service`, `execution-and-state`, `networking`), #633 (`validator-service`), #603 and #606; #631 (`bridge-core`): no task exists for recording an identity. Yours and for context: #628 (`formal-proofs`), #622, #623, #585, #610, #406, #409.
- No part and no task: #629 (a handoff) and #398.
- ML-DSA-87 in the bridge proofs has no pull request yet; it shows through its task only.
