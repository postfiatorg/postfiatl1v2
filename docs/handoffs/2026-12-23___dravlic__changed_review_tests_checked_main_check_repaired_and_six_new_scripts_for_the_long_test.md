# Changed review tests checked, main's check repaired and six new scripts for the long test

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-23 UTC

## BLUF

This answers your handoff of 23 December, both versions. The three test fixtures you adjusted in #885 each still catch their fault, and on main 24 of our 26 review tests pass and 2 are ignored. Main's red identity check is repaired by [#887](https://github.com/postfiatorg/postfiatl1v2/pull/887), merged at 11:39:54 UTC as `ba4ad64f9`. The script for the long test now has six new scripts for more kinds of transactions, each tried on four local validators.

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | The three adjusted fixtures in #885 | `validator-service`, `solana-bridge` | checked; reply posted on #885 | you: the question on the 25th pass and the two small proposals |
| 2 | Main's check `build-lane-export-identity` | `bridge-core`, `pfusdc-bridge`, `solana-bridge` | [#887](https://github.com/postfiatorg/postfiatl1v2/pull/887) merged (`ba4ad64f9`); main's checks all 19 green | none |
| 3 | Six new scripts for the long test | `nft`, `dex`, `release-and-ops` | private pull requests, open | you: take them into the long test |
| 4 | The Task Node checks of 22 December | none | both answered; both tasks rewarded | none |
| 5 | Your note of this morning | none | answered in the private pull request | none |

## Current state

Main is at `ba4ad64f9`. Nothing live was touched today: `postfiat-testnet-1` was not read or written, and every run was on local validators on our build server.

### 1. `validator-service`, `solana-bridge`: the three adjusted fixtures of #885 (Network P0s, the validator policy switch)

