# Payment performance: execution plan

17 December 2026. Written by Claude for Alexander Good. Revision 3. Section 9 lists what changed since revision 1. Progress is tracked in [the tracker](payment-performance-tracker.md).

## 1. Mandate

Make payments fast on a network of 25 validators spread over three continents, and prove it with measurements.

| Payment | Target | Today on 25 rented validators | Today on six |
|---|---|---|---|
| Normal payment, client wait | 3 s | 14.80 s | 4.04 s rented on three continents; 3.25 s on the live six, which sit in one region |
| FastPay from a client 230 ms away, funds applied | under 1 s | never measured. 1.20 s with the client beside the proxy | 1.68 s from Singapore (four sends) |
| FastPay beside the servers | 0.3 s, stretch goal | not applicable | 0.40 s |

The targets are the ones agreed on the call of 17 December. Figures are medians of 50 payments unless a line says otherwise.

**What "done" means for one payment.** A normal payment is done when the client holds an accepted receipt. A FastPay payment is *stored* when the wallet holds the proxy's durable receipt and it matches the certificate. It is *applied* when the wallet itself has verified signed apply acknowledgements from a quorum of distinct validators. The 1 s target is on *applied*. These are the clocks the benchmark in `benchmarks/feature-payments` already uses.

Four rules bind every step:

1. **A measurement decides.** Every change is measured alone, on one set of rented machines, in the order old build, new build, old build again. A change is kept if it improves its number by more than the rig's own run-to-run noise and makes nothing else worse. Otherwise it is reverted.
2. **Protocol rules do not change.** Quorum sizes, the two approval rounds, signed votes and the FastPay certificate stay.
3. **Four kinds of change are safety changes even when rule 2 holds:** how a message between validators is authenticated; the order of durable writes; what a validator or signer remembers about votes and locks; and who collects votes. Each such change gets a written safety note and named failure tests before any code, and merges only with Alex's word. They are marked **[safety]** below.
4. **The live network is not the test bench.** Tests run on rented machines that are deleted after each run. A live validator is restarted only with Alex's word.

Not part of this mandate: a new consensus design, a new signature scheme, more throughput, and fees.

Review: Claude writes, Codex reviews, every finding is fixed before merge. No second human reviewer exists on this project, so the safety notes and failure tests in rule 3 carry that weight and Alex's word is the gate.

## 2. Where the time goes today

Source: Domagoj's runs of 17 December and the audit written the same day. No new measurement was taken for this plan. In every run below the proxy sent the payment to the validator proposing the next block, so the admitting validator and the proposer are the same machine.

**Normal payment.** Medians of separate parts do not add up to the median of the whole.

| Part | Six validators | 25 validators |
|---|---|---|
| Build and sign the proposal | 0.19 s | 3.52 s |
| First approval round | 0.91 s | 2.13 s |
| Second approval round | 0.71 s | 1.91 s |
| Round start to certificate | 2.05 s | 9.36 s |
| Certificate to receipt at the proposer | 0.97 s | 3.23 s |
| Whole client wait | 4.04 s | 14.80 s |

An empty round on the same 25 validators takes about 3 s (2.76 s on 17 December, one sample; 3.19 s median of 120 on 16 December). The payment round and the empty round were not run back to back, so this comparison points at a problem and does not isolate its cause.

**The leading suspect.** The validator that admits a payment sends a copy to each of the other 24. Each copy gets its own connection and its own signature (`crates/node/src/validator_loop.rs:540-606`). The signature uses the slow hash-based link key, SLH-DSA-SHA2-256s (`crates/types/src/validator_profile.rs:229`): 29,792 bytes, and about 0.6 s of processor each on earlier test machines. That is about 14 processor-seconds per payment on the machine running the round.

It is a suspect, not a finding. Processor-seconds are not elapsed seconds, and no one has timed the signing step. Four facts do not fit a simple "more signing, slower round" story:

- On six validators, five copies would cost about 3 processor-seconds, yet the proposal is built in 0.19 s.
- From six to 25 the copies grow 4.8 times and the proposal build grows 18 times.
- On six, the proposers whose copies leave slowest reach the certificate almost as fast as the others.
- On 25, one group of validators reaches the certificate 3.8 s sooner than another group of the same machine type. Nothing explains it.

A second suspect sits after the certificate. The client waits 3.23 s more on 25, while the block write takes 0.16 s. The answering thread polls and sleeps 750 ms when the store is busy. That may explain part of it; it does not explain all of it.

