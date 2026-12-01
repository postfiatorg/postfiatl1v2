# Scaling work

> **Status:** a work order for one engineer or agent doing small, reviewed pull requests. Written 30 November 2026. It covers what is left to get the chain to a state where people who are not us can run validators. The reasons and the founder's decisions are in [Network scaling and expanded testing](11-network-scaling-and-expanded-testing.md). This page is the list of work.

## The goal

The chain works today as six machines the Foundation drives. The goal is a chain that outside operators can join without being able to stop it, split it or take it over, and without being scored unfairly.

The test chain (`postfiat-wan-devnet-2`) is temporary. The real chain is a fresh start. So most of this work is about what the code can do, not about changing the live test chain.

## How to work

These rules come from what went wrong and right on 30 November.

1. **One pull request does one thing.** If it needs a second idea, it is a second pull request.
2. **Every pull request is read by someone who did not write it,** before merge. Every review so far found real faults. Do not merge with an open finding.
3. **Anything that changes what a block may contain, or how a past block is computed, goes behind an activation point.** With the activation unset, the result must be byte-for-byte what `main` gives. Follow the existing pattern (`AssetExecutionCompatibility`, the governance activation heights, or a genesis field for new chains).
4. **Prove the live chain still replays.** Run `scripts/release-replay-check` on a release build against the public snapshot and paste the result in the pull request. It takes about 20 minutes.
5. **State what was not exercised.** Every pull request ends with a plain list.
6. **Use your own build folder.** A shared `CARGO_TARGET_DIR` let one branch's code leak into another's tests. Use one folder per branch and delete it when the branch merges. Disk on the build machine is tight.
7. **Take GitHub's checks as the proof,** not a local run.
8. **Do not touch the live validators, production Task Node, or any key or seed file.** Live steps are listed separately at the end and belong to the operator.
9. **Rebase before the final push.** Several branches edit the same files: `transport_runtime.rs`, `transport_cli.rs`, `core_chain.rs`, `state_commitment.rs`, `lifecycle_queries.rs`, `fastpay_recovery_node.rs`.
10. **No dates and no time estimates** in pull requests or documents. Use STEP 1, 2, 3.

Two checks need a note:

