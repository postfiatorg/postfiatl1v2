# Review of the approval drafts, payment speed on 25 and the week runner

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-22 UTC

## BLUF

This answers your morning handoff of 22 December with its addendum and the meeting of 21 December. My review of the four approval drafts #866 to #869 is posted. At the switch height every kind of block reaches the same state on every path, also after a restart and from a saved copy, and blocks before the switch replay as today; seven points have a test that fails on the top of the four drafts, and one of them stops the chain at the switch height. Your two speed changes #853 and #854 together bring a normal payment on 25 validators from 6.520 s to 4.449 s, so the 3.0 s target is still missed by 1.449 s. The week runner is built and tested on four local validators.

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Review of #866 to #869 | `consensus`, `execution-and-state`, `fastpay`, `solana-bridge`, `networking`, `validator-service` | posted as four reviews; tests offered, not pushed | you: the seven points; your word on the tests as a pull request |
| 2 | Normal payment on 25 validators with #853 and #854 | `consensus`, `networking`; payment performance | measured; results in [#877](https://github.com/postfiatorg/postfiatl1v2/pull/877), open, one check runs again | me: the round time next |
| 3 | The 25-machine rig against your 14 core functions, and the week runner | `release-and-ops`, `consensus`, `fastpay`, `validator-service`; production readiness | comment on private pull request 18 posted; runner built and tested on four local validators, the week not started | you: when the week starts |
| 4 | Main's checks | `bridge-core`, `release-and-ops` | [#873](https://github.com/postfiatorg/postfiatl1v2/pull/873) merged (`0418f0bea`); [#876](https://github.com/postfiatorg/postfiatl1v2/pull/876) all checks green, not merged yet | me: merge #876, then main is green |
| 5 | The Task Node on the new chain | none | account switched, two tasks, one proof sent | the Task Node's check of the proofs |
| 6 | Your two questions from this morning | `release-and-ops` | no record found on my side, details in the private note | none |

## Current state

Main is at `0418f0bea`. Merged today, ours: #873. Nothing live was touched: `postfiat-testnet-1` was not read or written, the review and the runner ran on local networks and our build server, and the speed run on 25 rented machines (10:26 to 11:59 UTC, deleted and verified, both providers list zero).

### 1. `consensus`, `execution-and-state`, `fastpay`, `solana-bridge`: the review of the approval drafts (Network P0s)