**FastPay.** The same send takes 0.40 s beside the proxy and 1.68 s from Singapore. The wallet makes two or three exchanges with the proxy and uploads one copy of the order per validator, so distance is paid several times. On the live proxy the certificate write took 113 ms and the acknowledgement write 103 ms, rising with every send. The code rewrites the whole file per write when its append log is off; whether the live proxy has the log on has not been checked.

## 3. What Sui does, read from their code

I cloned `MystenLabs/sui` at commit `2fc3f096` (16 December 2026) and read the payment path. Nothing was built or run. Paths below are in that repository. These findings are sources of ideas. They are not evidence that our targets are reachable, and they prove nothing about the safety of our changes.

**Finding 1. Sui no longer has a separate FastPay path.** Their repository guide says: "All user transactions require consensus voting and commit before execution. Pre and post-consensus fastpath executions have been removed." The code agrees: the old `quorum_driver` directory is gone and `crates/sui-core/src/transaction_driver/mod.rs` calls the transaction driver "the only supported driver". The setting `mysticeti_fastpath` is on for mainnet in `crates/sui-protocol-config/src/lib.rs:4738`. What they call the fast path today is voting on a payment inside consensus blocks.

Use for us: Sui's sub-second figure is the speed of their consensus. It should not be compared with our FastPay, and no Sui timing is used as a target in this plan.

**Finding 2. Validator links are proven once; messages on them are not signed per peer.** Every Sui validator proposes its own blocks, so a payment is never forwarded to a leader. A block is signed once (`consensus/core/src/block.rs:534`) and streamed to peers over links that stay open (`subscribe_blocks`, `consensus/core/src/network/mod.rs:131`) and are authenticated at connection time by TLS (`consensus/core/src/network/tonic_network.rs:505`).

Use for us: an analogy for Step 2, where payment copies move onto our existing encrypted session. Their design differs from ours, so it is a precedent for the transport, not for the forwarding rule.

**Finding 3. Votes ride inside blocks.** There is no separate vote message (`BlockTransactionVotes`, `consensus/core/src/block.rs:50`). We run two request-and-reply rounds per block and keep them under rule 2. This is the main structural difference, and it is outside this mandate.

**Finding 4. The client uploads once, to a validator chosen by measured response time** (`crates/sui-core/src/validator_client_monitor/`; `SELECT_LATENCY_DELTA = 0.02`, `transaction_driver/request_retrier.rs:24`). A backup validator is tried after one second (`transaction_driver/transaction_submitter.rs:46`).

Use for us: an analogy for the wallet uploading the order once (Step B2). Their client talks to a consensus network and ours collects a certificate, so the failure cases differ and are tested on our side.

**Finding 5. Acknowledgements to the client are small.** The client asks each validator for a digest with no details (`transaction_driver/effects_certifier.rs:396-430`), then fetches the full result from one validator, with a second tried after 200 ms.

Use for us: narrow. It supports sending small answers back to the wallet. It does not support sending validators less than they need to apply a payment; that part of Step B1 stands on our own tests.

**Finding 6. A post-quantum key on the link.** The code has an ML-DSA-44 key in each validator's network identity (`PqNetworkKey::MlDsa44`, `consensus/config/src/crypto.rs:36`; `crates/sui-tls/src/auth.rs:54`), used when a link is set up. Blocks are signed with Ed25519. Whether their mainnet runs with this key is not checked.

**Finding 7. Duplicate submissions are bounded, with a timed fallback.** When a payment is sent to many validators, the first few in a derived order propose it at once, later ones wait long enough for an earlier copy to commit, and the rest refuse (`crates/sui-core/src/staggered_submission.rs`). The wait matters: a held payment is still proposed if the first copy fails. Step A1 keeps a timed fallback for the same reason.

## 4. STEP 1. The rig and the go/no-go gate

Nothing in Track A or Track B is merged until the gate report is in front of Alex. Step 1 changes no protocol code. It adds timers and test-only switches.

Step 1 has two halves. The first costs nothing and runs on the main machine. The second rents machines by the hour and starts only when the first is finished, so no rented hour is spent waiting on code.

### 1a. Free work, on the main machine

The main machine has 32 cores and 122 GB of memory. It can run a local network of six validators, or of 25 in one box. A local network has no distance between validators and shares one processor, so it proves that code is correct. It does not give payment times.