- **`build-lane-export-identity`** fails on `main`. [#380](https://github.com/postfiatorg/postfiatl1v2/pull/380) fixes it and changes the rule to "report on a pull request, enforce at release". Until it merges, that one red check is expected.
- **`lean-models`** now checks every Lean package under `formal/lean/`. A package needs a `lean-check.toml` listing its theorems. Generate it with `scripts/check-lean-formal-proofs --print-theorems formal/lean/<package>`.

## Handover state (1 December 2026, 00:40 UTC)

The agents that started this work on 30 November are stopped. Each item below has one owner from here: whoever is working from this page. Everything they built is pushed to its branch.

Facts newer than the item notes further down. Read these first.

- **#364, the signer, was independently re-reviewed and found clean to merge at commit `3533acbea`.** The branch was later rebuilt on `main` and a new commit added on top (`41e65ec3a`, 588 lines in the signer's guard and FastSwap code). That commit has not been reviewed. Either get that delta read, or merge the reviewed commit and put the new change in its own pull request. The reviewer's open items, none blocking merge, are: a compromised node can bypass the FastSwap reservation rule with made-up effects or cancel votes (verify decision certificates); `validator-signer-lower-marks` can re-open a signed round (make it take the node's export and raise from it); a crafted import can raise the floor without limit; restoring the record from an old backup is not detected for the lane record; move a validator only "at rest"; re-check the poisoned flag after taking the lock; imported new-round targets carry no digest; pruning (issue #384); the certificate-based floor (issue #383).
- **#377, the halt fix: all nine review findings are fixed in the code.** Left before merge: the two-process redb test `catch_up_reads_never_hold_the_store_from_a_second_process_making_blocks` passes even with the original bug put back, so it must be made to fail on the old behaviour (large answers that fill the socket buffers and a reader that stops reading); bring the branch up to date with `main`; rewrite the pull request description. The real-size run (one validator away for more than 2,000 blocks) was in progress and its result is not recorded.
- **New fault, not in any pull request: skipping a dead proposer gets slower as the chain grows.** For any proposal above round 0, and when signing a timeout vote, each voter re-reads and re-checks every stored certificate since the chain began (`crates/node/src/consensus_v2_store.rs:392-433`, and `:498`, `:507`, `:555`). Measured: 0.45 s at block 3, 16 s at 453, 36 s at 1,503, about 40 s at 1,640. The live vote deadline is 20 s and the live chain is past block 2,200, so a skip round on the live chain would time out today. Fix: load only the certificates the current block needs, and never re-check one this node has already checked and stored. This is now item **A0** and comes first in Track A.
- **Governance fixes (B1 to B3):** pushed as work in progress on `scale/governance-bft-quorum` (`3512a62d1`). B1 and B3 are tested. B2's network test does not pass.
- **#371, block clock:** the quiet-chain rule (any of the next f+1 blocks) is pushed (`4330b75d7`). The remaining small items in C1 may be only partly done; check the branch.
- **#380, the red check:** pushed and waiting on its checks. It makes the fingerprint check a warning on pull requests and a failure on `main` and at release.
- **#367:** brought up to date with `main` and given its Lean theorem list; merge when its checks pass.

## What is already merged

| What | Where |
| --- | --- |
| Uptime: two fresh observers that agree are enough; two counted observers must agree on the dates | [#363](https://github.com/postfiatorg/postfiatl1v2/pull/363) |
| Stall alarm, part 1 | [#362](https://github.com/postfiatorg/postfiatl1v2/pull/362) |
| NAVCoin rounding and pause, behind an activation point | [#368](https://github.com/postfiatorg/postfiatl1v2/pull/368) |
| Lean proof checker with an independent re-check of compiled proofs | [#369](https://github.com/postfiatorg/postfiatl1v2/pull/369) |
| Chain creation above ten validators | [#353](https://github.com/postfiatorg/postfiatl1v2/pull/353) |
| Provisional minimum validator machine in the validator guide (`4 processors, 8 GB, 200 GB`) | [postfiatorg.github.io#94](https://github.com/postfiatorg/postfiatorg.github.io/pull/94) |
| Lane export fingerprint recorded for `main`; warning on pull requests, enforced on `main` and at release (E3) | [#380](https://github.com/postfiatorg/postfiatl1v2/pull/380) |
| Consensus v2 timeout QC merge behind activation point, with general Lean proofs (B6) | [#367](https://github.com/postfiatorg/postfiatl1v2/pull/367) |

## The work, in order

Each item says where to start, what is left, and when it is done. Items inside a track are in order. The tracks can run side by side, except where "waits on" says otherwise.

### Track A. The chain survives one validator going down

This is the most important track. Founder decisions 1, 2 and 3.

**A0. Skipping a dead proposer must not slow down as the chain grows.** See the handover state above. Not started. Done when: a skip round at block 3 and at block 3,000 take about the same time, a tampered stored certificate is still caught, and the one-validator-off check passes at a height in the thousands.

**A1. Proposer moves on at quorum; a returning validator pulls what it missed.**
Start: [#377](https://github.com/postfiatorg/postfiatl1v2/pull/377), branch `scale/quorum-delivery`. Built and reviewed. The review found no safety hole. Check the branch head first: some of these may already be fixed.

- The catch-up server holds the store open while it writes a reply. On the live layout the block-making program is a separate process and is locked out. Build the reply, close the store, then write. Add a two-process test on the redb store.
- Catch-up opens a new connection per read, and the live services exit after a fixed number of connections. Reuse one connection.
- The batch loop's crash recovery still waits for every delivery. Use the new quorum gate there.
- A validator exactly one block behind never pulls. No test covers the triggers that start a pull.
- An unreadable quarantine record stops the node proposing for good.
- Retirement renames a job before checking it, and can leave a folder that fails every later round.
- Hitting the outbox limit fails a round after its block is certified. A certified block must never be lost to bookkeeping.
- Write the mixed-version and no-downgrade note.
- Detect "the blocks I need were pruned everywhere" and say so clearly.

Done when: with one of six off, the chain makes blocks in 10 of 10 runs of the [#357](https://github.com/postfiatorg/postfiatl1v2/issues/357) test; a validator away for more than 2,000 blocks, at the real limits and on the redb store, is back in step by itself; two of six off stops safely and resumes.

**A2. Validators make blocks and skip a dead proposer themselves.**
Start: [#374](https://github.com/postfiatorg/postfiatl1v2/pull/374), branch `scale/validator-loop`. Built and reviewed. Safety held. Waits on A1.

- A full block of 1,024 transfers is 11.5 MB and the frame limit is 4 MB. About 372 fit. Cap batches by bytes.
- On a chain without the heartbeat switched on, an idle chain changes rounds forever. That is every existing chain.
- Two transactions with the same sender and sequence, sent to different validators, block admission on some validators until they next propose.
- A commit for the same block at a later round is refused as a conflict, and the delivery job never completes. Treat "same height, same block, same state" as already delivered, and keep the round and proposer out of proof ids.
- Round deadlines do not grow with the round number, and the batch never shrinks after a failure. A slow validator stalls the chain.
- The old one-transaction path and the wallet proxy's own round-skipping still run beside the loop. Refuse them while the loop runs.
- One bad validator can fill disks and queues: certificates are written before they are checked; one shared admission queue; votes for far-future rounds crowd out honest ones.
- Voters do not enforce the heartbeat interval.
- The signer is registered inside each serve pass; the loop signs before and between passes. Register once.
- Test (c) asserts today's stall. It must assert the opposite once A1 is in.

Done when: six validators with no proxy finalise 50 transactions in a handful of blocks; an idle chain makes one heartbeat block per interval and no extra rounds; with one validator off the chain keeps going past five blocks; no two validators hold different blocks at any height.

**A3. The wallet proxy only forwards transactions.** Remove its proposer choice and its round-skipping (`wallet-proxy/rpc-routing.js`). Waits on A2.

**A4. Stall alarm, part 2.** Alert when no block has been made for two heartbeat intervals. Waits on A2.

### Track B. No single validator can take over or stop the chain

Found on 30 November by review. Issue [#382](https://github.com/postfiatorg/postfiatl1v2/issues/382).

**B1. Every governance change needs a quorum of the current validators.**
Start: branch `scale/governance-bft-quorum` (no pull request yet). Built and tested for 31 of 32 kinds of change. Finish, open the pull request, get it read.

Done when: one validator alone can change nothing; the rule is checked by every voter; it is on from block 1 of a new chain.

**B2. The validator list comes from the chain, not from the names the chain started with.**
Start: same branch. Code written; its network test does not pass yet. Do not assume the test is at fault.

Done when, on a local network: one of six is removed and the chain continues; a seventh is admitted, votes and proposes; one is suspended and restored; one changes its key; and every node agrees on the list at every height. Decide whether it needs an activation point by showing the old and new derivations agree for every block already on the live chain, including the block where validator-5 changed its key.

**B3. One record of signed funds across fast payment signing sets.**
Start: same branch. Fixed and tested as a local signing rule. The signer in item D1 needs the same change.

**B4. Fast payment signing set at any size.**
Start: [#365](https://github.com/postfiatorg/postfiatl1v2/pull/365). Reviewed twice; text corrected to match the real chain. Needs its final re-check, then merge. The signing-set install rule in it relies on B1 to be safe.

**B5. A certified fast payment cannot be taken back.**
Start: [#366](https://github.com/postfiatorg/postfiatl1v2/pull/366). The fix is built and reviewed twice. Safe to merge once its text stops overclaiming. Before it is ever switched on:

- A full reveal table still lets the payer cancel a certified payment. Issue [#376](https://github.com/postfiatorg/postfiatl1v2/issues/376).
- A validator rebuilt from the public snapshot gets the publisher's lock table, not its own.
- The separate signer does not know the new cancel statement (see D1).
- The web wallet's cancel sends no statements. Issue [#378](https://github.com/postfiatorg/postfiatl1v2/issues/378).
- After a change of signing set, cancels can be blocked for a long window, or for good.
- A cancel does not fit in one transaction above about 20 members.

**B6. Consensus timeout fix.** Merged in [#367](https://github.com/postfiatorg/postfiatl1v2/pull/367).

### Track C. Uptime is measured fairly

Founder decisions 4, 5, 12, 13, 14 and the quiet-chain rule.

**C1. A time in every block; late votes recorded on chain.**
Start: [#371](https://github.com/postfiatorg/postfiatl1v2/pull/371). Reviewed twice. Left: the quiet-chain rule (a late vote may be carried by any of the next f+1 blocks), ask peers in parallel when fetching a locked block's fields, read the window from the chain in the observer, and seven small items listed on the branch.

Done when: on six validators with one slowed, the slow one scores 100% present with its on-time share shown, and a switched-off one shows absent; the live chain's measure is unchanged.

**C2. Task Node accepts the new measure.** Only needed for a chain with the block clock. The five changes to `server/l1-uptime-feed.js` are listed in #371. Waits on C1.

**C3. Task Node's uptime reader matches the node's.**
Start: [tasknode#487](https://github.com/postfiatorg/tasknode/pull/487). Reviewed. Left:

- Before any deploy, check the live keyset setting against the new stricter rules. A setting with an extra field would stop the worker.
- Run the full structure check on a feed before reading it, as the spec says.
- Refuse numbers written in odd forms (`5.0`, `5e0`).
- A monthly credit that cannot be paid on the day is lost, not delayed. Decide and fix.
- A validator the feed has never named can still bind. Bind it suspended when there is no current row.

**C4. Date agreement refinement.** Treat two first-active dates as equal when both fall on or before the start of the measuring window. Small change in both readers plus Task Node. L1 side merged in [#385](https://github.com/postfiatorg/postfiatl1v2/pull/385); Task Node side open in [tasknode#491](https://github.com/postfiatorg/tasknode/pull/491) (reviewed, CI green, awaiting production merge).

### Track D. A validator's key and machine

Founder decisions 8 and 10.

**D1. The separate signer.**
Start: [#364](https://github.com/postfiatorg/postfiatl1v2/pull/364). Built and reviewed. The consensus parts held. Left:

- A FastSwap re-send skips its checks.
- A fast payment rule is stricter than the protocol and can leave a payment stuck on one validator.
- FastSwap funds are released differently from the node and can get stuck.
- The set-up import can import nothing without saying so, and cannot be run again.
- A missing record file is silently recreated empty.
- The runbook's roll-back-then-move-again path leaves a permanent gap.
- The starting point can leave the moved validator unable to propose its next block.
- One request can push the signer's height out of reach for good.
- The record grows without limit, and every request waits on one lock.

**D2. Release test above ten validators.** In #364. Trigger the release job once to prove it runs.

**D3. The provisional minimum machine in the validator guide:** 4 processors, 8 GB, 200 GB.

### Track E. Chain creation

**E1. The supply is a first-block setting.** Today the code only accepts 1,000 PFT (`GENESIS_NATIVE_SUPPLY_ATOMS` in `crates/types/src/core_chain.rs`). The real chain needs 100 billion.

Done when: a chain created with 100 billion PFT passes the full test suite, and every place that assumes the placeholder is found and fixed (faucet sizes, lane and bridge supply checks, wallet displays). Not started.

**E2. Chain creation writes no spendable key into a validator's folder, and the `faucet` command is not in a release build.** Not started.

**E3. The red check on `main`.** Merged in [#380](https://github.com/postfiatorg/postfiatl1v2/pull/380).

### Track F. Validators reach each other without our private network

Founder decision 9. Parked.

**F1. Encrypted validator link.**
Start: [#370](https://github.com/postfiatorg/postfiatl1v2/pull/370). Two security reviews found the encryption sound. Ten open items on admission and resource limits are written as a comment on the pull request. One blocks merging: in mixed mode, plaintext connections lost their concurrency limit.

It needs an outside cryptographic review before outside validators rely on it. That is the founder's call, not a pull request.

### Track G. Task Node and the NFT move

**G1. The NFT move cannot burn before the new copy can be made.**
Start: [tasknode#489](https://github.com/postfiatorg/tasknode/pull/489). Built, checks green. Needs updating over tasknode#488 (the shut-off, now merged) and an independent read. New moves stay closed until the real chain exists.

**G2. Task Node follows the NAVCoin rounding switch.** Read `navcoin_vault_safety_v1_activation_height` from the chain and round the same way. Must be live before that activation is ever set.

## Not for the pull-request engineer

These are live or physical steps. They belong to the operator.

- Moving the six live validators to the separate signer.
- Resizing the six validators.
- A test network on separate machines in different places, and the runs on it: 6, then 16 validators; finding where the nine seconds per block go; storage growth per block; the switch-off tests.
- The third uptime observer at a third hosting company.
- A signed release.
- Any activation on the live chain.
- The copy of balances and NFTs into the real chain's first block.

## Suggested first three

1. **B6** (#367): one step from merging.
2. **E3** (#380): turns every other pull request's checks green.
3. **D1** (#364): reviewed clean at `3533acbea`; settle the unreviewed commit on top and merge.
4. **A0**, then **A1** (#377): without A0 the live chain cannot skip a dead proposer at its current height.