Task: `task_ec2acf60d70fffe6c367a1b7b4a5844f`. Reviews: [#866](https://github.com/postfiatorg/postfiatl1v2/pull/866#pullrequestreview-6459387662), [#867](https://github.com/postfiatorg/postfiatl1v2/pull/867#pullrequestreview-6459386772), [#868](https://github.com/postfiatorg/postfiatl1v2/pull/868#pullrequestreview-6459387301), [#869](https://github.com/postfiatorg/postfiatl1v2/pull/869#pullrequestreview-6459387997), posted 12:00 UTC against the heads `4eadfdd54`, `d73842037`, `153253409`, `83dce0e2f`. You asked for replay, FastPay committee changes and mixed versions.

What holds: the one-time rewrite at the switch height runs once and the same way on all paths that build, vote on, store, replay or checkpoint that block, and it is part of the state fingerprint. Every kind of block at the switch height (empty, payment, shielded, a bridge action inside a decision, an account rule) reaches the same state root on proposal, a voter's rebuild, commit, reopen, full replay and a history checkpoint, also with a second node restarted at H−1 or started from a checkpoint just before H. Finalized, history and keyed checkpoints restored at H−1, H and H+1 match a node that never stopped, and both catch-up modes reach the same tip and root. No FastPay payment signed before H is lost, applied twice or judged differently by two validators. The automatic Solana renewal accepts only the exact renewal, once, inside its window, on its own chain and with the current six seats.

The seven points, each with a test that fails on `83dce0e2f`:

| What happens | Draft |
|---|---|
| A storage start scheduled for exactly the switch height: no validator can build that block | #867 |
| A feature postponed past the switch height switches on at the switch (nine features read the latest decision of their kind) | #867 |
| A FastPay committee that would start exactly at the switch is dropped; without the committee rules v1 no new committee can be installed | #867 |
| A rotation filed after a retirement at or after H loses its record while its committee still signs | #867 |
| A renewal can replace a Solana validator set that a handoff proof already proved for the same epoch | #868 |
| Before the switch, the stricter batch reader refuses a signed batch with one extra field that main accepts | #866 |
| After the recovery build, the v2 session lookup keeps the old vote keys of the two replaced seats; the default v1 greeting is not affected | #869 |

Also in the reviews: one missing test on #868 (the last block of a renewal window; I added it and it passes), four minor points, and the note that the switch-height test settings are per thread while the checkpoint builder runs on its own threads. The tests are ready as patches; the summary on #867 asks whether you want them as a pull request on top of #869. Not done: a six-process run of the recovery build, an SP1 deposit or handoff proof end to end.

### 2. `consensus`, `networking`: the normal payment with #853 and #854 on 25 validators (payment performance)

Task: `task_7ec1bab748dfe7f5c1733ac2d9ccdd06`. Results: [#877](https://github.com/postfiatorg/postfiatl1v2/pull/877) (status page, tracker row, run files). It is open: `rust-supply-chain` is red for the advisory as on main, and one test that failed at random runs again. I merge it when the rest is green. The numbers are also on [#853](https://github.com/postfiatorg/postfiatl1v2/pull/853#issuecomment-7950045821) and [#854](https://github.com/postfiatorg/postfiatl1v2/pull/854#issuecomment-7950046372).

25 rented machines on three continents, one validator each, session copies on, builds from main `85c307b17`, client beside the proxy, one payment at a time. All 125 payments confirmed.

| Version | Payments | Client wait, median | Proposer round | Round end to receipt |
|---|---:|---:|---:|---:|
| Main | 50 | 6.520 s | 3.731 s | 2.313 s |
| With #853 | 25 | 5.450 s | 3.379 s | 1.063 s |
| With #853 and #854 | 50 | 4.449 s | 3.466 s | 0.277 s |

- The 3.0 s target is missed by 1.449 s; 5 of 50 payments with both changes were at or under 3.0 s. Most of what is left is the round itself.
- #853 works: the receipt comes about 0.3 s after the round ends. #854 shortened proposal to certificate from 2.210 s to 1.897 s, but the whole round did not get shorter than with #853 alone (one series of 25).
- All 14,208 session copies went through, zero protocol or recovery errors, all 25 validators agreed at every sampled height.
- Not measured: #854 alone, several payments at once, a far sender, crash recovery with a full queue.

### 3. `release-and-ops`, `consensus`, `fastpay`: the rig against your core functions, and the week runner (production readiness)

Task: none. My answer on your 14 core functions is the comment on private pull request 18. On 25 machines the rig runs normal and fast payments with wrap and unwrap, checks agreement at chosen heights and restarts a validator between series. Five of the 14 run in part; nine need a new driver.

The week runner sends both payment kinds by itself, restarts a validator under traffic, checks that all validators agree and stops traffic on a disagreement. It is built and tested on four local validators only. Its first test gave one finding; that finding is in a private note in the private repository. A second test ran 25 minutes with both payment kinds: all 150 normal and 125 fast payments confirmed, a restarted validator caught up in 14 s, and a simulated disagreement stopped traffic. Nothing was rented for it. The week on 25 machines has not started.

Not proven: the runner on 25 machines, a mixed rate there, the rental timer, deletion by the server's own job, a server reboot, a week.

### 4. `bridge-core`, `release-and-ops`: main's checks

Task: none. Main had three red checks this morning.

- [#873](https://github.com/postfiatorg/postfiatl1v2/pull/873) records the lane export identity again after #856 and #871; merged 11:48 UTC as `0418f0bea`. Main's identity check passes on `0418f0bea`: committed and rebuilt are the same (ELF SHA-256 `ac028ed8…3427`, key `0x008330d8…b639`). The merge installs nothing.
- `python-sdk` failed once on a toolchain download and passes since.
- `rust-supply-chain` fails on main and on every pull request since the advisory RUSTSEC-2026-0707 on `fips204` before 0.5.2 came into the database. [#876](https://github.com/postfiatorg/postfiatl1v2/pull/876) moves the test reference and the shielded prover to 0.5.2: four files, only the version and checksum, both checksums the real crates.io ones. Related tests passed on our build server with 0.5.2 (26 crypto provider, 12 privacy, 16 prover, 47 node). The lane export program does not use this library, so its identity does not move. All checks passed at `2e693594e` (19 passed, 1 skipped). Not merged yet.
- A private note on this advisory is in the private repository.
- Main at `0418f0bea`: `rust-supply-chain` is the one red check, until #876 is merged.

### 5. The Task Node on the new chain

Task: none. As asked in the meeting, my account `donravle` is switched to the new chain (`postfiat-testnet-1`, L1 wallet already linked). Today's two tasks were requested and accepted there, and the proof of the review task is sent. The rewards show once the proofs are checked. The four checks of the older chain's tasks are answered.

### 6. Your two questions

For both questions I found no record on my side. What our records show is in a private note in the private repository.

## Next decision or action

Mine, in order:

1. The week on 25 machines: a rehearsal of one hour on the 25 machines first, then the start.
2. The missing drivers, in the order of my comment on private pull request 18.
3. The review tests as a pull request on top of #869, if you want them.
4. The round time, as the next speed work.
5. The medium points of my review list that are still open and touch none of your drafts (A1, A2, B22, #824-1, #824-2, #835-2).

Questions for you:

1. When the week on 25 machines starts: tonight on today's main, or after the work on the finding in the private note, which is my lean (22 Dec).
2. Do you want the review tests as a pull request on top of your drafts (22 Dec)?
3. Your record of 21 December gives me small bridge tests with real USDC. I can test only the chain side without real money. Can you make the small real transfers (22 Dec)?
4. Can the week run on your Vultr account (21 Dec)?
5. The checklist's four decisions: the date for repairs only, the features at launch, the bridge limit, the days in a row of passing checks (21 Dec).
6. Switch #810's session copies on for the live validators with the next version, after one day on a rented copy (21 Dec). I lean yes.

Still open from before: the submission limit per account and "stored at the proxy" as final (18 Dec); starting with a few validators and the live durable-certificate answer (17 Dec); 300 s for catching up and the 22 runbook points (16 Dec); the map's newest code or a way to load results (14 Dec).

## References

- Answers: your morning handoff of 22 December (private) and the meeting of 21 December.
- Reviews: [#866](https://github.com/postfiatorg/postfiatl1v2/pull/866), [#867](https://github.com/postfiatorg/postfiatl1v2/pull/867), [#868](https://github.com/postfiatorg/postfiatl1v2/pull/868), [#869](https://github.com/postfiatorg/postfiatl1v2/pull/869). Comments: [#853](https://github.com/postfiatorg/postfiatl1v2/pull/853), [#854](https://github.com/postfiatorg/postfiatl1v2/pull/854).
- Merged today: [#873](https://github.com/postfiatorg/postfiatl1v2/pull/873). Open: [#876](https://github.com/postfiatorg/postfiatl1v2/pull/876), [#877](https://github.com/postfiatorg/postfiatl1v2/pull/877).
- [Payment performance tracker](../status/payment-performance-tracker.md).
- Private: `postfiatorg/superstructure-mvp` pull request 18 (core functions) and today's private note.
- Previous handoff: [21 December](2026-12-21___dravlic__launch_checklist_review_points_five_pull_requests_and_session_copies_on_25.md).

## Not checked

- The review: no six-process run of the recovery build; no SP1 proof end to end; the four minor points by reading only.
- #876: the prover's Lean conformance test runs only on GitHub; no compiled code checked for the targets the advisory names.
- #877: one test, `keyed_commit_accepts_a_refused_governance_batch_with_a_direct_effect`, failed at random on a shared runner with "node already initialized"; the pull request changes no code.
- The week runner on 25 machines.
- The live network: not read today.

## On the map

Checked at 13:42 UTC on the map run from its repository, because the older live address does not answer. Your pull requests #866 to #869, #853, #854, #856 and #871 show with their parts. #873, #876 and #877 are from today and are not in the feed yet. Today's two tasks are on the new chain. The local map has no Task Node records, so I could not check them against their parts there.

## End of session

Added at 19:08 UTC, after the meeting and your handoff of this evening.

- [#876](https://github.com/postfiatorg/postfiatl1v2/pull/876) is merged (`0e931cc2b`, 14:13 UTC). All 19 checks passed on main after it, so the three red checks of this morning are closed.
- [#877](https://github.com/postfiatorg/postfiatl1v2/pull/877), the speed results, is merged (`a00789e84`, 15:46 UTC), after I merged main into its branch. All its checks passed, on the branch and on main. Task: `task_7ec1bab748dfe7f5c1733ac2d9ccdd06`, proof sent.
- The tests for the seven review points are [#881](https://github.com/postfiatorg/postfiatl1v2/pull/881), a draft on top of #869. Test code only, 26 tests. The eleven tests of the review fail on `83dce0e2f` as the reviews say. Two of them are marked ignored because they need a second build or a recovery build, and the text of #881 says how to run them. The one with the recovery build I did not run again tonight, its result is from this morning. The other 15 pass and guard what holds. Task: `task_ec2acf60d70fffe6c367a1b7b4a5844f`.
- The week on 25 validators runs on your machines, as your handoff says. I rented nothing for it. My week runner is in the private repository as pull request 37, as it is.
- I corrected one sentence in my private note (private pull request 28).
- Above, "Mine, in order" point 1 and question 1 are overtaken by this. Next from the meeting: drivers for NFTs and the order book in the week runner, the round time measured step by step, and the four points for the stand-up of 23 December.

