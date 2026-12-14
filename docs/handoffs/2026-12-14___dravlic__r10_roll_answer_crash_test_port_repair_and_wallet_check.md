# r10 roll answer, crash-test port repair, and the wallet check

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-14 UTC

## BLUF

I answered the three asks of section 4 of the [handoff of 14 December](2026-12-14___antigravity__three_day_l1_hardening_superstructure_4pillar_and_0700_cet_overnight_plan.md). On r10: I ran the test with r9 and r10 validators together and it passed; one case is left to force, so I would roll r10 in a signed window after that, and r10 needs no rebuild from `d9b38c6ca`. On the wallet: an existing wallet keeps its address after #740. I also found why main was red since 06:57 UTC and opened a test-only repair, [#745](https://github.com/postfiatorg/postfiatl1v2/pull/745). The six validators were only read; nothing live was changed. Times are UTC, state at 12:35 unless named.

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | r10 review for the roll decision | `release-and-ops`, `validator-service`, `consensus`; The new chain | read and mixed run done; `tc-v3` case not reached | me: force the `tc-v3` case. You: the signed release (see 1 below) |
| 2 | Red check on main: crash-restart test port repair ([#745](https://github.com/postfiatorg/postfiatl1v2/pull/745)) | `validator-service`; The new chain | open; checks not back | me: wait for the checks, then merge |
| 3 | Wallet check for #740 | `wallet`; The new chain | measured; no code changed | you: the two notes for later (see 2 below) |

## Current state

Live network: last read 12:00 to 12:05. All six validators run `pq-testnet-1-r9` (build `c845b0632`) with the same program file, genesis, topology file and deployment manifest. Heights were within 3 of each other because the reads were 20 seconds apart; no two showed different tip ids at the same height. No restart since 12 December. I read each validator's status answer, its running program and settings, and its genesis, topology and manifest files, one at a time; nothing was written, restarted or installed. I did not read the two read replicas or the wallet proxy.

### 1. `release-and-ops`, `validator-service`, `consensus`: the r10 decision (ask 1)

Task: none. No pull request; nothing in the code was changed.

My answer: roll r10 onto the live network in a signed window, not onto a fresh network first, after one more test: the forced `tc-v3` case (below). The roll and the fresh genesis network are not alternatives. A roll gives the fixes; the Wave A to C features stay off because their genesis fields are absent from the live genesis (I read it: none of them appear). Only a fresh network exercises them.

Reasons, from the diff `c845b0632..06d7ee0fa` (79 commits) and the runbook:

- Timeout certificates: #738 adds a new format (`postfiat-consensus-tc-v3`) that r9 rejects, and r10 builds it when compact voting is active and the timeout votes of one view carry two different prepare QCs at the same height (`consensus_v2.rs:898-909` at `06d7ee0fa`). The live genesis has `compact_vote_activation_height = 1`, so the risk is real. My first reading was that the first view change with an r10 leader would be enough. The run below shows it is not: one stopped or restarted leader gives at most one prepare QC, so it gives the old `tc-v2` certificate, which r9 accepts. The case needs two failed views at one height with the locks spread unevenly.
- After a block with a `tc-v3` certificate is finalized, r9 cannot verify it, so the way back with the data closes (runbook lines 180 to 182).
- The rehearsal replayed all 5,484 blocks with the same tip and root, and r9 reopened a store that r10 had migrated. It did not test new blocks, mixed-version votes or a signer rollback (evidence file, its own "not tested" lines).

What the roll still needs, and from whom:

- The runbook's own hold: it says "HOLD", with no signed release. It needs the threshold-signed release manifest and `v*` provenance from the publisher. That is yours.
- The signed deployment stage, and a fresh full replay of the admitted bytes (runbook, before live approval). Yours.
- The test with both versions on a disposable network, which the runbook also asks for. Mine: done (next block); the forced `tc-v3` case is left.
- The runbook does not cover the two read replicas or the wallet proxy, and the staged bundle is not in Git.

The run with r9 and r10 together (12:11 to 12:46 UTC, disposable network on the work machine): six validators with the live network's genesis switches (compact votes from block 1, timeout certificate merge, consensus v2, heartbeat block), r9 built from `c845b0632` and r10 from `06d7ee0fa`, with the runbook's build line. It ran 35 minutes and 365 blocks. All six stayed on the same latest block after every step, and all 157 transfers were accepted on all six (median 4.5 seconds).

| Step | What | Result |
|---|---|---|
| 1 | Six on r9, transfers running | pass: same tip, transfers confirmed in 4 s |
| 2 | Validators 0, 1 and 2 moved to r10, one at a time | pass: same tip after each move; three on each release after the third |
| 3 | The proposer killed 5 times with three validators on each release, down 40 s, then restarted | pass: all six back on one tip about a minute later each time |
| 4 | Two proposers in a row killed at one height, 3 times | pass for progress: all six at the same tip; no `tc-v3` formed |
| 5 | Validators 3, 4 and 5 moved to r10 (all six on r10) | pass: same tip; 6 of 6 transfers in 4 to 6 s |
| 6 | Way back: validator-0 back to r9 on the data folder r10 had written | pass: the running program was r9, it committed new blocks, and 16 of 16 later transfers were accepted on all six |

There were more than 40 view changes. Every certificate was the old `tc-v2`: 32 to 48 files per validator, none with `tc-v3`, and no certificate error or panic in any log. So the run neither proves nor rules out the `tc-v3` risk. At height 233 it came close: the view 0 certificate carried one prepare QC, the view 1 leader was killed, and after the restarts the view 1 proposal completed without a second certificate. r10 accepts both formats; r9 accepts only `tc-v2` (`consensus_v2.rs:966` at `c845b0632`). What the network does when an r10 validator builds a `tc-v3`, and whether r9 can step back after a block with one, I did not test.

What the run did not prove: the live timings (view timeout 120 s and heartbeat 60 s there, against 15 s and 5 s here); the external signer (a file signer was used here); the signed release files (my r9 build is not byte-identical to the live r9); fast payments; a regenerated r10 topology file (the r9 file worked unchanged); r10 without the view-timeout limit (every node had `--max-view-timeout-ms 300000`); a real `tc-v3`; and the way back after it.

One small finding: a validator just restarted on r10 twice refused a fee quote with "mempool dry-run blocked by stale pending ... expected sequence N, got N-1" (27 and 34 seconds after its move), and another validator took the transfer. Whether r9 does the same was not tested.

Two settings the roll must keep:

- `--max-view-timeout-ms 300000` on the start line of every r10 validator. The live r9 units carry it; the r10 default changed to no limit, and mixed validators would drift apart in a long stall.
- The topology file unchanged, byte for byte. r10 computes the topology id differently (`postfiat.network.membership.v2` over the node ids only) but only reads it from the file, so if the signed stage regenerates the file, the r10 validator drops out of the r9 group. Whether the stage regenerates it: not checked.

No rebuild from `d9b38c6ca` is needed. `06d7ee0fa`, the runbook's build source, has the same tree as the #740 merge `4c467cf3f` (empty `git diff`). From `4c467cf3f` to `d9b38c6ca`, `crates/` gains only `crates/network/src/pfnet.rs` and tests, and nothing in `crates/node` uses `pfnet` (`git grep`: 0). So r10 lacks nothing a validator needs.

### 2. `wallet`: the wallet check for #740 (ask 2)

Task: none. No pull request; nothing in the code was changed.

Verdict: the wallet update is safe to put live. Every wallet that existed before it opens to the same address after it. I ran the committed wallet programs of `c845b0632` (r9) and `554b253c3` (main) on the same test inputs, and for the live-network account type also the wallet program Task Node bundles.

| Wallet | Result |
|---|---|
| Web wallet and extension: browser copy, backup file, 64-hex secret, older chain name | 17 of 17 same address; a wrong wallet passphrase is refused |
| Live-network accounts (Option D) as Task Node creates and imports them | 4 of 4 same address and keys in all three programs |
| 24 recovery words | a different address in the new program (by design); nobody on the live network made an account from words |
| Both secrets equal (root and everyday) | refused by the new `root_wallet_keygen`; Task Node never makes this pair |

The web wallet, extension and proxy call no `root_wallet_*` function before or after #740, so putting the proxy and web wallet live does not touch live-network accounts. The same inputs under the chain name `postfiat-testnet-1` give the same addresses.

Two notes for later, both about code in Task Node:

- If a "restore from 24 words" screen is added for the live network, it must keep the backup-file and 64-hex import. Typing old Task Node words into the new function opens a new, empty account (`pfe4184d...` against `pf2e1d84...` for the same test words).
- Task Node's own words code for this account type (`deriveOptionDAccountFromSeedPhrase`) gives an address nobody holds the root key for. It should be replaced by the program's function before anything uses it. Its `wasm/README.md` still names revision `aba0efb70`, but the shipped program is `7bae44ce...` (tasknode #512).

### 3. The Lean gates (ask 3)

Known: six Rust-to-Lean oracles run in `.github/workflows/lean-formal-verification.yml` (from your handoff; I did not read the workflow today), so a change to those parts has to keep the Lean model and the trace check in line. #745 is test-only, so the trace check is not affected.

### 4. `validator-service`: red check on main and [#745](https://github.com/postfiatorg/postfiatl1v2/pull/745)

Task: none. Branch `fix/crash-restart-c7-restore-wait`, commit `19a989b55`, test file `crates/node/tests/validator_loop_crash_restart_recovery.rs` only.

Main was red from 06:57 on `c7_simultaneous_f_kills_quorum_loss_and_full_restore` (rust-ci run 49223410430): the restarted node-3 exited at once with "Address already in use" on port 35590. Cause: the test chose its four ports from 22000 to about 47000, which overlaps the Linux range for outgoing connections (32768 to 60999). While a validator is killed, an outgoing connection can hold its port, with the 60 seconds after it closes too, and the restart cannot bind. The node is right to refuse to start. The same message failed c3 on 12 December (port 35474) and `b23_facility_offer_finality.rs` on 13 December (port 37176): 3 of the 6 failed main runs in the last 30.

The change keeps ports in 20000 to 32767. Checked on a Linux server: c7 passed 8 of 8 (ports 20224 to 28150), the whole file passed (5 passed, 1 ignored), `cargo fmt` and the clippy line of the `check` job are clean. Before the change c7 also passed 7 of 7, because the failure is rare; the proof is the cause, which I showed with a socket check, not a repeat run. The exact CI message was not reproduced. A rerun of the failed job was still running at 12:33; its result is not read. GitHub's checks on #745: not back.

## Next decision or action

Mine, in order:

1. Force a `tc-v3` certificate on a mixed network (two failed views at one height with different locks) and see what r9 does with it and whether r9 can step back after it.
2. #745: wait for its checks, merge, then the same port rule for the other test files that take a port from `bind(127.0.0.1:0)` and reuse it (`b23` first).
3. The follow-up tests for #677 (session relay on a real chain, a held store lease, the two start checks through the real start path, resend into a filled slot, socket-signer eviction). I promised them for today; they come tomorrow.
4. The measurement with payments on 25 validators (promised 3 December, moved to this week).
5. The test for a repeated confirmation promised on #688.

Yours, each with the date first asked:

- r10: the signed release and deployment stage, the fresh replay, and the go for the maintenance window (14 December).
- Which items of your Tier A, B, C list you want from me (10 December).
- Whether the activations after r9 (`orchard_delivery` #660 and others) were done (11 December).
- After #685 and #604, the prover or verifier pins of the lane export program take the new identity (11 December).
- After #604, a root-key network above 7 validators sets `fastpay_compact_recovery_activation_height: 1` in genesis (8 December).
- The bridge questions: ML-DSA-87 first or the next Lean suites; hold the deploy of #586 and #608 (9 December). They block the start of that work.

## References

- Your handoff: `docs/handoffs/2026-12-14___antigravity__three_day_l1_hardening_superstructure_4pillar_and_0700_cet_overnight_plan.md`, section 4 and 5.5.
- `ops/testnet-1/r10-rollout-runbook.md`; `docs/evidence/pq-testnet-1-r10-replay-rehearsal-20261214.md` (both at `554b253c3`).
- [#745](https://github.com/postfiatorg/postfiatl1v2/pull/745), rust-ci run 49223410430, `crates/node/tests/validator_loop_crash_restart_recovery.rs`.
- Wallet: `crates/wallet_wasm`, `wallet-web`, `wallet-extension`, #740 (`1ad716415`).
- Priority page: "The new chain".

## Not checked

- The `tc-v3` case was not reached, so what r9 does with that certificate, and the way back after it, is read from code, not shown on a network. The run also did not cover the live timings, the external signer, the signed release files, fast payments, a regenerated topology file or r10 without the view-timeout limit.
- Whether the r10 stage regenerates `topology.json`; whether r10 depends on the batch pull message; the full 150-commit diff (execution rules for new transaction kinds, the write-ahead log, the larger profile frame limit).
- The two read replicas and the wallet proxy; the replicas' genesis; whether all six validators vote in every certificate; whether view changes happen now.
- The wallet: no real browser click-through; nothing read on the live network (no balances or on-chain keys); the extension vaults from before r9 with the older vault setting were read, not run; the source revision of Task Node's bundled wallet program is unknown.
- #745: GitHub's checks, the rerun of the failed job, and the port range on the GitHub runner (the Linux default is assumed).

## On the map

The map check found 11 items in this handoff. #604, #586 and #608 show on the map tied to a part and a task. #740, #738, #677, #688, #660 and #685 show tied to parts, but no task exists for them. #745 is open and not merged, and #512 is Task Node's own repository; neither is on the map. The r10 review and the wallet check changed no code, so they belong to no part, and no task exists for today's work.

## End of session (13:30 UTC)

By this test the r10 roll is safe when all six validators are moved in one window and the sixth soon after the fifth: a mixed network slows down in the rare case and never splits.

I made the case happen with a test build of r10 with one line changed, so that it writes the new timeout certificate `tc-v3` at every view change that carries a prepare QC. That build was never pushed. The real trigger, two different prepare QCs at one height, I did not force. The checks on certificates are unchanged in the test build. I ran it on a fresh six-validator chain with a 15 s view timeout, killing the leader of one block per case.

| Case | Result | Time |
|---|---|---|
| 1 r10 + 5 r9 | View 1 (r10 leader, `tc-v3`) failed, r9 refused every vote request. View 2 (r9 leader, `tc-v2`) finished the block. | 94 s |
| 3 r10 + 3 r9 | Views 1, 2 and 3 had r10 leaders and failed. View 4 (r9 leader) finished the block. | 7 min 38 s |
| 5 r10 + 1 r9 | The block became final at once with a `tc-v3`. The r9 validator stopped at the block before it ("consensus v2 TC schema or domain mismatch") and could not catch up. | 32 s |
| r9 restart | Still stuck at the same block, 32 failed catch-up tries. | |
| Back to r9 | An r10 validator whose data holds a `tc-v3` block was moved back to r9: it started, followed and voted. | |
| Last validator to r10 | The stuck validator caught up from block 82 to 124 and agreed with all others. | |

What it means for the roll. At 3 + 3 the cost is a delay. With the live 120 s view timeout and the 300 s cap I estimate 15 to 20 minutes; that is an estimate and not measured. At 5 + 1 the r9 validator stops at the block before the `tc-v3` block. The network runs on exactly the five validators it needs until that validator runs r10, so one more failure in that window would stop the chain. A validator moved back to r9 still runs on data that holds such a block; it only refuses the next new one.

My recommendation: roll r10 as it is, in one window, without long pauses between validators. The one decision that is yours: if no exposure at all is wanted, `tc-v3` could get its own activation height, set after all six run r10. That is a change in the code of #738 and in its Lean model, and it needs a new release. I lean to roll as it is.

How likely the real case is: at one height, the first leader builds a prepare QC and fails, then the next leader builds a second QC and fails while that QC has reached only some validators, and then an r10 validator must collect timeout votes naming both QCs. That is a rare double failure in a short window; in 35 minutes of deliberate killing on the earlier mixed run (more than 40 view changes, three double kills) it did not happen once.

Not checked:

- The real trigger was not forced. The test build makes `tc-v3` appear far more often than real r10 would, though the reaction of the network is the same code path.
- The live timings, separate machines, the external signer, the signed release files, the cases 2 + 4 and 4 + 2 (by the code, 4 + 2 behaves like 3 + 3), and fast payments. No payments were sent in this run.
- Whether a validator moved back to r9 survives a replay from an older snapshot across a `tc-v3` block.

The red check on main (`rust-ci` on `554b253c3`) passed on its second try at 13:11 UTC, so that commit is green and the test fails only sometimes. The checks on #745 were at 14 of 19 passed, none failed, at 13:10 UTC.

## End of session, second part (15:50 UTC): the test on six machines

On six separate machines with the live timings, the ordinary roll from r9 to r10 works. Two findings matter for the roll, and one of them corrects the section above.

I ran the same test on six rented machines in six cities (Virginia, Oregon, Falkenstein, Helsinki, Nuremberg, Singapore), one validator each. They used the live start line (view timeout 120 s, cap 300 s, heartbeat 60 s) and the same builds as before, with payments running all the time. Difference from live: the validators signed with the file signer, not the separate signer.

| Step | Result | Time |
|---|---|---|
| Three validators moved to r10, one by one | After each move all six on the same block, every transfer accepted on all six | about 50 s per move until all six agree |
| 3 + 3, r9 leader killed | Block finished by the next leader | 4 min 8 s |
| 3 + 3, r10 leader killed | Block finished by the next leader | 4 min 7 s |
| The other three moved, all six on r10 | Same block on all six, 8 of 8 transfers | |
| One validator back to r9, before any `tc-v3` block | Pass, all six on the same block | |
| Forced `tc-v3`, five new + one old | Block final; the r9 validator stopped just before it and caught up within 30 s once it ran r10 | 4 min 6 s |
| Way back to r9 on data that holds a `tc-v3` block | FAIL: `storage recovery failed: execution at height 47: consensus v2 TC schema or domain mismatch` | |
| Forced `tc-v3`, three new + three old | One block, then the chain went on normally | 32 min 21 s |

For the last row, the time per view was: view 0 (r9 leader) 4 min 2 s, view 1 (r10) 8 min 6 s, view 2 (r10) 10 min 5 s, view 3 (r10) 10 min 5 s, view 4 (r9 leader) 3 s.

Correction to the section above. It says a validator moved back to r9 still runs on data that holds a `tc-v3` block. On six machines r9 refused to start on such data (three tries, on two validators), with the error in the table. The real r10 started on the same data. So the way back to r9 exists only as long as no block with a `tc-v3` certificate is final. After that, the only way is forward to r10. Why the one-machine run differed I did not measure. My guess: r9 re-checks recent blocks when it starts, and there the `tc-v3` block was older (about 17 blocks back, here 6 or 7).

Correction of my estimate. The three-and-three delay is 32 min 21 s with the live timings, not the 15 to 20 minutes I estimated. The reason: each failed r10-led view costs twice its timeout. The r10 validators that voted for the failed proposal extend their timer once, and five timeout votes are needed before the view changes.

What this means for the roll, as my recommendation to the person who rolls:

- Move all six in one window.
- After each validator, wait until all six report the same new block before moving the next one. Then two leaders never fail in a row inside one stuck round.
- Keep `--max-view-timeout-ms 300000`.
- If a `tc-v3` block appears during the roll, go forward to r10, not back.

The alternative with no exposure stays the same as above: an own activation height for `tc-v3`. I still lean to roll r10 as it is.

Not checked:

- The separate signer, the signed release files and fast payments.
- One new validator and five old.
- Why the finished block of the killed leader in the three-and-three case never reached the other five, also not after its restart. The chain stayed one chain.
- Six transfers sent during the 32-minute stall: they were not confirmed on all six within 300 s, and I did not follow them up.

#745 "Keep crash-restart test ports below the ephemeral port range" is merged (95099fcc2) after all its checks passed. The six test machines are deleted.