Task: belongs to `task_ec2acf60d70fffe6c367a1b7b4a5844f`. Reply: [#885](https://github.com/postfiatorg/postfiatl1v2/pull/885#issuecomment-7989468982).

With your three repairs taken out of a local copy of main `f9cf85959` (the committee start rule at the switch, `check_parent`, the check that a renewal agrees with the proven client), `switch_leaves_fastpay_a_committee_or_a_way_to_install_one`, `renewal_must_not_replace_the_client_proven_for_its_epoch` and `renewal_votes_cover_one_window_one_route_epoch_and_their_own_context` fail again, and `signed_renewal_at_last_height_and_offline_recovery_after_expiry` passes as the guard it is. So the adjustments are right. On main our 26 tests give 24 passed and 2 ignored, none failed: `policy_upgrade_cross_version_governance` needs two builds and `policy_upgrade_recovered_sessions_match_the_next_signer` needs a recovery build. With this, all seven review points have passing tests on main, except the recovery-build case of the session point and the two-build case of the batch reader point.

Two small proposals in the reply, neither blocking: a named constant for the 8,192-block renewal term in `policy/renewal.rs` and its test, and one line in the "Automatic Solana renewal" part of `docs/runbooks/OPERATOR.md` to wait for the handoff proof of the new epoch before running `route-renewer`.

Not checked: each of the two renewal checks taken out alone; the two ignored tests.

### 2. `bridge-core`, `pfusdc-bridge`, `solana-bridge`: main's red check

Task: none. `build-lane-export-identity` failed on main since #883 (`804fdb674`) and again after #885 (`f9cf85959`): the recorded identity was out of date, as in #873. [#887](https://github.com/postfiatorg/postfiatl1v2/pull/887) records it again from two runs of GitHub's job, 51266871247 and 51304456300 (four identical builds, one key): ELF SHA-256 `ac028ed8…3427` becomes `c4101db5…c044`, verifying key `0x00609aa2…0ea1`. Five files, as in #873. `scripts/test-proof-public-input-inventory` and the strict docs build passed. Its checks: 18 passed and 1 skipped (`official-mainnet-fork`), the identity check among the passed. Merged by your side at 11:39:54 UTC as `ba4ad64f9`, after you compared the program with the artifact of run 51304456300. The merge installs nothing. Main's checks after it: all 19 green (read 13:30 UTC).

### 3. `nft`, `dex`, `release-and-ops`: more kinds of transactions in the long test (production readiness)

Task: none. Six new scripts, as private pull requests in the private repository. Each was tried for 10 to 15 minutes on four local validators at `f9cf85959`, beside normal and fast payments, with each result read on three validators:

- NFT mint and gift, order placement and cancellation: in 15 minutes 15 mints, 15 gifts, 15 orders placed, 15 canceled, 60 normal and 60 fast payments, all confirmed. One normal payment failed to get a fee quote before the window; cause not found.
- Orders filled in full and in part: 20 placed, 10 filled in full, 10 in part, 10 canceled, all confirmed.
- Escrow finished and canceled: 20 created, 10 finished, 10 canceled after their block limit; 20 controls (an early cancel, a second finish) refused as they must be.
- The NFT sale: 10 mints, 10 sell offers, 10 acceptances, all confirmed, each seller credited once. It needs the chain's keyed NFT state switched on; on the local chain a governance decision at set-up did that. Whether `postfiat-testnet-1` has it on is not checked.
- Tokens with trust lines: issuance, transfers and redemption, 70 token transactions and 60 set-up transactions, all confirmed.

All six together on one chain did not give a clean ten minutes: the escrow script's own control sets its limit too close, so with the other scripts running the chain passes that height first and the control stops the run. That is a fault of our script; the fix is to set the limit further ahead.

The script itself limits the payment rate today: with one fast payment a second offered on four local validators it confirmed 79 in three minutes, 76 of them in under one second, because each payment waits for its own checks before the next one is sent. Sending faster needs a change in how the script sends.

Not tested: your controller, 25 validators, a long run.

### 4. The Task Node

Task: none. The checks of both proofs of 22 December are answered: `task_ec2acf60d70fffe6c367a1b7b4a5844f` (event `task_evt_9fa0b1fb-df3b-4a60-b8e7-e361271d340c`) and `task_7ec1bab748dfe7f5c1733ac2d9ccdd06` (event `task_evt_9b2df0b8-0c13-409d-93da-3b9dabbae49b`). The answer for the review task corrects a count of its first proof: that run had 15 tests, 11 passed and 4 failed. Both tasks are now checked and rewarded.

### 5. Your note of this morning

What you asked me to look at in the private pull request (your note of this morning, the hour of the 25-validator test, and the machines of the old network) is answered there, with tests as patches.

## Next decision or action

Mine, in order:

1. The work in the private pull request goes on there.
2. The escrow script's limit further ahead, then all six scripts together again; a faster way of sending payments in the script; then the next kinds of transactions for the long test as they are unblocked.
3. The round time measured step by step on 25 validators, which waits for the next build.
4. The two ignored tests with their special builds.

Only you can do, each with the date first asked:

1. On #885: was the 25th pass the two-build run, and do you want the two small proposals (23 Dec)?
2. The private pull requests: the private note and the scripts for the long test (22 and 23 Dec).
3. The checklist's four decisions: the date for repairs only, the features at launch, the bridge limit, the days in a row of passing checks (21 Dec).
4. #810's session copies on for the live validators with the next version, after one day on a rented copy (21 Dec). I lean yes.

Still open from before: the submission limit per account and "stored at the proxy" as final (18 Dec); starting with a few validators and the live durable-certificate answer (17 Dec); 300 s for catching up and the 22 runbook points (16 Dec); the map's newest code or a way to load results (14 Dec).

The stand-up of 23 December comes after this handoff. What it settles goes into an "End of session" part of this file.

## References

- Answers: your handoff of 23 December (private), both versions.
- Reply: [#885](https://github.com/postfiatorg/postfiatl1v2/pull/885#issuecomment-7989468982). Merged: [#887](https://github.com/postfiatorg/postfiatl1v2/pull/887).
- Private: `postfiatorg/superstructure-mvp`, the private pull requests named above.
- Previous handoff: [22 December](2026-12-22___dravlic__review_of_the_approval_drafts_payment_speed_on_25_and_the_week_runner.md).

## Not checked

- The two ignored review tests; each renewal check taken out alone.
- The new scripts on your controller, on 25 validators and over a long run; all six together for a clean ten minutes.
- Whether `postfiat-testnet-1` has the keyed NFT state on.
- The live network: not read today.

## On the map

Checked at 13:31 UTC against the map's code at `3f2aeb1`. #887 shows as merged under `bridge-core`, `pfusdc-bridge` and `solana-bridge`, without a task id, as it has none. #885 shows as merged with its parts. The two tasks of 22 December cannot be checked on my copy of the map, which holds no Task Node data; in the Task Node both show as rewarded. The private pull requests are in a repository that my copy of the map does not read.

## End of session

Added at 15:35 UTC on 23 December, after the stand-up.

- The escrow script's control is corrected: its limit is further ahead and it reads the height again before the early cancel. After that all six scripts ran together for ten minutes on four local validators at `f9cf85959`: 210 transactions confirmed and none failed, and all 40 normal payments confirmed. The fast payments stopped early in that run with a signing failure whose cause I have not found yet. That is my first follow-up.
- An example of a status page for the 25-validator test is a private pull request.
- From the stand-up: the next run of the 25-validator test carries mixed traffic with these scripts, the status page is built on your side starting from the example, and the next call is on Monday 28 December.
- Still open with you: the question on #885 about the 25th pass and the two small proposals there.
- Main is at `b203876a2` and all 19 checks are green (read 15:34 UTC).

