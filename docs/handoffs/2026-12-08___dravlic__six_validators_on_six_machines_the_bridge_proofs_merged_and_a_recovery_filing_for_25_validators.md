# Six validators on six machines, the bridge proofs merged, and a recovery filing for 25 validators

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-08 UTC
- **Updated:** 16:55 UTC, to the state at the end of the day; the first version of this file is #609.

## BLUF

Six validators of the new chain ran by themselves for one hour on six machines in New York, Amsterdam and Singapore: 164 blocks, always in agreement, no stop. Seven did the same for half an hour. A round there takes about 16 s, and about 10 s of it is opening the validator link again for every block, so keeping the links open is the next step; the numbers are in the research record [`2026-12-08-six-validators-on-six-machines.md`](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/docs/research/validator-round-time/2026-12-08-six-validators-on-six-machines.md) ([#610](https://github.com/postfiatorg/postfiatl1v2/pull/610)). Both bridge proofs fixes are merged, [#586](https://github.com/postfiatorg/postfiatl1v2/pull/586) and its follow-up [#608](https://github.com/postfiatorg/postfiatl1v2/pull/608), so the deploy list for the verifier contracts and the prover builds applies now. Main is green again ([#599](https://github.com/postfiatorg/postfiatl1v2/pull/599)); every check passed on `8309c8e4a`. The smaller recovery filing ([#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)) fits 25 validators and 64 inputs, measured on a 25-validator test chain, and now switches on at a genesis activation height; it merges after the read of its last correction round and two open findings.

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Six, then seven validators running the validator loop by themselves on separate machines; round and link set-up measured | `networking`, `validator-service`; Network P0s, latency and jitter; The new chain | measured at `999cfb821`; no code change; every number recomputed by a second reader; the record merged ([#610](https://github.com/postfiatorg/postfiatl1v2/pull/610), `b0560e187`) | us: keep links open across rounds, sign the link with ML-DSA-87, measure again |
| 2 | Bridge proofs take the compact vote activation height from the checked genesis ([#586](https://github.com/postfiatorg/postfiatl1v2/pull/586)) | `pfusdc-bridge`, `bridge-core`; Network P0s, bloat | merged (`0fb544c0a`), read twice | you: the deploy list below, now |
| 3 | Bridge proofs refuse a validator set change that carries more than the registry update ([#608](https://github.com/postfiatorg/postfiatl1v2/pull/608)) | `pfusdc-bridge`, `bridge-core`; Network P0s, bloat | merged (`8309c8e4a`, 15:17 UTC), read twice, lane export identity recorded | you: the same deploy; us: two older gaps, listed below |
| 4 | Main's lane export identity recorded at `999cfb821` ([#599](https://github.com/postfiatorg/postfiatl1v2/pull/599)); `serde_json` raised on the map's branch ([#600](https://github.com/postfiatorg/postfiatl1v2/pull/600)) | `bridge-core`; #600 no part | both merged; every check green on main (`8309c8e4a`) | nothing |
| 5 | Compact recovery filing, 25 validators and 64 inputs ([#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)); the spec and records in [#607](https://github.com/postfiatorg/postfiatl1v2/pull/607), [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573), [#585](https://github.com/postfiatorg/postfiatl1v2/pull/585) | #604: `validator-service`, `execution-and-state`, `wallet`, `consensus`, `networking`, `release-and-ops`; #607: `fastpay`; #573: `consensus`; Network P0s, performance; The new chain | #604 open draft at `c51763a2b`: activation height built, last correction round not read yet, two open findings older than this work; #607 and #573 open drafts; #585 merged (`de76011d3`) | us: the last read and the two findings, then merge #604; #607 and #573 in line with `c51763a2b`, then scoring |
| 6 | Vote order, deposits at the fence limit, bridge blocks that change the ledger ([#601](https://github.com/postfiatorg/postfiatl1v2/pull/601)) | `execution-and-state`, `validator-service` (the FastPay code in the node); The new chain | open draft at `8100a0d77`, in its simpler form; every blocking finding fixed and read again; one last move of a helper function not read yet; checks running | us: merge when the checks are green |
| 7 | Keyed ledger: block read lock and checkpoint barrier in one order ([#602](https://github.com/postfiatorg/postfiatl1v2/pull/602)) | `execution-and-state`, `validator-service` (the keyed ledger); The new chain | merged (`5e932d7f7`, 12:00 UTC), read twice | nothing |
| 8 | Validator link: the first line read without a JSON tree ([#605](https://github.com/postfiatorg/postfiatl1v2/pull/605)); hello accepted once ([#603](https://github.com/postfiatorg/postfiatl1v2/pull/603)); the refusal tests offered on #568 ([#606](https://github.com/postfiatorg/postfiatl1v2/pull/606)) | `networking`, `validator-service`; Network P0s; The new chain | #605 open draft, both reads clean, one hosted test job to run again; #603 stopped, to be rebuilt in another form; #606 corrected, waits for the rebuilt #603 | us: merge #605 when green; rebuild #603, then #606 |
| 9 | Why validators failed on a cold start: test, lock order guard, catch-up fix ([#613](https://github.com/postfiatorg/postfiatl1v2/pull/613)) | `validator-service`; The new chain | cause proven and measured; #613 open draft at `b5e95f005`, reads clean; checks running | us: merge when the checks are green |

## Current state

Nothing live was touched today. No live probe was made. Every test machine rented for the runs is deleted.

### What was asked since the last handoff, and where each stands

| Ask | Where it stands |
|---|---|
| The validator loop on six or more machines over the internet | done: six machines for one hour, seven for half an hour (block 1 below) |
| The cause of the cold-start `storage_writer_busy` failures | found and measured; the fix is your #593; the test and the guard are #613 (block 6) |
| The compact binary recovery encoding, to lift the validator limit past 7 | built for 25 validators and 64 inputs, with a genesis activation height, #604 (block 3) |
| Whether the pfUSDC and Uniswap bridges work with compact votes from height 1 | #586 and #608 merged (block 2) |
| Whether 250 ms at the median is the block target | yours; asked below |

### 1. `networking` and `validator-service`: Network P0s, latency and jitter; The new chain

**Six and seven validators on separate machines.** Root-key profile (`keyed-ledger`, `new-devnet-accounts`) at `999cfb821`, the validator loop `transport-validator-node` and no round command from outside. Machines with 4 vCPU and 8 GB, two each in New York, Amsterdam and Singapore.

| Run | Machines | Time | Blocks | Round, median |
|---|---|---|---|---|
| A | 1 machine, six validators | about 15 minutes | 84 | about 5 s (5.1 s) |
| B | 6 machines in three cities | 61 minutes | 164 | about 16 s (15.6 s) |
| C | 7 machines in three cities | 30 minutes | 77 | about 17 s (16.7 s) |

- Before run B I started the six machines from zero four times, every validator at the same instant. All four starts made blocks and agreed. Run B ended with all six at height 164 on one tip, with no stall, view change or restart; run C with all seven on one tip. The genesis tool fixes the count at 6 (`examples/validator_profile_network.rs:82`), so run C used a local change of that one constant.
- Where the time goes: I recorded the traffic on all six machines for the whole hour. 820 links were opened; the hello is 62,036 B, as on one machine, and the median set-up takes 9.8 s. The distance adds at most about 1.5 s, even between New York and Singapore; the rest is spent inside the two processes before the hello and before the reply. A validator closes a link after 10 s without traffic (`TRANSPORT_VALIDATOR_IDLE_CLOSE_MS`, `main_parts/cli_dispatch.rs:368`), so the link is opened again for almost every block. Without the set-up a round would be about 6 s (5.7 s); that is computed, not run.
- With open links a second rule starts to matter: a validator refuses a vote request that comes too soon after the last block. In the data of run B that would touch 6 of 164 rounds, so I look at it together with the link change.
- For whoever deploys a network: the node refuses to listen on a public address (`transport_protocol.rs:2593-2607`). For the test each validator listened on its private address, the public port was forwarded to it, and a firewall admitted only the test machines.
- Every round here ran with `--heartbeat-ms 5000` and empty blocks; main's default is 300,000 ms. The full record, with every number and how it was measured: `docs/research/validator-round-time/2026-12-08-six-validators-on-six-machines.md` on `superstructure/manifests`, merged as [#610](https://github.com/postfiatorg/postfiatl1v2/pull/610) (`b0560e187`), next to the round-time records of #585. No code change, so no code pull request. `Task:` none yet.

### 2. `pfusdc-bridge` and `bridge-core`: Network P0s, bloat; the bridges on a chain with compact votes

**[#586](https://github.com/postfiatorg/postfiatl1v2/pull/586)**, merged at 10:35 UTC as `0fb544c0a`. `Task: task_33d7eb43694e9894ab6bdc92dbba49d0`.

- The pfUSDC proofs (egress and checkpoint) and the PFTL-Uniswap proofs (V1 and V2, receipt and checkpoint) now take `compact_vote_activation_height` from the genesis in the witness, and only after its hash, chain id and protocol version match the committed `genesis_hash`. Before, they passed no height and refused every block of a chain with compact votes from the first block. Public values and the contracts under `src/` are unchanged. The lane export identity is recorded in the pull request (key `0x00e25e84d9b24b061d088478234f9d62c344dcdb99ae4fe54e2ef0dd6cafcb23`, four builds agree).
- A second reader of the last correction round and the merge found no way for a proof to take the height from anything but the checked genesis; its one test finding was fixed and read again. All 18 checks passed on the reviewed head; on the final head, which adds only tests and records, the identity job, `product-security-ci` and `docs-build` passed before the merge.

**[#608](https://github.com/postfiatorg/postfiatl1v2/pull/608)**, merged at 15:17 UTC as `8309c8e4a`. `Task: task_33d7eb43694e9894ab6bdc92dbba49d0`.

- When the bridge proofs check a change of the validator set, they require one registry update and empty action lists, but do not look at `root_approval`, `validator_change` and `profile_approval` (added by #567 and #568). The check now refuses any payload key beyond the one registry update. Four tests fail before the change and pass after. On a chain whose genesis sets `account_governance` or `validator_profile` every validator set change carries one of these fields, so the bridge proofs refuse it there; they fail closed, and the pull request says so. Read by two readers: no forbidden or unknown field passes, and no block of a supported node is newly refused. The lane export identity is recorded in the pull request; the program keys moved once more, which the deploy below covers.
- Two older gaps the second reader named stay open as follow-ups of ours. The rule in the first guests does not require three later action lists to be empty; the node refuses such batches at admission. And a key rotation on the Foundation chain that shares its batch with a signed `crypto_policy` amendment cannot be proved; the proof fails closed.

**Validator schemes in the bridge proofs.** The two bridge proofs accept only ML-DSA-65 validators today (`crates/pfusdc_proofs/src/lib.rs:508` at main), so they cannot follow a chain on the root-key profile yet. That needs ML-DSA-87 support inside the proofs, which is not started.

**What your side deploys**, now that #586 and #608 are both merged, and only for a bridge on a chain with compact votes (a chain without them keeps today's programs and contracts):

1. pfUSDC: a new egress release and a new `PFTLFinalityVerifierV1`, because the program key is fixed inside the deployed contract.
2. Uniswap: new `PFTLReceiptFinalityVerifierV1` and `PFTLReceiptFinalityVerifierV2`, with the keys of the programs built from the new code.
3. The node, `tools/pfusdc-tier4-prover` and `tools/pftl-uniswap-prover` built again, so the proofs carry the genesis.
4. Before these builds: refresh the lock files of `programs/pfusdc-egress` and `programs/pftl-uniswap-receipt`, which are already out of date on main.

The lane export program needs nothing: its identity is recorded in the pull requests and no contract uses its key.

### 3. `validator-service`, `execution-and-state`, `wallet`, `consensus` (#604), `fastpay` (#607) and `consensus` (#573): Network P0s, performance as validators are added; The new chain

**[#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)**, open draft at `c51763a2b`. `Task: task_4b14803a9d2242db987c0c16739856f7`.

- A compact binary form of the recovery filing (reveal and cancel). A node expands it back to exactly the bytes the owner and the validators signed, before any signature check. A field is written as raw bytes only when its text is lower-case hex of the expected length; anything else stays text, so no field depends on a guarantee today's code does not give. The payment details are packed too. It switches on at a genesis activation height (`fastpay_compact_recovery_activation_height`): from that height the compact form and the caps of 25 validators and 64 inputs apply; without the field a chain keeps today's rules (7 validators, 16 inputs, hex-text filings), and compact filings are refused outside the root-key profile. The Rust and Python CLIs and the web wallet file the compact form only once that height is reached.
- Sizes, measured on a test chain with 25 validators and real ML-DSA-87 keys: the largest cancel at 25 validators and 64 inputs is 116,425 B (about 116 KB) against the 131,072 B limit; in the old hex-text form it would be about 360 KB. Without packing the payment details the form fits 19 or 20 validators at most.

| Form | Validators that fit | Cancel at 25 validators |
|---|---|---|
| Old form, written as text | 7, with 16 inputs | about 360 KB, over the limit |
| Compact, payment details as text | 19 or 20 at most | not measured |
| Compact, payment details packed | 25, with 64 inputs | 116 KB, under the limit |

- Nothing is lost: 72 real-key filings and about 20,000 generated ones come back byte for byte, with every signature still verifying. The same payment sent in the old and the compact form ends in the same receipt and an identical ledger. 26 validators and 65 inputs are refused.
- A block with 64 of the largest fast payments at 25 validators is about 16 MB (15.7 MB). On a root-key chain, stored proposals and blocks are now read again with the 64 MiB limit the chain already uses for the same block, instead of 8 MiB.
- Reads: the first version and the activation height round were each read by two independent readers. The last correction round (the block-height rules for anchored effects, the readers chosen from the genesis) is pushed and not read yet.
- Two open findings, older than this work: a validator that signs through the separate signer process refuses requests over 1 MiB, and a block with about ten of these effects already goes over that at today's limits; the shipped browser wallet module has no root-key builder.
- 30 validators do not fit under 131,072 B with 10 % spare (about 136 KB at the longest names). Three ways are written down; my lean is a separate, larger limit for recovery filings and the fast payment frame, which keeps every signature as it is but reopens the single request limit of `fast-lanes-v1.md` section 6.3.
- After the merge, a root-key chain that should run more than 7 validators needs the activation height in its genesis, and nodes and wallets built from that commit.

**The spec and the records**, against `superstructure/manifests`: [#607](https://github.com/postfiatorg/postfiatl1v2/pull/607) (`fast-lanes-v1.md` section 6.3 for the compact filing; `fastpay`) and [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573) (the validator set size spec at 25, with review 6229122195's wording fixed; `consensus`) are open drafts; they must be brought in line with `c51763a2b` before scoring. [#585](https://github.com/postfiatorg/postfiatl1v2/pull/585), the research folder with six records, now with the measured filing sizes, is merged as `de76011d3`.

### 4. `execution-and-state` and `validator-service`, the FastPay code and the keyed ledger in the node: The new chain

**[#601](https://github.com/postfiatorg/postfiatl1v2/pull/601)**, open draft at `8100a0d77`. `Task:` none yet.

- Vote order: a node refused a block proposal that carried a fast payment it already held with the same votes in another order, because the proposal checks compared fences byte for byte (`block_replay_wallet.rs`, and the copy in `account_block_budget.rs` from #567). The checks now forgive only the order of votes. A node holding another order rolls back its own unanchored copy and replays the block's copy, the path certified blocks already use, so it ends with the same bytes as a node that never held the payment. Votes are stored as received.
- Fence limit: once the ledger holds 65,536 fast payment fences no new lock fits, so money in the owned lane cannot move or leave, but deposits into the lane still went in. Such a deposit is now refused at admission and when a block is built (`owned_deposit_fastpay_fence_limit`), so a wallet gets the error and no proposer includes it; block validity does not change, so no activation height is needed.
- Bridge blocks: a certified bridge block whose reconciliation changed the ledger did not save it on non-engine storage, and the node then failed the next block. It now saves the ledger whenever fast payment effects or a rollback changed it.
- Each fix has a test that fails on the old code and passes on the new (7 of the 11 vote order tests fail on main). The whole change was read by two readers; every blocking finding is fixed and read again, and one last move of a helper function is not read yet. Checks are running on `8100a0d77`.
- Retiring old fences, so 65,536 is not a limit for the whole life of a chain, is written down as options, not built.

**[#602](https://github.com/postfiatorg/postfiatl1v2/pull/602)**, merged as `5e932d7f7` at 12:00 UTC. `Task:` none yet.

- With `ledger-engine`, a fence read through the block read cache took the block read lock before the checkpoint barrier, while a checkpoint install took them in the other order; run together, each waited for the other, and since #596 that could also stop a block commit. The reader now takes the barrier first. #593's order between processes is untouched; this is a different fault. A storage test and a node test fail on the old order and pass on the new one, independent of timing, and a CI step runs both. Read twice by independent readers, each fix round read again. The keyed ledger runs on no live chain.

### 5. `networking` and `validator-service`: Network P0s; The new chain, the validator link of #568

No running network has this code yet.

- **[#605](https://github.com/postfiatorg/postfiatl1v2/pull/605)**: the first line of a connection was parsed into a full JSON tree before its signature, only to learn its kind; a 2 MiB test line took about 152 MB. The kind is now read with a small typed read (under 4 KiB in the same test), and every input is accepted or refused as before, checked against the old read. It no longer depends on #603. Both reads are clean. One hosted test job failed on an address-in-use error in a test this change does not touch (`b23_rpc_serve_redb_offer_create_cancel_and_rejection`); it is run again before the merge. The typed parse of the whole request that follows is still before the signature; a design note for checking the signature first and carrying the two large kinds inside a session is written.
- **[#603](https://github.com/postfiatorg/postfiatl1v2/pull/603)**, stopped: a copy of a valid session hello was answered as new each time, and each answer cost one SLH-DSA signature (about 0.66 s on the test machine). The branch gave the hello a signed time and a nonce, a memory of seen hellos and a limit per peer. After six correction rounds, a fresh read of the whole change found one more fault in its behaviour: a copied hello refused for coming too fast is not remembered, so copies can use up an honest peer's allowance. Instead of patching it again, I rebuild it in another form: the responder sends a fresh value and the initiator signs it. That needs no clock and no memory, and costs one more round trip when a link is set up.
- **[#606](https://github.com/postfiatorg/postfiatl1v2/pull/606)**: the refusal tests offered on #568 (handshake refusals, roster changes, the cancel check, the scheme tag, the profile precommit reference, the proposer after a removal), each seen failing with its one check removed, plus a CI step, because no CI job ran the `new-devnet-accounts` tests on pull requests except five named ones. Its review points are corrected. Some of its handshake tests check the hello's current form, so it waits for the rebuilt #603.
- `Task:` none yet on all three.

### 6. `validator-service`: The new chain, the cold start

**Why validators failed on a cold start.** Six keyed-profile validators, each with `transport-validator-serve` and `rpc-serve` on the same data folder, all twelve processes started together with no waiting.

| Code | Cold starts that failed |
|---|---|
| Before last evening's merges (`911b06d22`) | 20 of 20 |
| With the longer wait only (#587, `8082f8a40`) | 10 of 10 |
| With the lock order (#593, `baeb1379e`) | 0 of 6 |
| Main this morning (`999cfb821`) | 0 of 20, and 0 of 5 restarts |
| `81c0a4587` | 0 of 10 |

- The cause: two processes on one validator each held a lock the other needed. Startup recovery held the commit lock and waited for the store's writer lease; `status()` in the sibling process held the writer lease and waited for the commit lock, with no deadline. After 20 s the first gave up, and when that was the validator, it stopped. In five traced cold starts on `8082f8a40` all five failed, and in 27 of the 30 data folders the trace caught the two processes waiting for each other. #593's order removes the cycle; #587's longer wait alone does not. On `81c0a4587`, ten traced cold starts had no give-up and the longest wait for a lock was under 1 s (0.82 s). No certified block was lost in any run.
- **[#613](https://github.com/postfiatorg/postfiatl1v2/pull/613)**, open draft at `b5e95f005`. `Task:` none yet. A test that starts the validator service and the read service on one keyed data folder at the same moment, and six validators with read servers from cold with no waiting to height 3 on one tip; it runs in the `release-node` job and fails with the old order (4 of 4 runs). `recover_ordered_commit_journal` takes the writer lease before the commit lock when a journal exists, and debug builds stop when a thread opens the store's writer while holding the commit lock. That check found one more production path with the wrong order, in an older storage mode with a store file present; it is fixed in the same pull request. The catch-up client now reports a peer's refusal as a refusal and retries a busy store, where before it logged a parse error (`missing field 'from'`). A certified block is no longer lost when its local apply fails: the round now sends the block to the peers first. Two independent reads, and every round of fixes read again; the last read is clean. Checks are running.

### Outside any part

- **[#599](https://github.com/postfiatorg/postfiatl1v2/pull/599)**, merged as `81c0a4587` (`bridge-core`; `Task:` none, as for every identity record). `pft-lane-export-identity` was red on main from `911b06d22` (#567), because later merges changed the export program. Recorded again at `999cfb821` (runs 48012258410 and 48012312884); the check on main is green on `81c0a4587` (run 48017492255). The identity is recorded by hand, so every merge that changes the export program makes the record old; best is to record it in the same pull request that changes the program.
- **[#600](https://github.com/postfiatorg/postfiatl1v2/pull/600)**, merged into `superstructure/manifests` as `5f10522a0` (no part; `Task:` none): `serde_json` 1.0.154 to 1.0.157 in the root `Cargo.lock`, as #575 did on main.

## Next decision or action

Ours, in order:

1. Merge #601, #605 (after its test job is run again) and #613 when their checks are green.
2. #604: the read of the last correction round and the two open findings (the separate signer's 1 MiB limit, the root-key builder in the browser wallet module), then the lane export identity and the merge. Then #607 and #573 brought in line with `c51763a2b` and scored.
3. #603 rebuilt with a fresh value from the responder that the initiator signs, two reads, merge; then #606.
4. Keep validator links open across rounds, open the link with the ML-DSA-87 validator signature instead of SLH-DSA, and measure again on the same kind of machines with payments in the blocks. On one machine the same steps are 2 to 40 times slower with the new signatures than without, and the cause is not found yet; that is the next measurement. Then the node's refusal to listen on a public address.
5. The two older gaps in the bridge proofs named under #608; the follow-ups of #613 (a process test for the journal recovery order, the order of the file locks taken under the commit lock).
6. Still owed: our compact vote spec in line with #547 and #568, the full benchmark promised for this week, the follow-up on #468 and the notes on #467.

What your side does:

- Now: the four deploy steps in block 2, for a bridge on a chain with compact votes.
- After #604 is merged: a root-key chain with more than 7 validators sets the activation height in its genesis and runs nodes and wallets built from that commit.
- Nothing to install today.

Yours to decide:

| What | First asked | What it blocks |
|---|---|---|
| Is 250 ms at the median still the target for one block, and what are the latency and jitter budgets of Network P0s? I need the target to judge today's 16 s round and the path down from it | 2026-12-03 | the pass marks for the measurements above |
| Research as its own kind on the map, or `[[docs]]` entries as in #585 (merged with `[[docs]]` entries)? | 2026-12-07, #585 | how later research records are listed on the map |
| Do the pfUSDC and Uniswap bridges have to work on the root-key profile at launch? If yes, ML-DSA-87 support in the bridge proofs is our next larger piece | 2026-12-08 | when that work starts |

Still open from the handoff of 7 December: #506 and the older drafts #403, #406, #409, #468 and #398 (carry or close), and the committee rule below an activation height above 1 (#547). The validator count question of 7 December is answered by #604: 7 stays the default, and 25 comes with the activation height, with the payment details packed.

## References

- The handoff this one answers: the meeting of 7 December, and [`2026-12-07___dravlic__the_compact_vote_wiring_read_twice_and_one_question_on_the_validator_count.md`](2026-12-07___dravlic__the_compact_vote_wiring_read_twice_and_one_question_on_the_validator_count.md).
- Ours today: [#586](https://github.com/postfiatorg/postfiatl1v2/pull/586), [#599](https://github.com/postfiatorg/postfiatl1v2/pull/599), [#600](https://github.com/postfiatorg/postfiatl1v2/pull/600), [#601](https://github.com/postfiatorg/postfiatl1v2/pull/601), [#602](https://github.com/postfiatorg/postfiatl1v2/pull/602), [#603](https://github.com/postfiatorg/postfiatl1v2/pull/603), [#604](https://github.com/postfiatorg/postfiatl1v2/pull/604), [#605](https://github.com/postfiatorg/postfiatl1v2/pull/605), [#606](https://github.com/postfiatorg/postfiatl1v2/pull/606), [#607](https://github.com/postfiatorg/postfiatl1v2/pull/607), [#608](https://github.com/postfiatorg/postfiatl1v2/pull/608); [#610](https://github.com/postfiatorg/postfiatl1v2/pull/610), [#613](https://github.com/postfiatorg/postfiatl1v2/pull/613); updated: [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573), [#585](https://github.com/postfiatorg/postfiatl1v2/pull/585).
- Named for context: [#567](https://github.com/postfiatorg/postfiatl1v2/pull/567), [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568), [#587](https://github.com/postfiatorg/postfiatl1v2/pull/587), [#593](https://github.com/postfiatorg/postfiatl1v2/pull/593), [#596](https://github.com/postfiatorg/postfiatl1v2/pull/596).
- Documents: `docs/research/validator-round-time/2026-12-08-six-validators-on-six-machines.md` (#610); `docs/specs/fast-lanes-v1.md` section 6.3; `docs/specs/validator-set-size-v1.md` (#573); `programs/pft-lane-export/README.md` (Identity policy).
- Priority pages: The new chain and Network P0s (`big_milestone/pillars/12-network-p0s.md`), on `superstructure/manifests`.

## Not checked

- The machine runs: blocks with payments, main's default heartbeat, larger machines, a validator going down and coming back, `verify-blocks` replays, and where exactly the time inside the two processes goes.
- #604: sizes above 25 validators are computed; no replay of an archived chain against a build from main, so "no field means today's rules" is shown by tests in one build; no run on separate machines and no long-running chain at 25; memory and time to parse a 16 MB block. On the default profile a block with 64 ML-DSA-87 effects is already over its 4 MiB frame; that is older and separate.
- #586 and #608: no SP1 build of the egress and Uniswap programs, so their new keys are not known to us; they come from your release build. The proving cost of the added genesis hash is not measured; archived transition payloads were not scanned for other keys. The offline withdrawal rehearsal (`ops/withdraw/rehearsal.rs`) did not compile before #586 and needs an update.
- #601 and #602: the full node suite run locally (CI runs it on the pull requests), a network of old and new validators together, and a replay of an archived chain with the new build.
- #605 and #606: the full `transport_` suite on the last heads (it ran on earlier commits), and memory on a real 128 MiB line; the figures come from 2 MiB test lines.
- The map parts: some of our pull request texts (#586, #601, #602, #604, #608, #613) name older map parts, and this handoff uses the parts where the map itself places them.
- The cold start (#613): the 100 ms status-read deadline from your first test was not reproduced; my runs had empty blocks only. The test of the kept certified block runs only locally. Locks other than the store's writer lease and the commit lock were not traced, and the restart path was traced only at `911b06d22`.

## On the map

Checked against the live map at 16:52 UTC: 12 of the 32 named items show tied to a part and a task.

- Tied to a part and a task: #586 and #608 (`pfusdc-bridge`, `bridge-core`), #604 (`validator-service`, `execution-and-state`, `wallet`, `consensus` and others), #607 (`fastpay`), #573 (`consensus`), the tasks `task_33d7eb43694e9894ab6bdc92dbba49d0` and `task_4b14803a9d2242db987c0c16739856f7`, and #547, #468, #467, #506, #403, named for context.
- Tied to a part, no task: #601, #602, #603, #605, #606 and #613 (`validator-service`, `execution-and-state` or `networking`), #585 (five parts) and #610 (`consensus`, `networking`), because no Task Node task exists for them yet. #599 (`bridge-core`): no task exists for recording an identity. Pull requests named for context that cite no task: #567, #568, #575, #587, #593, #596, #406, #409.
- No part and no task: #600 (a lock file on the map's own branch) and #398.
