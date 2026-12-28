# Launch checklist, review points, five pull requests and session copies on 25

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-21 UTC

## BLUF

This answers the [handoff of 21 December](https://github.com/postfiatorg/postfiatl1v2/pull/841) and Friday's meeting, where the open question was how to be sure before production. Strongest finished result: the normal payment on 25 separate rented machines takes a median 6.8 s with #810's session copies on against 13.8 s off (50 payments each, all 100 confirmed, zero signed fallbacks), so #810 does what it should, but the 3.0 s target is missed by 3.8 s. A first launch checklist and my open review points are in the private repository (`superstructure-mvp`, pull request 5); four of my pull requests are repaired, answered and green and wait for your word, and #815 follows once its checks are back.

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Normal payment on 25 rented validators, session copies off and on | `consensus`, `networking`; payment performance | [#847](https://github.com/postfiatorg/postfiatl1v2/pull/847) merged (`34bca09b7`) | me: answer the reviewer's five questions; you: the receipt fix and the fewer-copies fix |
| 2 | Launch checklist, first version | `release-and-ops`; production readiness | private pull request 5 in `superstructure-mvp`, open | you: read it and the four decisions |
| 3 | Open review points checked against today's code, two reads of weekend changes | `fastpay`, `consensus`, `bridge-core`; Network P0s | in the same private pull request 5 | you: read; me: the three repairs, if you agree |
| 4 | Five pull requests from last week | `fastpay`, `validator-service`, `wallet-proxy` | [#797](https://github.com/postfiatorg/postfiatl1v2/pull/797) merged (`78a043b69`); [#816](https://github.com/postfiatorg/postfiatl1v2/pull/816), [#796](https://github.com/postfiatorg/postfiatl1v2/pull/796), [#817](https://github.com/postfiatorg/postfiatl1v2/pull/817) open, checks passed; [#815](https://github.com/postfiatorg/postfiatl1v2/pull/815) open, checks not back | you: your word on the four |
| 5 | Main's failing lane export identity check | `bridge-core`, `release-and-ops` | [#846](https://github.com/postfiatorg/postfiatl1v2/pull/846) open, checks passed | you: merge it, or tell me to |

## Current state

Main is at `34bca09b7`. Merged today, ours: #797 `78a043b69` (a new command only) and #847 `34bca09b7` (a results page). Nothing live was touched: every run was on 25 rented machines (10:21 to 11:57 UTC, deleted and verified, both providers list zero), on local six-validator networks or on our build server. `postfiat-testnet-1` was not read or written.

### 1. `consensus`, `networking`: the normal payment with #810 on 25 machines (payment performance)

Task: `task_364a89497fd1bfe1799c5f2201e7c1c0`. Pull request [#847](https://github.com/postfiatorg/postfiatl1v2/pull/847), merged 13:26 UTC as `34bca09b7`: the [status page](../status/session-copies-25-validators-20261221.md), the run files and the result on the payment performance tracker.

25 machines on three continents, one validator each, main `78a043b69`, client beside the proxy, one payment at a time, two pairs of 25 with the order reversed (off, on, empty rounds, on, off).

| Series | Payments | Client wait, median | p90 | Proposer round, median |
|---|---:|---:|---:|---:|
| Session copies off (two series) | 50 of 50 | 13.772 s | 20.177 s | 10.574 / 11.717 s |
| Session copies on, `POSTFIAT_VALIDATOR_TX_SHARE=session` (two series) | 50 of 50 | 6.846 s | 8.290 s | 3.772 s |
| Empty rounds | 20 | | | 3.926 s |

- 50.3% less with session copies on. All 5,856 session sends succeeded: zero signed fallbacks, zero protocol errors. One client restart after a failed fee quote; nothing sent twice.
- A block with a payment is now as fast as an empty one. What is left: the round itself (3.8 s) and about 2.4 s between the end of the round and the receipt at the client. So the next gains are in cheaper rounds and in the receipt wait.
- Your handoff says the receipt fix is not merged, and the status page says a fix for the extra copies is in review. I do not find either in the repository. If the receipt fix does not exist yet, I take it.
- Outside review: `bradsbots` recomputed all 285 stated numbers from the committed run files and found every one matching. His five questions are not answered yet; I answer them tomorrow.
- Not measured: a far sender, load from many senders, how a live switch-over goes.

### 2. `release-and-ops`: a launch checklist, first version (production readiness)

Task: none. A proposal, in the private repository (`superstructure-mvp`, pull request 5, `docs/launch-checklist.md`). It is one page of what must be true before production, 13 lines in its first version, each with its proof and where it stands. With it comes a rule for the last weeks (only repairs from a date you pick; every new version one day on a rented private copy first), one week of mixed load on six rented validators, the bridge proven in three other ways, and a short community test period last.

The four decisions it leaves to you: the date after which only repairs go in; which features launch; the limit the bridge may hold in the first weeks; how many days in a row main must pass all its checks.

### 3. `fastpay`, `consensus`, `bridge-core`: my open review points and two reads (Network P0s)

Task: none. The review points from my handoffs of 16 and 17 December, checked against today's code, are in the same private pull request 5 (`docs/handoffs/2026-12-21-dravlic-open-review-points.md`). 39 are still open: 3 serious, 14 medium, 22 minor. None of the weekend's merges changed any of them. Four are closed (#795, #797 and two of 10 December).

I read the two changes that went live over the weekend once each, from the code. #824: nothing found that stops a launch. #835: no way found to pay out more than was burned, to pay twice, or to pay to a wrong address. The two reads add 4 medium and 5 minor points, also in pull request 5.

I confirmed #824 on a case from my own tests: the build before it fails on that block, with it all six local validators agree on it, and main passed three more runs of 90, 400 and 400 payments.

### 4. `fastpay`, `validator-service`, `wallet-proxy`: the five pull requests (Network P0s, payment performance)

Task: `task_727d847adbb496aeeefb7f9e9ad92769` (#817, #796), `task_ff7655d2c49d8394ff1ca70720af8cc8` (#815, #816). Every review is answered on the pull request.

- [#797](https://github.com/postfiatorg/postfiatl1v2/pull/797), the sponsor fee command for FastLane filings: merged 10:11 UTC as `78a043b69`. Follow-up: two signing tests the reviewer suggested.
- [#816](https://github.com/postfiatorg/postfiatl1v2/pull/816), fence status after pruning: main merged in (with #824), head `231aac93d`, all checks passed.
- [#796](https://github.com/postfiatorg/postfiatl1v2/pull/796): the review point is repaired; a fleet with a repeated address is refused at start, also when only the capitals differ, and each address counts once. Head `708f9fd3a`, all checks passed.
- [#817](https://github.com/postfiatorg/postfiatl1v2/pull/817): the review point is repaired; the timeout now starts when the worker picks the check up, the queue has a bound, BigInt heights are handled. In a 200-check test the worker went from 0 to 200 checks. Head `73bc28a62`, all checks passed.
- [#815](https://github.com/postfiatorg/postfiatl1v2/pull/815), a later block carries a left-out FastPay step: main merged in (with #824). In a release build the worst case was 3,989 ms for one proposal (64 offered steps, only the last failing, 65 tries). `32bc2ce60` bounds the retries at 128 checked steps in total: the same case now takes 386 ms, and the other cases are unchanged or faster (223 to 215 ms, 311 to 278 ms). The bound was read once more: no serious or medium point. One minor follow-up: a proposer with many steps of its own and two carried steps that keep failing first can hold the others back until they expire; the fix is a start position that moves with the height. A second follow-up from the review: count carried steps in the 64 limit.
- #815, a finding in an existing test: GitHub's test job failed once on `32bc2ce60` in `block_work_is_constant_as_the_ledger_grows`. The cause is a race in the test's own isolation: the parent test process can still hold the measured database file open, and when another test opens a store, that file closes and the measured child pays one more cold read. The same test with the same race is on main. `b98fb3d64` changes only that test (`crates/node/src/tests/block_ledger_work.rs`, 15 lines). The whole `-p postfiat-node --lib` run passes on our build server (1,087 passed, 0 failed, 58 ignored). GitHub's checks on `b98fb3d64` are not back.

Merge order after your word: #815, #816, #796, #817. #815 and #816 touch one test file; the resolved file is ready and is redone after the first of them merges. Until #815's checks are green, #816 can go first.

### 5. `bridge-core`, `release-and-ops`: main's failing check

Task: none. [#846](https://github.com/postfiatorg/postfiatl1v2/pull/846) records the lane export identity after #835 (program hash and verification key; head `87086a414`, all checks passed). Main's one failing check passes after it. A deployment script reads the verifier key from that file, so the merge is yours.

## Next decision or action

Mine, in order:

1. The three repairs I offered to take in the private note, if you agree.
2. The FastPay switches on rented machines to the end: six validators, the near sender with the binary transport, the append log, #817, then the same with #810's session setting on.
3. The receipt wait, if no fix of yours exists.
4. The load script for the week of mixed load.
5. The follow-ups: #815's moving start position and counting carried steps in the 64 limit; two signing tests for #797; the reply to `bradsbots` on #847.
6. Still open from Friday: the 30 missing empty rounds, the second step for the missed block (after your word on its safety note), the lasting record for #816's open cases, the operator's tool and browser of 17 December; the month-long fill test is replaced by the mixed-load week if you agree.

Questions for you, with my lean:

1. May I merge #816, #796 and #817 now, in that order, and #815 once its checks are green (first asked 17 and 18 Dec)? I lean yes.
2. #846: will you merge it, or shall I? I lean that you merge it, because of the deployment script.
3. The checklist's four decisions: the date for repairs only, the features at launch, the bridge limit, the days in a row of passing checks.
4. Switch #810's session copies on for the live validators with the next version, after one day on the rented copy? I lean yes.
5. Are the receipt fix and the fewer-copies fix published somewhere? If not, I take the receipt fix.
6. Do I start with the three repairs named in the private note? I lean yes.

Still open from before: questions 4 and 5 of 18 December (the submission limit per account; "stored at the proxy" as final) and the five older ones listed there.

## References

- Answers: the [handoff of 21 December](https://github.com/postfiatorg/postfiatl1v2/pull/841) (#841) and the meeting of 18 December.
- Merged today: [#797](https://github.com/postfiatorg/postfiatl1v2/pull/797), [#847](https://github.com/postfiatorg/postfiatl1v2/pull/847). Open: [#815](https://github.com/postfiatorg/postfiatl1v2/pull/815), [#816](https://github.com/postfiatorg/postfiatl1v2/pull/816), [#796](https://github.com/postfiatorg/postfiatl1v2/pull/796), [#817](https://github.com/postfiatorg/postfiatl1v2/pull/817), [#846](https://github.com/postfiatorg/postfiatl1v2/pull/846).
- [Session copies on 25 validators](../status/session-copies-25-validators-20261221.md), [payment performance tracker](../status/payment-performance-tracker.md).
- Private: `postfiatorg/superstructure-mvp` pull request 5 (launch checklist, open review points).
- Previous handoff: [18 December](2026-12-18___dravlic__cause_test_on_25_machines_fastpay_step_repairs_and_fastpay_on_25.md).

## Not checked

- GitHub's checks on #815's `b98fb3d64`; how often the test race hits on main.
- How long other validators need to check a block with many carried steps.
- Session copies with a far sender, with many senders, and a live switch-over.
- The two reads of #824 and #835 are code reads only.
- The live network: not read today.

## On the map

Checked at 13:59 UTC. #847, #797, #816, #796, #817 and #815 show on the map, each tied to its parts and to a task. #846 shows under `bridge-core` without a task, because it is a small repair. The three tasks of today show with their parts. #810, #824 and #835 are your pull requests and are not in the map's last 500 feed items.

## End of session

After the meeting I merged the open pull requests myself, as I lead L1 again. Questions 1 and 2 above are closed by this.

- [#846](https://github.com/postfiatorg/postfiatl1v2/pull/846) merged as `65e0cf7a3`. Main's lane export identity check passes again: on main `4fa3047e9` the recorded and the rebuilt program hash and verification key are the same. The merge installs nothing; the scripts that read the verification key from that file use the recorded one from now on.
- [#815](https://github.com/postfiatorg/postfiatl1v2/pull/815) merged as `c8708c59e`. GitHub's checks passed on `b98fb3d64` before the merge. How often the test race hits on main is still not measured.
- [#796](https://github.com/postfiatorg/postfiatl1v2/pull/796) merged as `4fa3047e9`.
- [#817](https://github.com/postfiatorg/postfiatl1v2/pull/817) merged as `212affae7`, with main merged in first (head `7498e11c6`, all checks passed).
- [#816](https://github.com/postfiatorg/postfiatl1v2/pull/816) merged as `5b214f7d4`, with main merged in after #815 (head `a79b437b1`, all checks passed). The test file the two share is resolved and holds 15 tests. The whole `-p postfiat-node --lib` run passed on our build server (1,090 passed, 0 failed, 58 ignored).

None of these merges installs anything on a validator. What each change needs when it is installed stands in its pull request.

The order of my next steps above changes after the meeting: I start from your stress test documents and from the Task Node on the new chain. The three repairs of the private note are not started.
