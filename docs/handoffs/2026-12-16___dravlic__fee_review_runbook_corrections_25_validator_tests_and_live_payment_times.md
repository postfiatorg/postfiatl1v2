# Fee review, runbook corrections, 25-validator tests and live payment times

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-16 UTC

## BLUF

I timed 74 real payments on the live test network, the whole way a user's payment travels: all arrived, but a normal payment takes 15.8 s and a fast payment 5.9 s, and I found both causes (the wallet proxy's agreement check for the fast payment, repaired today in #783; for the normal payment, the hand-over to the next proposer). I reviewed #775 and the reset runbook: the 34 fee constants and 16 example prices match the code, ten places in seven groups did not charge what the specification says (repairs in #780 and #781, open for your word), and the runbook as written does not start a network: four corrections are in #785. On 25 machines in seven places on three continents, the two gates nobody had tested ran: 24 validators became 25 under payments in 61 s, and a validator 46 blocks behind caught up and voted at the 300 s limit; 17 of 25 finalize and 16 do not. The signature library advisory is repaired and merged (#779). This answers section 4 of the [handoff of 16 December](2026-12-16___antigravity__fee_schedule_v1_calibrated_merged_tasknode_cutover_and_r12_launch_review.md) and the actions of the meeting of 15 December (numbers per feature, real transactions, the two validator tests before the reset).

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Signature library advisory (RUSTSEC-2026-0682) and the lane export identity | `signatures`; Network P0s | [#779](https://github.com/postfiatorg/postfiatl1v2/pull/779) merged (`96acde6c4`), 20 of 20 checks passed | nothing more; it reaches validators with r12 |
| 2 | Review of #775 and the repairs | `execution-and-state`, `fastpay`, `fastswap`, `mempool-and-ordering`; The new chain | [#780](https://github.com/postfiatorg/postfiatl1v2/pull/780) open, checks passed on `5677cb5d2`; [#781](https://github.com/postfiatorg/postfiatl1v2/pull/781) open, checks passed on `4d7f2cc8c` | you: your word on both, and the two questions in them (section 3.4; the prepaid key change) |
| 3 | Review of the reset runbook and the four corrections | `release-and-ops`; The new chain | [#785](https://github.com/postfiatorg/postfiatl1v2/pull/785) open, not merged | you: your word on #785. Me: the matching change in the generator of the service files |
| 4 | Rehearsal on 25 machines: start, round times, leader loss, 24 to 25, catch-up, 17 of 25, payments | `consensus`, `validator-service`, `networking`; Network P0s | measured; machines deleted | me: catch-up and leader loss once more with production timers; 1,000 fast payments and a long run under load |
| 5 | Real payments per feature on the live network and why they are slow | `fastpay`, `execution-and-state`; Live System Spec & Benchmark Coverage | [#782](https://github.com/postfiatorg/postfiatl1v2/pull/782) merged (`b3460da87`); [#784](https://github.com/postfiatorg/postfiatl1v2/pull/784) open into `superstructure/manifests` | me: measure #783 with 50 fast payments; propose the repair of the normal payment's routing |
| 6 | The missing replica row of the live reader (outside repair, issue #770) | `networking` | [#771](https://github.com/postfiatorg/postfiatl1v2/pull/771) merged | nothing more |

## Current state

Live network: I did not read the validators' versions today; the network's state of record is [Current State](../status/chain-state-current.md). What I touched live was ordinary use only: 74 payments of test coins between two test wallets of mine on `postfiat-testnet-1`, through the Task Node's payment route, 08:45 to 10:01 UTC, and 5 PFT of starter coins requested once for the first wallet at 07:43 UTC. With those payments I read the six validators' round records once with the live reader (read only). No fault test, no load test, nothing installed, restarted or changed on a validator. Main after today's merges: #779 (`96acde6c4`), #771, #782 (`b3460da87`), and your #783 (`41f08fd8a`). None of it is deployed; it reaches the validators with r12.

### 1. `signatures`: the advisory in the signature library (Network P0s)

Task: `task_7a71e8b09262c3efc6223252742949cd`. Pull request: [#779](https://github.com/postfiatorg/postfiatl1v2/pull/779), merged 10:06 UTC as `96acde6c4`.

[RUSTSEC-2026-0682](https://rustsec.org/advisories/RUSTSEC-2026-0682.html) (published 15 December) affects `fips204` 0.4.6, the ML-DSA library: one calculation in the inverse transform could overflow. Main was red for it (`product-security-ci`) and for the stored lane export identity, which #775 moved. The node carries two copies: the crates.io one (for `privacy_binius`) and our changed copy in `third_party/fips204` (for `crypto_provider`). #779 pins the crates.io requirements to 0.5.1 and brings the [upstream fix](https://github.com/integritychain/fips204/commit/b8fe6709a2ddd0e45890a3990c066c73d03cbe68) into the local fork (`third_party/fips204/src/ntt.rs`), keeping the guest optimizations. It also refreshes the lane export program: [run 49752516628](https://github.com/postfiatorg/postfiatl1v2/actions/runs/49752516628) and [run 49752521919](https://github.com/postfiatorg/postfiatl1v2/actions/runs/49752521919) each built `22456cbc5` twice from clean trees; all four builds gave the same binary and verifying key.

How it was checked: for ML-DSA-65 and ML-DSA-87, 96 seeded key pairs and signatures matched byte for byte between the published versions and the fork, before and after the patch, acceleration off and on; each side accepted the other's 192 signatures and rejected the same 1,440 invalid cases. 340 node tests, the known-answer tests, Binius, the prover tests, the Lean source hashes and the proof input inventory passed; `cargo deny` failed on the base and passes on the branch. All 20 GitHub checks passed on `4e6d4e198`. Not checked: every possible input (no key and signature that trigger the old overflow are known); the accelerated path in the compatibility test; upstream's signing-side fix and private-key range check are not in our fork (follow-up). For the release: a validator with the fix and one without could decide differently on a crafted input, so all validators get it in the same release; a network started fresh from one release has that by itself.

### 2. `execution-and-state`, `fastpay`, `fastswap`, `mempool-and-ordering`: the review of #775 (The new chain)

Task: `task_90edb07ab1eea55b9a0337c6999589d2`. Pull requests: [#780](https://github.com/postfiatorg/postfiatl1v2/pull/780) and [#781](https://github.com/postfiatorg/postfiatl1v2/pull/781), both open for your word, all checks passed.

What I reviewed: `2449b304b..a30673768` (#775), tested on main `511975478`, in four parts:

- execution, types and Cobalt in the diff (`crates/execution/src`, `crates/types/src/core_chain.rs`, `crates/consensus_cobalt`), with the node callers for context;
- the node's proposal, vote, FastPay, FastSwap and mempool paths (`crates/node/src/fastpay_recovery_node.rs`, `fastswap_service.rs`, `mempool_proposals.rs`, `lifecycle_queries.rs`, `execution_actions.rs`, `block_replay_wallet.rs`);
- private and proof-heavy operations (`crates/node/src/fee_schedule_v1.rs`, `orchard_state_application.rs`, `private_action_admission.rs`, `crates/privacy_orchard`);
- the specification `docs/specs/fee-schedule-v1.md`, the Lean model and the reset runbook `ops/testnet-1/r12-fee-v1-reset-runbook.md` (section 3 below).

The answers to the review's questions:

| Question | Answer |
|---|---|
| Does every kind of operation pay the right fee? | The prices are right: all 34 constants of the specification (`docs/specs/fee-schedule-v1.md:200-249`) and its 16 example prices match `crates/types/src/core_chain.rs:317-350` and the Lean types; 77 rounding pairs, all 15 paying families at maximum length and the overflow terms were tested. In ten places in seven groups the code did not charge what the specification says; the repairs are #780 and #781 (tables below). Three certificate kinds have no price (question below). |
| Can an operation get in unpaid? | In the places of the tables, yes before the repairs; with them, no case I found. Checked and right: a bad signature or a repeat takes no money; a signed invalid proof is charged once (40,000) and consumes its sequence; a valid proof at the minimum is charged 35,059; the relayer's signed preimage covers chain ID, payer, sequence, fee and every byte of the action, under its own ML-DSA context; replay needs `sequence + 1`; admission checks fee, pending payer and sequence, nullifiers and the total pending fee before any cryptography. Section 3.4: Redeem, AnchorCheckpoint and Control pass without a v1 price (`crates/execution/src/fastlane_primary.rs:225-227,337,379,418-419`); refusing them would leave a FastLane deposit with no way out, so I changed nothing there. |
| Can the proposer and the validators disagree about a block? | No, not because of #775: voters rebuild the proposal with the same reconstruction (`block_finality.rs:4893-4911`), and certified and historical blocks use the same limited executor when the schedule is active (`block_replay_wallet.rs:4355-4384`, `execution_actions.rs:1234-1247`); no new threaded iteration. What I did find is a proposer refusing its own batch when root and ordinary SP1 proofs together exceed four (the proposal is retried smaller; no split): repaired in #781 ("Block selection"). |
| Is an old chain replayed unchanged with the schedule off? | Yes in every case I ran: at height 10 with v1 scheduled for 11, 35 of 35 cases (15 transfers, 15 PaymentV2, three reserve updates, two swaps including refusals) gave the same input, receipt and ledger digests as on `2449b304b`; the same 35 of 35 after the repairs. By reading: the new genesis field is skipped when absent (`crates/types/src/core_chain.rs:470-472`), so the r11 genesis hash is unchanged, and every new rule sits behind `fee_schedule_v1::active`. Not done: a replay of a real r11 data folder; I have no copy of its data. |
| Does the runbook set every switch 25 validators need? | The six switches it names all exist and do what it says; compact recovery at 1 raises the limit from 7 to 25 validators and from 16 to 64 inputs; there is no further roster-size switch. But it misses `ordered_history_v2_activation_height` and `heartbeat_block_activation_height`, the signer's link key and the proposing service, and its wipe instruction removes the way back (section 3; corrected in #785). |

The repairs, in the form of the two pull requests. Each place has a test that failed before and passes now.

#780, "Align four fee checks with fee-schedule-v1" (`execution-and-state`, `fastpay`):

| Place | Rule in [fee-schedule-v1](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/fee-schedule-v1.md) | Before | After |
| --- | --- | --- | --- |
| NAV reserve updates | §4.5, stages 3–6 | The price and some ledger checks ran after proof verification. | Check the price, submission window and ledger conditions first. A failed check costs nothing. A signed invalid proof still costs the declared fee once. |
| Issued payments | §§1, 4.2 | The first balance charge depended on the asset permission setting. | Both payment formats add 10 atoms for a new balance and zero for an existing one. |
| FastLane deposits | §4.2, item 3 | A root signature counted as 128 atoms even with everyday approval. | Price the full signed deposit. The signature charge is 129 atoms with everyday approval and 128 without it. |
| Orders | §§1, 4.2 | The estimate counted orders that matching would skip and used the sequence-based ID for every order. | Use the same eligibility rules, matching limits and offer ID as execution. Add 10 atoms when a new order stays on the book. |

#781 (`fastpay`, `fastswap`, `mempool-and-ordering`):

| Place | Before | After |
|---|---|---|
| FastSwap preview and prepare | Signed intent and vote count | Signed intent and room for both quorum certificates. Confirmation signs a quorum-sized lock. |
| FastPay transfer and unwrap | Order fee check | Also check the full quorum certificate before voting. |
| FastPay default quote | Fixed allowance per output | Include each recipient key and room for the signatures. |
| Block selection | Proof count started in the ordinary pass | Root and ordinary transactions share one proof limit. |
| Prepaid key change | The quote included the credit | Quote, admission and execution apply the same one-time credit. |
| Everyday payment quote | Size before adding signing details | Include the account epoch and chain hash for transfers with and without a memo. |

Three more points on the private-payment paths and two on older FastPay paths I gave to you directly; they are not in this public file.

How it was checked: #780: 377 types, 482 execution, 288 node and 10 FastPay tests; 100 of 100 source digests; the five Rust and Lean comparisons. #781: 352 node and 11 profile tests; the fee and account rules against their Lean models; a FastPay payment with 17 of 25 signatures and eight outputs. No signed message, stored record or wire format changes. The two touch the same two functions in `entrypoints.rs` and `account_trace.rs` on different lines and the same pin line in two Lean manifests: whichever merges second needs main merged in and the pin recomputed; I will do that. Not checked: Lean was not run (no Lake here); the full Orchard and workspace suites; an end-to-end run with real AssetOrchard proofs; FastPay unwrap was read, not run. The schedule is active on no network yet, so these repairs need no activation height of their own before the reset.

### 3. `release-and-ops`: the reset runbook (The new chain)

Task: `task_90edb07ab1eea55b9a0337c6999589d2`. Pull request: [#785](https://github.com/postfiatorg/postfiatl1v2/pull/785) (`6e6e2c05a`), open for your word, not merged.

On two fresh setups of 25 on today's code on one server, with only the runbook's settings, `rpc-serve`, `transport-validator-serve` and `transport-validator-node` all refused to open a fresh store; with `ordered_history_v2_activation_height` and `heartbeat_block_activation_height` at 1 they started. The 25 rented machines (section 4) started with all four corrections and all 25 agreed. #785 writes the four into `ops/testnet-1/r12-fee-v1-reset-runbook.md`: the two genesis settings at 1 with the `jq` check; `transport-validator-node` with the six timers in each staged unit and at start; `--link-key-file` for each signer with the one-time set-up of its record; and the rule to keep all six validator stores, their signer records and both replica stores untouched until the new network is approved. Still open in #785: the generator of the service files (`crates/node/src/batch_snapshot.rs:3080,3173-3197`) needs the matching change. Not tested: the separate signing service (my runs used a file signer).

The full review of the runbook and the specification against the code. Reading key: S = `docs/specs/fee-schedule-v1.md`, R = `ops/testnet-1/r12-fee-v1-reset-runbook.md`, H = the handoff of 16 December; N and X = `crates/node/src` and `crates/execution/src`; C = `crates/types/src/core_chain.rs`; BS = N/`batch_snapshot.rs`. Lines at `511975478`.

| Grade | Difference | File:line | What to change |
|---|---|---|---|
| SERIOUS | Fresh stores from the stated defaults cannot start the signed services. | R:46–81,245–260, N/lifecycle_queries.rs:955–1019, N/main_parts/runtime_helpers.rs:166–214 | Reproduced offline on all three entry points. Ordered history defaults to None. Set it to 1 before registration. (#785) |
| SERIOUS | The stock staged service does not propose blocks, and empty rounds are off. | R:92–96,115,137–140,257–265, BS:2991–3042,3080 | `transport-validator-serve` is a listener with timeout 900000. Sign `transport-validator-node` with R's timers and `heartbeat_block_activation_height=1`. (#785) |
| SERIOUS | Following the handoff's wipe instruction would destroy the rollback source. | H:83, R:190–196,225–228,329–337 | Restoring the original six requires intact signing records, full history and both replicas. A signed checkpoint is not enough. (#785) |
| SERIOUS | Fresh profile signers lack a required link key and first-use state. | R:232–260, BS:3181–3197, N/validator_signer.rs:1106,2064,2351 | The unit passes no `--link-key-file` and never initializes its guard. Registration refuses missing link keys. (#785) |
| MEDIUM | The requested proof mixes cannot all be produced. | R:142–159, N/consensus_artifacts.rs:2229–44,2522–41, N/orchard_policy_actions.rs:793–798 | Active PQ must be isolated. Root genesis disables native deposits. Settle the execution and funding paths before T-15, or change the gate. |
| MEDIUM | The permitted relayer cannot be funded by a normal root transfer. | N/fee_schedule_v1.rs:338–366, X/recipient_format.rs:121–136 | A 20-byte legacy address is required, root transfers require 32. R:149–153 needs an approved funded relayer path. |
| MINOR | The generic constructor cannot produce the promised 25 profile by itself. | S:593, C:800–814,838,1014–17 | Compact recovery is unset and invalid without root. R:46–81 correctly requires an explicit override. |
| MINOR | The standalone Lean trace accepts incomplete evidence. | Conformance.lean:40–54 | Blank lines succeed and lines are checked independently. The Rust test protects its own 16 rows. |
| MINOR | Fee-only edits can miss the Lean workflow. | S:684, lean-formal-verification.yml:15–104,207–239,303 | Neither the spec nor either `fee_schedule_v1.rs` is in the path filter. |
| MINOR | Repointing validator addresses leaves a separate read route untouched. | R:275–279, wallet-proxy/rpc-routing.js:1647–84,1702–12 | `RPC_READ_REPLICAS` overrides eligible reads. Clear it during the freeze, replace and verify both before reopening. |
| MINOR | The r10 admission snippet fails as copied. | R:22–33,92, r10-rollout-runbook.md:55–82 | E already exists, RID is overwritten with r10, STAGE is needed before the staged comparison. |
| MINOR | The restore test writes local integrity material into the evidence folder. | R:25,213–220, BS:4189–98,4447ff | Import creates a per-store key in each working directory. Keep both outside E. |
| MINOR | Old task routing assumes two writable histories. | R:314–315,184–189,329–330 | No old writer is left after replacement. Settle or hold every old obligation first. |
| MINOR | The Lean argument for skipping early counters does not hold in one case. | S:498, Schedule.lean:135–166 | A bad-signature swap can displace a later private primary only in Lean. Correct the argument and model skips. |
| MINOR | The p95 ratios use rounded inputs, and the 25-host history is incomplete. | S:110–132,584, processor-time-20261215.jsonl | The raw SP1 ratio is 1504.67 against 1506.49 published. Earlier empty rounds on 25 existed (3.115 / 4.757 s, handoff of 15 December). |
| MINOR | The promised worker schedule has no implementation in the cited apply paths. | S:541–556,642–643, X/solana_bridge.rs:280 | Verification is inline. No four-worker fallback or cache matrix found. |
| MINOR | The live reader can report success to the shell despite failed targets. | R:131–135, benchmarks/live-network/run:205–230,390–425 | Check numeric metrics, null results and missing records, especially replica rows. |
| MINOR | Gates 7–9 have no complete runnable procedure. | R:117–119,142–160, docs/specs/network-benchmark-v1.md:233–257 | Admission assembly and empty-round reads exist. Profile submission, workload and per-host collectors are missing. |

Eight further minor points of this review are differences between the specification and the fee or admission code; they go to you with the points above and are not in this file.

The reset checks in the runbook's order, with the smallest change for each:

1. R:3–18 keep HOLD: replacement of `postfiat-testnet-1`, new genesis hash, announced outage. Remove the preference for the old live fleet in 8–11, the parallel backup and readers in 188–189 and the reroute to the untouched six in 329–330 as optional paths; make "for a replacement" mandatory at 184. All-new hosts still require stopping all six. Isolation for rehearsal, two archives and separate namespaces stay necessary.
2. R:22–45 create E once, keep distinct RID, TAG and REV. Verify the release bundle and an identical rebuild first, stage an offline copy before the r10 STAGE comparison, then bind the final deployment separately. Keep `admission.json`, `provenance.txt`, `build-info.json`. Never reuse the r10 fleet or rolling logic. R:104,114 need live authorization for gate 4 despite the handoff's offline wording. Use the exact admitted binary for all qualification.
3. R:46–81 all six fields exist (C:407–475,518,707–744,800–814,901–930,1014–1043). Compact recovery on root at 1 alone raises 7/16 to 25/64 (`crates/types/src/fastpay_recovery_types.rs:57–87,122–163`). No further roster-size switch.
4. Protocol 1, count 25, replicated state 0, consensus 1, root, independent governance, nonce and 25 sorted signed bindings must agree before signing (`crates/types/src/validator_profile.rs:327,447–500`). `Genesis::for_new_chain` leaves compact recovery off as H:77 says; S:593 must name a root-profile builder because C:1014 forbids compact on generic non-root. The example `crates/node/examples/validator_profile_network.rs:82–106,120–145` defaults to six without compact. Rebuild the descriptor before collecting proofs; the `jq` count alone cannot verify them.
5. C:825,857 leave `ordered_history_v2_activation_height` and `heartbeat_block_activation_height` unset. Require both at 1 in genesis and in the `jq` check, before registration (N/lifecycle_queries.rs:955–1019, N/main_parts/runtime_helpers.rs:166–214). Choose `governance_bft_quorum_v1_activation_height` explicitly for committee and registry votes (C:836); it is separate from block quorum.
6. R:66–91,242–254 topology and init flags, profile path, digest and status fields agree with the code. Host order is numeric, port bases add 2i and i, emitted IDs are lexical. Use the lowercase 96-hex protocol hash, separate SHA-256 files and an independently trusted public faucet. Recheck all three checksums per host. The status check alone omits the state root.
7. R:92–97,245–265 `deployment-manifest-verify` and all options and file names exist. Pin `deployment.public.json` independently. Verify service files, schema, environment, the verification record and every installed override too.
8. Before signing, fix BS:3173–3197: the unit omits `--link-key-file`, and without it start returns `validator_signer_link_key_missing`. Initialize the fresh guard once under signer ownership with `--initialize-state`, `--chain-id`, `--genesis-hash` and the final role files, away from routine start (N/validator_signer_guard.rs:530–570); never use that flag on an old store or leave it in a unit. BS:3080 generates `transport-validator-serve --timeout-ms 900000`, which only answers requests; stage `transport-validator-node` with signer and topology and `--timeout-ms 90000 --heartbeat-ms 60000 --view-timeout-ms 120000 --max-view-timeout-ms 300000 --poll-ms 250 --round-timeout-ms 60000`. Add both session variables of R:95–96 to the signed environment (BS:3387–3402). Check the actual command after restart.
9. R:99–124 keep the thresholds of the gate list of 15 December. Add refusal at 16, 64/65 inputs, peer-source evidence and 6→7→8 even for a fresh roster. Clear 1–7 before 8–9. `docs/specs/network-benchmark-v1.md:147–159` needs a separate driver, ten locations and three continents.
10. R:126–135 every flag works in `benchmarks/live-network/run`. Validate an inventory of exactly 25 distinct validators and 2 replicas, full commit, UTC start and complete logs. Exit 0 can come with missed targets. A 60 s heartbeat cannot deliver 100 timed empty rounds in 20 minutes: extend the window or use the 5 s run.
11. R:173–196 block external submissions first, drain and match up or explicitly hold liabilities, then stop every retry, grant, payout, bridge and proxy path, including both reader services, followers, timers and restart policies. Recheck the final offline header on all six, preserve signer high-water marks separately. Save binaries, full blocks, databases, configuration, outboxes and both replica stores off host with verified checksums. No wipe (H:83).
12. R:198–223 all snapshot, checkpoint and `verify-blocks` commands and options exist. Export from a disposable full copy only. Check the actual old genesis first. Keep the publisher's private file off hosts. Copy unsigned, sign offline, use two absent scratch stores outside E.
13. R:219–228 `.verified` alone misses a wrong chain or height. Compare chain_id, genesis_hash, protocol_version, checkpoint_height, checkpoint_block_hash and checkpoint_state_root on both reports (N/node_types_snapshot_deployment.rs:53–68); on each full copy require verified, block_count equal to the frozen height, exact tip hash and state root, history base 0. A suffix replay or the archived 7007 is not enough.
14. R:232–265 use fresh parent mounts and absent child data, exclude symlinks. Protect all old paths and the signer environment files; provision the new signer and allowed peer separately. Start in three fleet-wide stages with readiness barriers. Capture matching headers at 1 and 11. Bootstrap the governed FastPay policy and committee for the new hash (N/governance.rs:660–740); next-epoch preparation alone is not enough.
15. R:267–274 RPC binds locally: provide approved private access. `rpc-catch-up` needs `--data-dir`, `--source-host`, `--source-rpc-port`, a distinct `--work-dir`, `--max-blocks`, `--timeout-ms`; only `rpc-catch-up-certified-delta` takes the three `--expected-*` flags. Require `rpc-replica-audit` status passed, `rpc-serve --rpc-profile private-replica --max-replica-lag-blocks 0`, `replica_ready` and the exact header and hash.
16. R:275–292 private-action admission is off by default: check which approved endpoint offers the route before private load. Clear or replace `RPC_READ_REPLICAS` too. Fence old read paths and caches before writes. `ops/sol-live/RUNBOOK-LIVE.md` assumes mainnet and six signers: do not copy those steps.
17. R:293–316 the wallet, server and Task Node settings cannot be checked from this repository. Match `CHAIN_ID`, `GENESIS_HASH` and the FastPay limits 25/17/64 between wallet and server. Keep `TASKNODE_FASTPAY_PAYOUTS_ENABLED` off until controlled tests. Settle or suspend old tasks first.
18. R:317–342 move the point of no return before the first user or external effect (a grant, a NAV submission, a reward or a bridge movement). Capture `rollout.json`, `validator-N-after.json`, one hour of observation and approval before opening. Fence all 25 before any old signer resumes. Keep the original hosts available.

### 4. `consensus`, `validator-service`, `networking`: 25 validators on 25 machines (Network P0s)

Task: `task_9d091d5e0181a35ffb3f7d5a5831b9e9`. No pull request; nothing in the code changed.

Set-up: 25 rented test machines in seven places on three continents: New York (4), Virginia (5), Oregon (1), London (3), Nuremberg (5) and two data centres in Singapore (3 and 4); one validator per machine. Program: `postfiat-node` built from main `511975478` (with #775), release build. Genesis: a fresh 25-member root profile from `crates/node/examples/validator_profile_network.rs` with the count raised to 25 and `fastpay_compact_recovery_activation_height = Some(1)`, checked by the runbook's `jq` (protocol 1, count 25, replicated state 0, consensus 1, the six switches, 25 distinct validator IDs), and with `ordered_history_v2_activation_height`, `heartbeat_block_activation_height` and `ledger_engine_activation_height` at 1. Each validator: `postfiat-node init --genesis-file genesis.json --data-dir data --node-id validator-N`, a topology from `postfiat-node topology --genesis-file … --hosts … --base-port …`, then

```
postfiat-node transport-validator-node --unsafe-devnet-file-signer --data-dir data \
  --topology topology.json --key-file data/validator_keys.json --vote-dir data/transport_votes \
  --timeout-ms 90000 --heartbeat-ms <H> --view-timeout-ms 120000 --max-view-timeout-ms 300000 \
  --poll-ms 250 --round-timeout-ms 60000
```

with `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` and `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session`. Timers: production is the line above with `--heartbeat-ms 60000`; the "rounds" profile changes only the heartbeat to 5000. File signers. Payments: `benchmarks/feature-payments/run` (#782) against one wallet proxy over a direct connection, no Task Node in front.

| Gate | Measured | Limit | Result |
|---|---|---|---|
| 25 validators start from one fresh setup and agree | 25 of 25 within a minute (08:53 UTC); the same block ID and state root at every sampled height | none | pass |
| Round time, 5 s heartbeat | 120 rounds: median 3,194.5 ms, p90 4,917.1, p99 7,109.4, longest 8,906 | median 3,000, p90 3,500 | fail (as on 10 December: 3,115 / 4,757) |
| Round time, production timers | 19 rounds: median 2,955 ms, p90 5,522, longest 8,290 | as above, at least 100 rounds | too few rounds for a result |
| The proposer switched off, production timers | next final block after 231.7 s (validator-4, New York) and 278.2 s (validator-9, Singapore) | 300 s | pass, close |
| A validator joins a running network: 24 become 25 | admission decided in block 4; block 5 the last under the old list (17 of 24 signatures accepted, 16 refused); block 6 the first under the new list, signed by all 25 (17 of 25 accepted, 16 refused); 60.6 s from handing in the signed change to block 6 seen on all 25, including the copy of the data and the start; blocks 7 to 16 match on all 25; the newcomer proposed block 17. 69 of 69 payments arrived once, longest wait 49.4 s | none | pass, with manual steps |
| The same on one server: 6 become 7, then 8 | both newcomers voted on their first block; needed votes 5 of 6, 5 of 7, 6 of 8; 52 of 52 payments arrived once, longest 6.04 s | none | pass, with manual steps |
| A validator that fell behind catches up (5 s heartbeat, other timers production) | validator-8 (Singapore) 46 blocks behind; first missing block from a peer after 63.2 s; level after about 155 s by its own log (262 s by the check of all 25); first vote in a final block (block 60) after 299.35 s by one reader and 314.10 s by the other | 300 s | at the limit, not a clear pass |
| The same on one server | 68 blocks behind; level after 40.6 s, voting after 53.7 s | 300 s | pass |
| 17 of 25 are enough, 16 are not | eight off in six places: blocks 66, 67, 68 final with exactly the 17 others (26.8, 28.4, 26.5 s apart); nine off: no block for 126 s; after the restart block 69 after 213 s and all 25 agreed at block 70 | 17 votes | pass |
| Payments, production timers | normal payment 50 of 50, median 14.79 s, p90 17.64; into FastPay 10 of 10, 10.41 s; fast payment 50 of 50, median 2.42 s (1.67 to signature 17 of 25 after the quote, 1.0 apply), p90 2.96, slowest 9.27 s (8.03 s before the proxy's first signing request); out of FastPay 10 of 10, 2.39 s | none | measured; all 25 agreed at block 138 |

Why both recovery checks end near five minutes: the validators wait on purpose before they give up on a missing one, and on a quiet network blocks are rare, so a returning validator waits for its first chance to vote. The catch-up check in the main rehearsal did not run (validator-24 was off for 15 minutes but the chain made only 14 blocks, and the check needs more than 32); the result above is a separate run with the 5 s heartbeat, and its first timed try failed on a fault of the test script.

What an operator still cannot do when adding a validator: a running network cannot take in the request by itself (I sent a prepared change to the proposer and directed every block); the newcomer needs the updated list of connections and a checked copy of the data before it starts; the candidate's proofs and council approvals came from one test generator. Building the way to hand in an admission on a running network is my estimate of one to three days.

Not measured on the 25: 1,000 fast payments from 20 senders; a long run under load; leader loss and catch-up both with full production timers and more than one try; the separate signing service.

### 5. `fastpay`, `execution-and-state`: real payments per feature on the live network (Live System Spec & Benchmark Coverage)

Task: `task_41751535fdb5779d897a0fec94d6bf52`. Pull requests: [#782](https://github.com/postfiatorg/postfiatl1v2/pull/782), merged (`b3460da87`): the script `benchmarks/feature-payments/`, today's result files under `benchmarks/feature-payments/results/2026-12-16/` and the page [`docs/status/feature-payments-20261216.md`](../status/feature-payments-20261216.md); [#784](https://github.com/postfiatorg/postfiatl1v2/pull/784), open into `superstructure/manifests`, gives `benchmarks/feature-payments` to `fastpay` and `execution-and-state`.

The live series: r11, six validators, two test wallets of mine, through the Task Node's route, one payment after the other. Times in seconds, from submission to the receipt (normal, into FastPay) or to five signed confirmations (fast payment, out).

| Step | Live: 6 validators, through the Task Node | 25 validators on 25 machines, direct | 6 validators on one server, direct |
| --- | --- | --- | --- |
| Normal payment | 15.8 median, p90 17.9 (25 of 25) | 14.8 (50 of 50) | 0.72 |
| Into FastPay | 6.7 (5 of 5) | 10.4 (10 of 10) | 0.77 |
| Fast payment | 5.9 median, p90 21.7, longest 178.8 (25 of 25) | 2.4 (50 of 50) | 0.34 |
| Out of FastPay | 7.1 (5 of 5) | 2.4 (10 of 10) | 0.37 |

Why the fast payment is slow: five fast payments with a timer on every call. The six signing requests leave within 1.3 ms; the fifth signature is back after 3.0 to 3.5 s (once 8.5 s), and inside that the wallet proxy's own agreement check (`convergence_wait_ms`) takes 1.25 to 2.0 s (once 7.0 s); the apply call takes 2.36 to 2.59 s; totals 5.4 to 5.9 s (once 10.8 s). On the 25 machines over three continents the whole fast payment takes 2.4 s, so about 3.5 s of the live 5.9 s are the route and the proxy's check. Your #783 (`41f08fd8a`) repairs the proxy side: the agreement check is done ahead of time and shared, connections are opened beforehand, a slow validator no longer holds up the next apply, with a release gate of p50 at most 500 ms and p95 at most 1,000 ms for 50 fast payments through the proxy. I have not measured #783 yet. Before it, our 25 machines needed 2.4 s, of which about 1.5 s to collect 17 signatures from three continents, so whether 500 ms is reachable with 25 validators has to be measured.

Why the normal payment is slow: I matched 30 live normal payments to their blocks in the six validators' round records (read only). The validators agree on a block with a payment in about 2 s (median 2.09 s; empty rounds in the same window 2.26 s; all 39 blocks with content decided at the first try). In 21 of 30 the payment first reached a validator that was not the proposer, and about 10 s (median 10.19) passed until the proposer had it; when it reached the proposer first, 5.0 to 8.9 s at the client. The wallet proxy sends to the next proposer only while its knowledge of the chain's height is younger than 15 s; after that it rotates: of 19 payments more than 15 s after the last answer, 18 went elsewhere; all 5 sooner went to the proposer. The same code is on main, and the 25 machines with a direct route showed it too (14.8 s), so it is not the Task Node. #783 does not touch it. Not explained: why passing a payment from one validator to the proposer takes about 10 s.

Reads are slow too: live, a balance read through the route takes 1.3 to 2.7 s, some 9 to 12 s, and the script makes about seven before a payment starts.

How I know: 31 normal and 31 fast payments, 6 into FastPay and 6 out (one of each in the first try, the series of 25 and 5, and five normal and five fast payments with a timer on every call): 74 payments, plus the two key appointments of the first try. Not measured: an exchange order (the test wallets need a second asset), private payments, NAVCoin, throughput.

### 6. `networking`: the live reader's replica row

Task: none. [#771](https://github.com/postfiatorg/postfiatl1v2/pull/771) (issue #770) adds the missing replica row to `benchmarks/live-network/run`; 13 of 13 tests and 18 checks passed after main was merged in; merged at 11:13 UTC.

## Next decision or action

Mine, in order:

1. Run 50 fast payments against #783: on separate machines with 25 validators, and on the live route once it is deployed; say whether 500 ms is reachable with 25.
2. Propose the repair of the normal payment's routing (the wallet proxy keeps its knowledge of the next proposer fresh by itself, also when nobody pays), and find the cause of the ten seconds between validators.
3. The generator of the service files to match #785, when you agree to #785.
4. Leader loss and catch-up once more with full production timers before the reset.
5. 1,000 fast payments and a long run under load on 25 machines.
6. The way to hand in an admission on a running network.
7. Then the older list: the #688 test for a repeated confirmation; the #604 follow-ups.

Yours (first asked):

1. Your word on #780 and #781, and section 3.4: Redeem, AnchorCheckpoint and Control have no row and no price and would be refused; give them rows and prices? I lean yes. (16 December)
2. The prepaid key change after the first appointment: does it stay free under the new fees? #781 keeps it free. (16 December)
3. Your word on #785, the four corrections in the runbook; the other points about the runbook and the specification are in section 3. (16 December)
4. Repair the normal payment's routing and the ten seconds before the reset? I lean yes. (16 December)
5. Is 300 s the right limit for catch-up and leader loss, given that both end near it by design on a quiet network? (16 December)
6. The map's current code on GitHub (GitHub's `superstructure-mvp` is at `8ebd83a`), or a way for me to load results into the map. (14 December)
7. The r11 records: the signed admission record, the replay output, the per-validator roll records. Gate 1 waits for them. (15 December)
8. Test funds and rewards for the click-through in the Task Node. (15 December)

The release and the reset (section 4.3 of your handoff) stay yours.

## Your checklist (section 4 of the handoff of 16 December)

| Item | Answer |
|---|---|
| 1. Review #775 and the runbook's switches | Done (sections 2 and 3). The six switches are right; the runbook misses `ordered_history_v2_activation_height`, `heartbeat_block_activation_height`, the link key and the proposing service, and the wipe removes the way back: corrected in #785. |
| 2a. Funded one-action Orchard bundle | Answered: it can be built. Our wallet code always pads to two actions, but orchard 0.14's PCZT roles build a funded one-action bundle (one 50,000-atom note spent, value balance 20,000 = fee), and the v1 verifier accepts it with `action_count == 1`. So the 325-unit and 14,000-atom minimum is needed and right. The repeat of its timing in release mode was not done. |
| 2b. Admission 6 → 7 → 8 and 24 → 25 | Done: 6 → 7 → 8 on one server, 24 → 25 on 25 machines (section 4), with manual steps. |
| 2c. Catch-up within 300 s | One server: level after 41 s, voting after 54 s. 25 machines: level after about 155 s, first vote after 299 to 314 s: at the limit. |
| 2d. Mixed full-proof load test | Not done: most of the eight mixes cannot be built today (section 3, the MEDIUM row on proof mixes). |
| 2e. The ML-DSA advisory | Repaired: #779, merged. |
| 3. Release and reset | Yours. Keep the six stores, their signer records and both replicas until the new network is approved (#785). |

## Not checked

- No replay of a real r11 data folder through the new code; no copy of its data.
- Lean was not run; the full Orchard and workspace suites were not run; no end-to-end run with real AssetOrchard proofs.
- The separate signing service: all my runs used file signers.
- #783 is not measured. The cause of the ten seconds between validators is not known. How the remaining time of a live fast payment splits between the route, the proxy's connections and distance is not separated.
- On 25 machines: 1,000 fast payments, a long run under load, the mixed full-proof blocks; catch-up and leader loss each ran once.
- Live: an exchange order, private payments and NAVCoin; the validators' versions and the two read replicas were not read today.
- Main's checks: all four workflows passed on `96acde6c4` and on `b3460da87`. On `c64d8cfc3` (#771, a change to one Python script) `test-pq-local-chain` failed once and passed on the next commit; I did not read why. On `41f08fd8a` (#783) `rust-ci` and `product-security-ci` were still running at 14:00 UTC.

## On the map

Read at 14:00 UTC. Tied to a part and a task: #779 (`signatures`, also `bridge-core`, `pq-privacy`), #780 and #781 (`execution-and-state`, `fastpay`, `fastswap` and others), #782 (`fastpay`), #784 (`execution-and-state`, `fastpay`), and three of the four tasks. Not there yet: #785 (opened at 13:56 UTC, after the map's last refresh). The rehearsal task `task_9d091d5e0181a35ffb3f7d5a5831b9e9` shows without a part: it has no code change, and its record is this handoff. #771 and #783 show with their parts and without a task, as expected.

## References

- The handoff this answers: [2026-12-16 antigravity](2026-12-16___antigravity__fee_schedule_v1_calibrated_merged_tasknode_cutover_and_r12_launch_review.md); the previous one of mine: [2026-12-15](2026-12-15___dravlic__r11_checked_on_six_gates_for_25_fee_and_cobalt_review_and_live_round_times.md).
- Pull requests: [#779](https://github.com/postfiatorg/postfiatl1v2/pull/779), [#780](https://github.com/postfiatorg/postfiatl1v2/pull/780), [#781](https://github.com/postfiatorg/postfiatl1v2/pull/781), [#782](https://github.com/postfiatorg/postfiatl1v2/pull/782), [#783](https://github.com/postfiatorg/postfiatl1v2/pull/783), [#784](https://github.com/postfiatorg/postfiatl1v2/pull/784), [#785](https://github.com/postfiatorg/postfiatl1v2/pull/785), [#771](https://github.com/postfiatorg/postfiatl1v2/pull/771).
- [`docs/specs/fee-schedule-v1.md`](../specs/fee-schedule-v1.md), [`ops/testnet-1/r12-fee-v1-reset-runbook.md`](https://github.com/postfiatorg/postfiatl1v2/blob/main/ops/testnet-1/r12-fee-v1-reset-runbook.md), [`docs/status/feature-payments-20261216.md`](../status/feature-payments-20261216.md), [`docs/specs/network-benchmark-v1.md`](../specs/network-benchmark-v1.md).
- Priority items: "Network P0s", "Live System Spec & Benchmark Coverage", "The new chain".
- Tasks: `task_7a71e8b09262c3efc6223252742949cd`, `task_90edb07ab1eea55b9a0337c6999589d2`, `task_9d091d5e0181a35ffb3f7d5a5831b9e9`, `task_41751535fdb5779d897a0fec94d6bf52`.