1. **Timers.** On the copy-sending path: key lookup, sign, connect, write, answer. On the delivery bookkeeping writes. A counter for the 750 ms sleep. All behind one setting, off by default.
2. **Per-payment traces.** Every validator logs each step with the payment id, so one payment can be followed across machines. Time is split into waiting in a queue, computing, and waiting for a quorum.
3. **Two test-only switches.** One stops the per-peer copies. One keeps the copies and skips their signature. Both refuse to start on a network whose name is not a test name.
4. **The rig command** (`benchmarks/rig/` in the public repository, no addresses or keys in it). It rents, installs, runs, collects, and deletes. Its safety rules are below.
5. **A local dry run** of the whole series on a local 25-validator network, so the first rented hour is not spent finding a typo.
6. **The signing test.** One rented 2-core machine for one hour (3 cents): time one SLH-DSA link signature, then 24 at once. If 24 at once take well under a second of wall time, the suspect is already in doubt before any large rental.

These go to the public repository as ordinary pull requests with Codex review. None changes how a payment is processed.

### 1b. Rented runs, on Vultr

**Where and what.** Vultr, billed by the hour. The 17 December run used another provider's machines (its cities include Nuremberg and Oregon, which Vultr does not have), so this rig makes its own baseline and does not try to match those numbers.

| Item | Choice |
|---|---|
| Regions | New Jersey, Seattle, London, Frankfurt, Singapore, Tokyo. Four or five validators in each |
| Validator machine | 4 cores, 8 GB (`vc2-4c-8gb`, 5.5 cents an hour). One run repeats the baseline on 2 cores (`vc2-2c-4gb`, 2.7 cents an hour), the size of the live validators |
| Other machines | One proxy host and one client beside it in Frankfurt; one distant client in Singapore, about 230 ms away |
| One run | About two hours. 28 machines cost about 3 dollars |

**Rig safety rules.**

- Every machine the rig creates carries the tag `perf-rig` and a run id. The rig deletes by that tag and nothing else. It never lists, stops or deletes an untagged machine. The old-chain machines and the live validators are untagged.
- A watchdog on the main machine deletes every `perf-rig` machine four hours after a run starts, whether or not the run finished.
- After every run the rig lists the account and must find zero `perf-rig` machines. If it finds one, it says so and stops.
- The rig keeps a running total and refuses to start a run that would take the plan's rentals past 150 dollars. Raising that needs Alex's word.
- If Vultr refuses 28 machines at once, the rig runs 13 validators, and I ask Vultr for a higher limit. Whether the account allows 28 is not known today.

**The runs.** Each line is one rental unless it says otherwise.

1. **Baseline and noise.** One build, the full series three times: 50 normal payments and 50 FastPay payments from each client. Median and 95th percentile, failures and timeouts counted. The spread across the three is the noise figure every later result is read against. Region-to-region round trips are recorded in the same rental.
2. **Empty rounds.** Fifty empty rounds with the same phase split as a payment round. Same rental as run 1.
3. **Cause test.** Baseline, copies off, baseline again. Then baseline, signature skipped, baseline again. The payment is admitted once at the proposer and once at another validator.
4. **Size.** The normal-payment series at 6, 13 and 25 validators, to see what grows with the count.
5. **Two cores.** The baseline on 2-core machines, the size of the live validators.
6. **Several at once.** Five payments in flight together. Every figure so far is one payment at a time.
7. **FastPay as merged.** The FastPay series with the two transports that are merged and switched off today (Step B1), so their real effect is known before anything new is built.

That is about six rentals, about 20 dollars.

### The gate report

One page for Alex with:

- What share of the gap between a payment round and an empty round disappears when the copies are skipped, and when only their signature is skipped. Step A1 goes ahead as written only if skipping the signature removes at least half the gap. If it does not, the traces name what holds the time and Step A1 is rewritten around that.
- What the time after the certificate consists of.
- Whether validators in one region are slower than in another, and why.
- **The floor for each target.** From the empty-round profile and the region round trips: the fastest a normal payment can be with two approval rounds on this layout, and the fastest FastPay can apply for a client 230 ms away. If a floor is above its target, the report says so here, before the work, and not at the end.

One question is likely to come out of the gate and is Alex's: if FastPay *applied* cannot reach 1 s for a distant client on 25 spread validators, whether *stored* is the moment the wallet shows as final. The audit's estimate for stored is about 0.75 s. This plan does not decide it.

### After the gate: how each change uses the rig

Each change in Track A and Track B is written and tested on the main machine first, including its failure tests on a local network. Then it gets one rental: old build, new build, old build again, on the same machines. One rental per change, about 3 dollars. Changes that are ready together share a rental.

## 5. Track A. Normal payments

Track A and Track B do not depend on each other and run side by side after the gate. The numbers given per step are what the audit expects. The rule for keeping a change is rule 1.

### A1. Stop signing a copy of each payment for each peer [safety]

