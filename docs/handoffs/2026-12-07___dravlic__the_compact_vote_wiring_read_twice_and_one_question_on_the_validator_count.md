# The compact vote wiring read twice, and one question on the validator count

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-07 UTC

## BLUF

Today was the review of the weekend's work that we agreed on Friday. The compact vote wiring ([#547](https://github.com/postfiatorg/postfiatl1v2/pull/547)) was read twice, independently, against the compact vote spec: nothing lets a wrong certificate through, and the findings are on #547. Main's lane export identity is recorded again ([#574](https://github.com/postfiatorg/postfiatl1v2/pull/574)) and `serde_json` is raised past two advisories published today ([#575](https://github.com/postfiatorg/postfiatl1v2/pull/575)); both are merged. The validator set size spec is moved to 25 as decided on Friday ([#573](https://github.com/postfiatorg/postfiatl1v2/pull/573)), and the different validator counts in the code and the specs are now one question, asked on [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568). In the validator signatures (#568), the precommit reference path is read and holds, and the refusal tests offered on #547 are open as [#579](https://github.com/postfiatorg/postfiatl1v2/pull/579). The new ledger storage and the rest of #568 are the first work of tomorrow.

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Review of the compact vote wiring ([#547](https://github.com/postfiatorg/postfiatl1v2/pull/547)) against `docs/specs/consensus-compact-vote-v1.md` | `consensus` (also `networking`); The new chain, compact votes; Network P0s, bloat | read twice, independently; findings posted on #547 | us: the spec update; the refusal tests are #579; you: two questions (below) |
| 2 | The validator set size spec at a cap of 25, with the fast payment committee limit as the open question ([#573](https://github.com/postfiatorg/postfiatl1v2/pull/573)) | `consensus`, `networking`; The new chain; Network P0s, section 4 | open draft against `superstructure/manifests`; not scored, not read by a second reader yet | you: which number rules the validator set; us: score and second read |
| 3 | Main's lane export identity recorded at `1d01597dc` ([#574](https://github.com/postfiatorg/postfiatl1v2/pull/574)) | `bridge-core` (moved by `consensus` and new-chain work) | merged (`fb4e7c788`, 11:24 UTC); every value checked by a second reader; `build-lane-export-identity` green on `fb4e7c788` | nothing |
| 4 | `serde_json` 1.0.154 to 1.0.157 in the root `Cargo.lock`, for two advisories published today ([#575](https://github.com/postfiatorg/postfiatl1v2/pull/575)) | no part (dependency update) | merged (`1333a9184`, 12:43 UTC); all 18 hosted checks passed on the pull request | nothing |
| 5 | Review of the new ledger storage (#540, #554, #565, #572) and the validator signatures (#568) | `execution-and-state`, `validator-service`, `consensus`; The new chain | the ledger storage: not started; #568: the precommit reference path read, it holds, two suggestions posted on #568; the rest not read | us: first work of tomorrow |
| 6 | The refusal tests offered on #547: one table per compact verifier ([#579](https://github.com/postfiatorg/postfiatl1v2/pull/579)) | `consensus`; The new chain, compact votes; Network P0s, bloat | open draft, tests only; not read by a second reader yet | us: second read, then merge |

## Current state

Nothing live was touched today. No test chain was run.

### What was asked since the last handoff, and where each stands

| Ask | Where | Where it stands |
|---|---|---|
| Review the weekend's work | meeting, 4 December | the compact vote wiring (#547): done, two independent reads. The new ledger storage (#540, #554, #565, #572) and the validator signatures (#568): the precommit reference path read, it holds; the rest of #568 and the ledger storage are the first work of tomorrow. The proof program changes of #556, #571, #565 and #568: recorded, not reviewed |
| Independent review of #547 ("Independent review remains outstanding") | #547 | done; posted on #547 |
| Steps 1 and 2 of the slowdown repair on the current chain (#506) | meeting, 4 December | not built by us: step 1 is #540, the keyed form of step 2 is #572, and the current chain gets no further design work; a question below on what to do with #506 |
| The validator set size spec brought in line with 25 | meeting, 4 December | #573, open draft; the counts in code and specs are one question on #568 |
| After Tuesday, a planning session with dates for what must ship by mid-January | meeting, 4 December | a first list for our area is under "Next decision or action" |
| ML-KEM-1024 handshake size and latency on the target transport (`docs/status/signature-sprint-plan.md`, O12) | #511 | not done today; next after the reviews |

### `consensus`: The new chain, compact votes; Network P0s, bloat

**1. Review of the compact vote wiring, [#547](https://github.com/postfiatorg/postfiatl1v2/pull/547)** (merged 6 December as `26e68ab6f`). `Task: task_33d7eb43694e9894ab6bdc92dbba49d0`.

- I read the merged code rule by rule against `docs/specs/consensus-compact-vote-v1.md` (B1 to B18, section 7, and the SBK1 scope lines of #550). Every verifier picks the format from the height of the block it checks and refuses the other, the key and the scheme come from the committee at that height, a registry change at R counts from R+1, all three certificate id vectors of section 4.6 are pinned in tests, and a chain without `compact_vote_activation_height` keeps its bytes. Nothing lets a wrong certificate through, and nothing serious was found.
- What I would change, posted on #547: the refusals before the signature check (wrong kind, wrong committee root or size, fewer than q votes, a scheme tag other than the expected one) have no test at the verifiers; the pfUSDC egress proof (`crates/pfusdc_proofs/src/lib.rs:43`, `:182`) and the Uniswap receipt proofs (`crates/pftl_uniswap_proofs/src/lib.rs:181`, `:242`, `v2.rs:237`) still pass no activation height, so on a chain with compact votes from height 1 they refuse every block (they fail closed); the quorum is written out as `n * 2 / 3 + 1` in three new places next to `bft_quorum_threshold`.
- From the second read: below an activation height above 1, the committee is picked in two ways (`consensus_artifacts_compact.rs:192` and the finality paths against `block_replay_wallet.rs:293`); no case was found where they differ, and with the value 1 it cannot come up. `CertificateVotes` is `deny_unknown_fields` (`certificate_votes.rs:9`), so a stored certificate with an extra field is refused on every chain.
- Checked by two readers, independently, on the merged code and its tests; `rust-ci` passed on every main commit from `26e68ab6f` to `f3eba7dcd`. Not checked: the RPC SDK, the Python readers, the `transport_runtime.rs` changes of #547, and #568's precommit reference check (read afterwards, below). No local build or test run.
- On #547 I offered the table-driven refusal tests before #568 lands. #568 merged at 10:29 UTC, so they came as a follow-up against the merged code: #579 (below). Our spec is behind the code (Part B still says proposed; the fourth block id vector; the SLH tag and the precommit reference of #568); I will bring it in line.

**6. The refusal tests offered on #547, [#579](https://github.com/postfiatorg/postfiatl1v2/pull/579)**, open draft. `Task: task_33d7eb43694e9894ab6bdc92dbba49d0`.

- Tests only, no production code changed: one table-driven test for each of the five verifiers (`verify_consensus_v2_qc`, `verify_consensus_v2_timeout_certificate`, `verify_consensus_v2_proposal`, the block certificate through `verify_external_block_certificate_timed`, and `check_transport_certificate_file`). Each table starts from a certificate that verifies and changes one thing per row. They pass when I run them, and for most rows the guarded check was removed once to see the row fail. Not covered: the profile committees of #568, which build only with the `new-devnet-accounts` feature. Not read by a second reader yet; its hosted checks were still running when I wrote this.

**3. Main's lane export identity, [#574](https://github.com/postfiatorg/postfiatl1v2/pull/574)**, merged as `fb4e7c788` at 11:24 UTC (`bridge-core`). No Task Node task exists for recording an identity; the earlier records #527, #535 and #537 had none either.

- `pft-lane-export-identity` failed on every main commit since #547, because the guest's finality check now takes the compact vote activation height from the genesis. #556, #571 and #565 then moved the identity again through crates the guest links; #565 also points the guest's `Cargo.toml` at the vendored, patched copy `third_party/imbl-sized-chunks`, so that copy is now in the guest's build.
- #574 first recorded the identity at `f3eba7dcd` by the repository's procedure (runs 47777713315 and 47793479497, ELF `25ff1743…`); every value was confirmed by a second reader. #568 merged at 10:29 UTC and moved it once more, so the identity was recorded again at `1d01597dc` (ELF `a4a8e0218ee8…d434`, key `0x0015bf50…ef1f`, runs 47800595647 and 47803252821), and that is the record now on main. The hosted identity job on the pull request's head showed the committed identity equal to the rebuilt one (run 47806781268), and every long suite passed on that head. `build-lane-export-identity` is green on `fb4e7c788`. `verifier_pins` is empty, so this is a refresh, not a rotation.
- The change #547 made to the proof program was read line by line. The changes of #556, #571, #565 and #568 to it were recorded, not reviewed.

**4. `serde_json` past two advisories, [#575](https://github.com/postfiatorg/postfiatl1v2/pull/575)**, merged as `1333a9184` at 12:43 UTC. No part, no task (a dependency update).

- `rust-supply-chain` failed on every new run from about 09:50 UTC: RUSTSEC-2026-0649 and RUSTSEC-2026-0650 were published today for `serde_json` 1.0.154, the version in the root `Cargo.lock`. #575 moves it to 1.0.157, the lowest patched version, in the root `Cargo.lock` only; the checksum equals the registry's. All 18 hosted checks passed, among them `rust-supply-chain` and the identity job (the proof program is unchanged by it). Main's runs on `1333a9184` were still running when I wrote this.
- Left as they are: four tool locks the job does not read still pin 1.0.154 (`tools/pft-binius-shielded-pq/rust-prover`, `tools/pfusdc-sol-capture`, `tools/pfusdc-sol-ingress-host`, `tools/tasknode-validator-binding`), and the guest locks under `programs/` pin 1.0.150 or 1.0.151. I did not touch the guest locks because a guest lock moves that program's identity.

### `consensus` and `networking`: The new chain; Network P0s, section 4 (validator set size)

**2. The validator set size spec at 25, [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573)**, draft against `superstructure/manifests`. `Task: task_4b14803a9d2242db987c0c16739856f7`.

- S2 and C1 now say 25, as decided on Friday. 35 stays in section 4.2 as a measured option for a later raise: on 4 December it ran without a stop, but one transfer took 4.95 s against 4.22 s at 25 at the median. The #492 lines now say it is merged (`ed1ec35fb`). The spec is listed under the consensus part's `[[docs]]`.
- New section 4.3: the fast payment committee must be the whole active set, so its limit is also the validator limit. #568 sets 7 (`FASTPAY_LAUNCH_COMMITTEE_CAP`, `crates/types/src/fastpay_recovery_types.rs:56`, now on main), and `fast-lanes-v1.md` section 6.3 sets 16 at genesis with a supported ceiling of 22. By the spec's own rule S3 that gives 7 or 16, not 25. By the byte table in `fast-lanes-v1.md`, the largest order's certificate at 25 would be 136,748 B, 5,676 B over 131,072 B (arithmetic only). The spec names this as C5 and does not decide it.
- Checked with `scripts/public-doc-links`, `scripts/public-secret-scan` and `scripts/check-superstructure` on the branch. Not scored, no fact-check, no second read yet. Not checked: whether a recovery filing signed by 6 of 8 fits under #568's encoding; any run on ML-DSA-87.

### Review of the weekend's work: what is read and what is not

- The validator signatures (#568), the precommit reference path, read end to end on main: it holds. A block cannot become final on the reference alone, because every place that accepts a profile block also verifies the full precommit certificate against the validators of that height, recomputes its id and requires the same block. Posted on [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568#issuecomment-7482867277): the two verify functions in `crates/node/src/consensus_artifacts.rs` (the branches at `:537` and `:824`) only compare the reference's fields, so I would verify the precommit certificate inside the reference check or rename them; none of the profile refusals has a test; and a smaller point on the block-to-certificate match in the external check (`:223-255`, `:601`). Nothing was built or run for it.
- The new ledger storage (#540, #554, #565, #572) and the rest of #568: not started; the first work of tomorrow.
- The proof program changes of #556, #571, #565 and #568: recorded in #574, not reviewed.
- #492 as merged: of the commits added on top of our last head (`b3951fed2` to `58d4e2cd7`), `a7990789d` makes the end of a pass let admitted requests finish, which is the repair we planned on 4 December. At `58d4e2cd7`, `transport_runtime.rs:1368-1382` waits for admitted work with no time limit of its own; that is the place to read carefully. Not read further.

## Next decision or action

Ours, in order:

1. The review of the new ledger storage (#540, #554, #565, #572) and the rest of the validator signatures (#568), including the proof program changes that were only recorded today.
2. #579 read by a second reader and merged, the profile refusal tests of #568 added next to it, and our compact vote spec brought in line with #547 and #568.
3. The ML-KEM-1024 handshake measured for size and latency on the target transport (sprint plan, O12).

A first list for the planning session after Tuesday, our part (vote bloat, latency and jitter, performance), in the order I propose; the order is yours to change:

1. The compact vote spec matching the code, scored, with the refusal tests in CI.
2. The validator count settled in one spec, with the path from the fast payment limit to 25.
3. The ML-KEM-1024 handshake: size and latency measured on the target transport.
4. Why a round on the root-key profile takes 5,193 ms against 964 ms (the figures in #568): measured on separate machines, the cause named, a fix proposed.
5. The block size on the new chain's formats at 25 validators (ML-DSA-87, the precommit reference), against the block budget.
6. Confirmation time and jitter at 25 validators (median, 95th and 99th percentile, the spread of votes), against the budgets you set.
7. The counted baseline at 6, 16 and 25 validators on separate machines, run with the performance simulator (#521) on the new chain.

I think all seven can be in place before mid-January.

Yours:

| What | First asked | What it blocks |
|---|---|---|
| Which number rules the new chain's validator set for now: 7 (#568, now on main), 16 (`fast-lanes-v1.md`) or 25 (Friday)? My lean: 7 until the compact recovery encoding lands, then 16, with 25 as the target once the fast payment certificate fits it. Asked on #568 | 2026-12-07 | the validator set size spec (#573) and the benchmark sizes |
| #568 gives a local round of 5,193 ms at the median on the new profile against 964 ms, but I could not find the command behind the two figures in the repository. Which test or command produced them? I would like to run exactly that | 2026-12-07 | item 4 of the planning list |
| Is the pfUSDC or the Uniswap bridge needed on the new devnet with compact votes from height 1? If yes, those proofs need the activation height and new guest identities | 2026-12-07 | those two bridges on the new devnet |
| With an activation height above 1, should one rule pick the committee below it everywhere? (on #547) | 2026-12-07 | nothing while the value is 1 |
| #506: re-cut it as the measurement record of the current chain, or close it? Step 1 is #540, the keyed form of step 2 is #572, step 3 is #554 and #565. My lean: close it and keep the document's numbers in the new chain's status page | 2026-12-07 | nothing |
| Our older drafts were written for the current chain: #403 (one key counts once in a quorum), #406 and #409 (catch-up of a returning validator), #468 (attendance votes under the block clock), #398 (a production gate). Which should be carried to the new chain, and which closed? My lean: carry #403, #406 and #409; #468 and #398 only if the block clock and the production gate stay as they are on the new chain | 2026-12-07 | which of them I rebuild on the new chain |
| The budgets for latency and jitter on the Network P0s page, and whether 250 ms at the median is the block target | 2026-12-03 | the pass marks of items 4 to 7 above |

Answered since the last handoff, so dropped from this list: the benchmark's definition and which swap it measures (the performance simulator, #521, runs Network Benchmark v1 with its own senders); the cap of the validator list (25, Friday); state stored by key on the new chain (#554, #565); which certificates a block keeps and quorum-only votes (the SBK1 profile of #550 and the precommit reference of #568); whether the committee covers each validator's scheme (#568 takes the scheme from the committee key, `crates/types/src/validator_profile.rs:313`). Replaced by the new chain, so dropped: the read servers' release, #371's proposer question, #403's switch on the live chain, the three questions of #398 (now inside the drafts question above).

## References

- The handoff this one answers: the meeting of 4 December, and [`2026-12-04___dravlic__the_slowdown_measured_35_validators_without_a_stop_and_the_compact_vote_merged.md`](2026-12-04___dravlic__the_slowdown_measured_35_validators_without_a_stop_and_the_compact_vote_merged.md).
- Comments posted today: the review on [#547](https://github.com/postfiatorg/postfiatl1v2/pull/547#issuecomment-7478682839); the validator count question on [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568#issuecomment-7478255016); the read of the precommit reference path on [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568#issuecomment-7482867277).
- Pull requests: [#492](https://github.com/postfiatorg/postfiatl1v2/pull/492), [#506](https://github.com/postfiatorg/postfiatl1v2/pull/506), [#540](https://github.com/postfiatorg/postfiatl1v2/pull/540), [#547](https://github.com/postfiatorg/postfiatl1v2/pull/547), [#550](https://github.com/postfiatorg/postfiatl1v2/pull/550), [#554](https://github.com/postfiatorg/postfiatl1v2/pull/554), [#556](https://github.com/postfiatorg/postfiatl1v2/pull/556), [#565](https://github.com/postfiatorg/postfiatl1v2/pull/565), [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568), [#571](https://github.com/postfiatorg/postfiatl1v2/pull/571), [#572](https://github.com/postfiatorg/postfiatl1v2/pull/572), [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573), [#574](https://github.com/postfiatorg/postfiatl1v2/pull/574), [#575](https://github.com/postfiatorg/postfiatl1v2/pull/575), [#579](https://github.com/postfiatorg/postfiatl1v2/pull/579).
- Documents: `docs/specs/consensus-compact-vote-v1.md`; `docs/specs/validator-set-size-v1.md` (#573, on `superstructure/manifests`); `docs/specs/fast-lanes-v1.md`; `docs/status/signature-sprint-plan.md`; `programs/pft-lane-export/README.md` (Identity policy).
- Priority pages: The new chain (`docs/status/new-chain-work-state.md`) and Network P0s (`big_milestone/pillars/12-network-p0s.md`), both on `superstructure/manifests`.

## Not checked

- The new ledger storage (#540, #554, #565, #572) and the validator signatures (#568) beyond the precommit reference path: not read.
- The proof program changes of #556, #571, #565 and #568, including the vendored `imbl-sized-chunks` copy in the guest: recorded, not reviewed.
- #547: the RPC SDK, the Python readers, its `transport_runtime.rs` changes, whether a JSON certificate carrying both `votes` and `vote_set` is refused, and the live archive for certificates with extra fields. No local build or test run.
- #568's precommit reference path: which validator list the pfUSDC proof checks the precommit certificate against, and whether a second valid certificate for an already applied block replaces the stored one; nothing was built or run for the read. The 5,193 ms round #568 reports is its own figure, not measured by me.
- #579: its hosted checks; the profile committees of #568, a certificate carrying both `votes` and `vote_set`, and the relay check's commit verification are not covered by its tests.
- #573: not scored; no run on ML-DSA-87.
- #575: the tool and guest locks that still pin older `serde_json` versions.
- #492 as merged: read only to `transport_runtime.rs:1368-1382`.

## On the map

Checked with `bin/superstructure.py check` on this file against the live map at 13:17 UTC: 12 of the 28 named items show tied to a part and a task.

- Tied to a part and a task: #547 (`consensus` among others), #573 (`consensus`), #492, #506, #540, #550, #554, #521, #403, #468, and the tasks `task_33d7eb43694e9894ab6bdc92dbba49d0` (#547) and `task_4b14803a9d2242db987c0c16739856f7` (#573).
- Tied to a part, no task: #574 (`bridge-core`, `network-p0s`) and #575 (`bridge-core`), because no Task Node task exists for recording an identity or raising a dependency; #406 and #409 (ours, without a `Task:` line; one is added if they are carried to the new chain); and pull requests named for context that cite no task: #556, #565, #568, #571, #572, #527, #535, #537.
- No part and no task: #511 and #398 (documents only).
- Not on the map: #579, opened at 13:14 UTC and not in the map's feed yet; it carries `Task: task_33d7eb43694e9894ab6bdc92dbba49d0`. #371, merged on 1 December and older than the feed's last 500 items, named for context only.
