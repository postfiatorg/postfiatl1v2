# A "ready for production" gate with an end

Status: a proposal. The founder decides.

## 1. The problem

Every review round of the code finds something new, so reviews could go on forever.
Nothing today says which findings matter for launch, or when a part of the code has been reviewed enough.
Without that, we cannot say when the chain is safe for real value and outside validators.

## 2. What must never happen

I propose that these ten properties define "safe". Everything below is measured against them.

1. No two different blocks are final at the same height.
2. No value appears from nothing: native supply, issued assets and NAVCoin units change only through the rules that create or destroy them, and a NAVCoin vault never issues or pays out more than its backing allows.
3. Every bridge deposit and withdrawal is paid once or refunded once, never both and never twice.
4. A FastPay payment cannot be spent twice, also when the FastPay signing set changes.
5. A validator never signs two conflicting votes, and its signing key never leaves its signer.
6. No single validator can change governance, the validator set or another validator's key on its own.
7. Validators that are down, slow or restarting cannot stop the chain, up to the number the design tolerates (one of six, five of sixteen). Beyond that the chain stops and later resumes without a fork.
8. Every past block replays to the same state on every new release.
9. A healthy validator is never scored offline.
10. Nothing private (keys, seeds) is served by any public or operator command, or written to a log.

## 3. How each property is shown

Three kinds of evidence. A machine proof is a Lean 4 proof under `formal/lean`, checked in CI by `scripts/check-lean-formal-proofs`. A machine check is a test that runs many generated cases, or a full replay. A real-machine test runs on the devnet or on the network of section 6.