**What changes.** Payment copies travel over the encrypted validator session that the approval rounds already use, with no new connection and no link-key signature per copy. The same move was made for one other message type on 10 December (#677). Separately measured: the proposer delays sharing a payment it is about to propose, and shares it on a timer if its round has not finished.

**Safety note must cover.** What proves the sender on a session message, and replay protection. That a peer runs the same admission checks as today; the payment carries its owner's signature. That payment copies cannot starve votes on the shared link.

**Failure tests.** The proposer is killed while holding a payment it has not shared: the payment must still be included, through the timer or the client's resubmission. Old and new validators in one network. A session that drops mid-send. No path may fall back to 24 signatures at once.

**Expected.** Round start to certificate on 25 from 9.36 s toward the empty-round figure. Zero link-key signatures on the sharing path.

### A2. Release the receipt when the block is written [safety]

**What changes.** The round thread wakes the answering thread directly; the poll stays as a fallback. Then, measured separately, the per-peer delivery bookkeeping is written alongside the block write and not before it, and still before the receipt is released.

**Safety note must cover.** Today the bookkeeping is written first on purpose, so a certified block reaches peers even if this validator fails during its own write. The note states what holds that property after the change.

**Failure tests.** A crash injected at each write point; after restart the block is delivered to every peer exactly once and the client's retry gets the same receipt.

**Expected.** Certificate to receipt on 25 from 3.23 s toward the block write time of 0.16 s. How far depends on what the gate finds in that interval.

### A3. Make each approval round cheaper

Four changes, each measured alone: build the vote request once per round; read the validator set once per block height; check each vote once; and **[safety]** send the proposal's hash in the second round in place of the proposal.

**Failure test for the hash change.** A validator that missed the first round must fetch and verify the proposal before it votes, and must not vote on a hash alone.

**Expected.** Unknown. No measurement exists for any of the four. Checking votes costs about 38 ms per block, so that change is worth tens of milliseconds at most. The gate's empty-round profile says whether the rest is worth building.

### Track A acceptance

Median client wait at or under 3.0 s on 25 validators, with the 95th percentile reported, at one payment at a time and at five in flight. If the floor from the gate is above 3.0 s, or Track A ends above it, I report the measured number and the phase that holds the time. I do not claim that the two-round design is the limit unless the traces show it.

## 6. Track B. FastPay

### B1. Measure and switch on what is already merged

- Review and merge Domagoj's open repair #795, which lets only one process write the proxy's certificate file.
- Turn on the proxy's append log, so it stops rewriting the whole file.
- Check each certificate once, off the proxy's main thread.
- **[safety]** Turn on the binary proxy-to-validator transport with votes-only apply. It is merged, switched off, and has never been measured on a network.

Each is measured alone.

**Failure tests.** A validator that never saw the order must refuse a votes-only apply or fetch and verify the order first. The proxy is killed during a log write; after restart no certificate is lost and none is applied twice.

**Expected.** Proxy write times under 20 ms and flat over 200 sends. Apply on 25 with the client beside the proxy falls from 1.20 s by an amount no one has measured.

### B2. The wallet uploads once [safety]

**What changes.** The wallet sends the signed order to the proxy once, in binary. The proxy collects the votes, builds and stores the certificate, starts apply, and sends "stored" and then "applied" back on the same connection, with the votes and acknowledgements so the wallet can check them. The wallet shows "applied" only after its own check.

**Safety note must cover.** The proxy becomes the vote collector. It can delay a payment; it must not be able to make the wallet show one that did not happen. The proxy starts apply before the wallet has checked the votes, so the note states why that is safe: validators check the certificate themselves.

**Failure tests.** The proxy is killed after some validators have locked the order: the wallet must be able to finish or recover the payment through another route. A proxy that returns a forged or short set of votes: the wallet refuses.

**Measured.** Upload and download bytes per payment. Upload falls from about 224 KB on six (about 759 KB on 25) to about 20 KB. The download grows, since the wallet now receives the votes: about 79 KB for 17 votes.

### Track B acceptance

From a client 230 ms from the proxy, 50 sends at least, median and 95th percentile:

- Six validators: applied at or under 1.0 s.
- 25 validators on three continents: applied at or under 1.0 s. Apply is 1.20 s there today with no distance at all, so this needs B1 to remove about 430 ms (1.20 s plus one 230 ms round trip, down to 1.0 s). The gate says whether that is possible before B2 is built for it.
- Beside the servers on six: the 0.3 s stretch goal is measured and reported. No step is built for it alone.

## 7. Costs that grow with age

None of these hurts today. Each reads a whole file or table that only grows.

**In this plan.** They touch no vote or lock record.

| Growth point | Repair | Pass mark |
|---|---|---|
| Public `fee` and `ledger` reads load every stored block | Answer from fixed-size records, same bytes out | Read time unchanged after 5,000 more blocks |
| Validator event logs never rotate | Log rotation rule | Log directory under a fixed size |
| Block history is pruned only by hand (about 20 GB per validator on 25 after 30 days, modelled) | Prune on a timer, only after an archive copy exists | Disk use flat across 5,000 blocks |

These are tested on a local chain, not on the rig.

**Not in this plan.** The FastPay lock file and the signer's record file are read whole and never trimmed. They are the record that stops a validator signing twice. Trimming them needs proof that no restart, recovery or replay can lead to a second signature. That is its own project with its own safety note. The in-memory read path, which leaves the files alone, can be measured in B1.

## 8. Rollout, signatures, spend, unknowns

**Live rollout.** Before any live release: a mixed-version run and a rollback rehearsal on the rig. Live validators take a release only with Alex's word. The previous build stays installed. If any validator fails to rejoin, or the live series (50 normal, 50 FastPay through the Task Node route) gets worse by more than the noise figure, the release is rolled back. The live six sit in one region, so they can confirm no regression; they cannot prove the 25-validator targets. Those are proven on the rig.

**Signatures.** The call asked for a reasonable signature type for 25 validators across regions.

- Votes stay on ML-DSA-87. Checking them costs about 0.28 ms each, about 38 ms per block on 25.
- SLH-DSA stays for registration and emergencies. A1 takes it off the payment path.
- Links are proven once, at session start, with ML-DSA-87.
- No aggregation and no new scheme at 25 validators. The rig records vote bytes per block, so the question can be reopened with data at a larger count.

**Reporting.** Alex gets a message at the gate, at the end of each step, and whenever a result changes the plan. The [tracker](payment-performance-tracker.md) carries the three targets, every run with its noise figure, every revert, and the running cost.

**Spend.** No new standing machines. Rentals are by the hour and deleted the same day. The gate is about 20 dollars. Track A and Track B are about ten single-change rentals, about 30 dollars, and the same again is allowed for reruns. The rig stops at 150 dollars in total.

**Not known today.**

- Whether the 24 slow signatures are the cause on 25 validators.
- What the 3.23 s after the certificate consists of.
- Why one validator group was 3.8 s faster than another on 17 December. The rig uses other machines, so it may not reproduce this; it reports regional differences on its own machines.
- Whether 3 s is reachable with two approval rounds on this layout.
- FastPay from a distant client on 25 validators.
- How much the merged-but-off transports save.
- Whether the live proxy already runs the append log.
- Whether the Vultr account allows 28 more machines at once.
- Anything about several payments at once.

The gate answers each of these or says plainly that it could not.

## 9. What the critiques changed

One Fable 5.2 critique and one GPT 6.3 Astra critique were run on revision 1. Fable scored it 81. Both said they would sign off Step 1 only. Revision 2 makes these changes:

- Step 1 is now a go/no-go gate that computes the floor for each target, so an unreachable target is found before the work and not after it.
- The rig runs old, new, old in one rental and measures its own noise. Revision 1 compared against a 17 December run on unrecorded machines.
- Changes are measured one at a time and kept on a measured improvement. Revision 1 reverted anything that missed a guessed threshold.
- Rule 3 is new. Revision 1 treated four changes as plain speed-ups that are in fact safety changes. Each now has a safety note and failure tests.
- The cause test is direct: switch the copies off, then only their signature.
- Several payments at once, 95th percentiles, failures and timeouts are measured.
- FastPay order is reversed: measure what is merged first, then build the single upload.
- Trimming of lock and signer records is taken out of the plan.
- The Sui findings are labelled as ideas. Two were overused in revision 1 (findings 2 and 5) and one claim was removed.
- Inconsistent figures are fixed: the two six-validator baselines, the one-sample empty round, and one target number for normal payments.

Not taken from the critiques: both asked for a human reviewer on consensus changes. None exists on this project, so rule 3 and Alex's word stand in.

**Revision 3, after checking what we can rent.** Not rescored.

- Step 1 is split into free work on the main machine and rented runs, and the rented runs start only when the code is ready.
- The rig is specified: provider, regions, machine sizes, the list of runs, and what each costs.
- The rig has safety rules: it deletes only machines it tagged, a watchdog removes them after four hours, and it stops at 150 dollars.
- Spend is corrected from "a few hundred dollars" to about 50 dollars expected, 150 at most.
- The rig no longer tries to reproduce the 17 December numbers, because those machines came from another provider.