| # | Property | Machine proof | Machine check | Test on real machines | Today |
| --- | --- | --- | --- | --- | --- |
| 1 | One final block per height | `consensus-v2`: `bft_commit_agreement` | seeded `consensus-round-monotonicity` target in `crates/fuzz_harness` (not run in CI) | the six devnet validators agree on one state root; no fault test | partly |
| 2 | No value from nothing | `navcoin-vault` (backing and rounding); `PFSH02` value conservation for the shielded pool (not built in CI) | seeded `native-supply-invariants` and `issued-supply-invariants` (not run in CI); `scripts/pfusdc-conservation-identity.py` | none recorded | partly |
| 3 | Bridge paid or refunded, once | `bridge-finality`: `l1_export_refund_mutual_exclusion`, `bft_route_cross_chain_supply_bound`, `solana_no_duplicate_deposit_credit` (the SP1 programs are assumed sound) | seeded `bridge-supply-invariants` (not run in CI) | the Solana USDC bridge runs on the devnet under caps; no live cancel-and-refund run recorded | partly |
| 4 | FastPay never spent twice | `fastpay-v3` (recovery rules; on branch `fix/lean-fastpay-v3-recovery`, not on main) | seeded `fastpay-recovery-committee-window` (not run in CI); cross-committee lock tests (#386, #389) | the FastPay signing set was changed once on the devnet; no double-spend attempt across a change | partly |
| 5 | No conflicting votes; key stays in its signer | `consensus-v2`: `honest_prepare_unique`, `honest_precommit_unique`, `honest_timeout_unique`, for the model's honest validator, not for the signer code | signer process tests `validator_signer_process` and `validator_signer_two_user_units_process` | the six devnet validators still sign from key files, not the separate signer | partly |
| 6 | No governance change by one validator | missing | governance quorum tests (#386); seeded `governance-amendment-invariants` (not run in CI) | amendments signed by all six on the devnet; no test that one alone is refused | partly |
| 7 | Down validators cannot stop the chain | missing (the `consensus-v2` README says liveness is not proved) | `quorum_delivery_six_validator_tests.rs`; `scripts/one-validator-off-local-check` | missing: the fix (#377) is on main but not on the devnet, where one stuck delivery once stopped a proposer | partly |
| 8 | Replay matches on every release | not needed | `scripts/release-replay-check` in the release build re-executes every block from height 1 | runs on the devnet history for each release candidate | exists |
| 9 | Healthy validator never scored offline | missing | fixed shared test vectors read by the node and the Python reader (`scripts/test-validator-uptime-schema.py`); no generated cases | observer code in `ops/validator-uptime-observer`; no recorded test with an observer down or wrong | partly |
| 10 | Nothing private served | not needed | `scripts/public-secret-scan` (committed files); `scripts/test-rpc-method-inventory` (every RPC method has a declared exposure); nothing checks answers or logs for key material | the review of a deployed system's traffic and logs is still open (release gate 14) | partly |

Three things make a proof weaker than it looks today:

- The Lean proofs are about models written by hand from the Rust and Solidity. Nothing links a model to the code. If the code changes, the proof stays green. Each proof row therefore also needs a model-to-code check: the model's executable and the real code run on the same generated inputs in CI and must give the same result.
- `scripts/check-lean-formal-proofs` pins theorem names only (the list in each `lean-check.toml`), not what each theorem says. A theorem can be weakened under the same name and CI stays green. I propose the manifest also pins each listed theorem's statement, so changing a statement needs a reviewed manifest change.
- Some evidence exists but does not run: the seeded harness in `crates/fuzz_harness` has no CI job, `PFSH02` is excluded from the checker, and the FastPay v3 package is not on main.

A row is met when: its proof is on main, passes the checker with pinned statements and has a model-to-code check; its machine check runs in CI on every change it covers; and its real-machine test passed in the run of section 6. I propose a proof is required for rows 1 to 6, where money and safety are at stake. For rows 7 to 10 the machine check and the real-machine test are enough.

## 4. When reviews stop

I propose to split the code into parts that follow the properties: consensus and finality; signer and keys; FastPay; bridges; NAVCoin vault; supply and execution; governance and the validator set; storage and replay; uptime scoring; RPC and operator commands.

- Each review gets one part, at one commit, with the property list, and answers one question: can any property break, or can money be lost or frozen?
- A finding is serious when it breaks a property of section 2 or loses or freezes money.
- A part counts as reviewed when two independent reviews in a row find no serious problem. Independent means two different models, or one model and a person, and neither wrote or fixed that code.
- A serious finding is fixed with a failing test first, and the count for that part goes back to zero.
- Medium and minor findings go to one list, each with an owner. They do not block production.
- Once a part is reviewed, reviews of it stop until its code changes. A change reopens only that part. The other parts stay closed.

## 5. An outside audit of the core

I propose an outside audit by a human security firm, before real value, of four parts: consensus and finality, the validator signer and keys, the bridges (with their SP1 programs), and the NAVCoin vault.

- These are the parts where one bug can finalize a wrong block, create value, or freeze user money for everyone.
- The proofs assume things an outside firm can check: that signatures cannot be forged, that the SP1 programs are sound, and that the models match the code.
- Code that is written and reviewed with the same tools can share the same blind spots. Outside people do not share them.
- No outside audit is recorded in the repository (`docs/security/index.md`), and rows 12 and 13 of `docs/status/release-gate-inventory.md` already ask for one.

It costs money, so it is the founder's decision. If the founder waives it, the gate records the waiver. FastPay recovery is the next part to add if the founder wants a wider scope.

## 6. Time at scale

The release that will launch runs on 16 validators, each on its own machine, spread across providers and regions, for N days (founder's choice). Where possible, some machines are run by outside operators who follow `docs/runbooks/public-operator-runbook.md`. Test traffic runs the whole time: payments, FastPay, NAVCoin and bridge flows.

During the run, each of these tests is done with a state read before and after:

- one validator off; two off; five off (the most that sixteen can lose); six off, where the chain must stop and then resume without a fork;
- restarts, of one validator and of all of them;
- one slow validator;
- the network split into two groups, then joined again;
- a validator away long enough to fall far behind, then catching up.

The run passes when there is no serious incident and `scripts/release-replay-check` matches the run's whole history at the end. A serious incident is a broken property, a stop the design should have survived, or a validator that needed a repair by hand. If a serious problem forces a new release, the count of days starts again.

## 7. The gate

The chain is ready for production when all four hold:

1. every row of section 3 is met;
2. every part in section 4 is closed;
3. the audit of section 5 is done and its serious findings are fixed, or the founder has waived it;
4. the run of section 6 passed.

This gate answers one question: is the code safe. The process gates in `docs/status/release-gate-inventory.md` (signed releases, key custody, operator onboarding, launch authority) still apply and are tracked there.

If a serious problem is found after the gate, only the property it breaks is reopened. It is fixed with a failing test first. That property's row is checked again, the parts of the code the fix touched need two clean reviews again, and the switch-off tests that bear on that property run again on the network. The rest of the gate stays closed.

## What I need from you

- N: how many days the 16-validator run must last.
- The outside audit: yes or no, and whether the four parts above are the right scope.
- The property list: is anything missing, or anything you would drop? Once you agree, the list is fixed and only you change it.
