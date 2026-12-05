# Network P0s: signature types, latency and jitter, bloat, performance

> **Status:** opened 2 December 2026. Written by Claude for Alex (founder), from the 2 December stand-up and Alex's signature decision of the same day. Code on `main` at `bb28e8cef`. Measurements are Domagoj's: [#356](https://github.com/postfiatorg/postfiatl1v2/issues/356) and the [2 December handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/handoffs/2026-12-02___dravlic__one_validator_off_on_six_machines_and_the_overnight_changes_checked.md). Milestone 11, [Network scaling and expanded testing](11-network-scaling-and-expanded-testing.md), keeps the validator-outage and reset work.

## Read these limits first

- **No number here was measured on the new signature scheme.** Every size and time will change.
- **The validator-count tables come from one 16-CPU machine.** At 25 validators there are more processes than cores, so the steep step from 16 to 25 may be the machine and not the protocol.
- **Nothing above six validators has run on separate machines.** The provider caps the account at 10 machines. That blocks the measurements of STEP 3 and STEP 5 until it is solved. It does not block the building in STEP 4.
- **The NSA [release](https://www.nsa.gov/Press-Room/Press-Releases-Statements/Press-Release-View/Article/4662430/nsa-advises-immediate-transition-to-post-quantum-cryptography-to-protect-nation/) names no algorithm.** The site refuses automated readers, so it was read from an archive copy of 2 December. The named schemes come from the NSA's CNSA 2.0 questions and answers, version 2.2 of October 2026. A person should open both and confirm them.
- **The NSA advice is addressed to United States national security systems.** It does not bind this chain. Meeting its level is Alex's choice.
- **Figures marked "arithmetic" are sums from measured points and published sizes, not runs.** The vote breakdown in section 3 is from reading the code and matches the measured size; the bytes of a real vote were not counted. The six-machine and one-machine figures are different measures.

## The four problems

| P0 | The problem in one line | State |
| --- | --- | --- |
| 1. Signature types | One scheme, ML-DSA-65, one security level below CNSA 2.0, with no second family. | Updated 5 December. Default (ML-DSA-87) and account fallback (SLH-DSA) decided 2 December. The spec is written. ML-DSA-87 and two SLH-DSA candidates are in the code and not active. Open: the new address format, which SLH-DSA variant, the role lists in genesis, the validator fallback. It goes live at the new chain's genesis, not on the present chain. |
| 2. Latency and jitter | Time to confirm is not steady. The cause of the live slowdown was measured on 4 December ([#506](https://github.com/postfiatorg/postfiatl1v2/pull/506)): work over the whole ledger in every block, which grew from 20 ms to 584 ms as the ledger grew. | Updated 5 December. One transfer took 3.77 s at 6 validators, 4.70 s at 16 and 5.02 s at 25 on separate machines (median). A change that does the whole-ledger work once per block is in review ([#540](https://github.com/postfiatorg/postfiatl1v2/pull/540)). The present chain gets no further design work; the fix is the new chain's state by key, whose spec is in review ([#550](https://github.com/postfiatorg/postfiatl1v2/pull/550)). No latency or jitter budget is set. |
| 3. Bloat | A block with one transfer is 196 KB at six validators. About half of that is the way votes are written down. | Updated 5 December. The compact vote spec and its codec are merged ([#490](https://github.com/postfiatorg/postfiatl1v2/pull/490)). The node does not use them yet: it still writes full votes. The wiring is a draft ([#547](https://github.com/postfiatorg/postfiatl1v2/pull/547)). Not fixed. |
| 4. Performance as validators are added | Time to make a block goes from 0.44 s at 6 validators to 1.40 s at 25. Data sent per block grows close to the square of the validator count. | Updated 5 December. The benchmark plan and the validator set size spec are merged ([#504](https://github.com/postfiatorg/postfiatl1v2/pull/504)). On 4 December 16, 25 and 35 validators ran on separate machines without stopping, with a repair that is not merged ([#492](https://github.com/postfiatorg/postfiatl1v2/pull/492)); without it the chain stopped at 16 and 25. On separate machines the median time to make a block was 1.89 s at 6, 1.98 s at 16 and 2.13 s at 25. No counted baseline run exists. |

**How many validators this must hold.** These are existing decisions, not new ones. The new chain starts with six (milestone 11, decision 6). It must be proven at 16 on separate machines before any outsider gets a vote (decision 7). The validator program sets a launch minimum of 12. The measurements go to 25 to show the margin.

## Decisions made (2 December 2026)

- [x] **The default signature scheme on the new chain is ML-DSA-87.** It is the signature scheme CNSA 2.0 names for general use. The spec proposes it for every role that signs with ML-DSA-65 today: accounts, validator votes, governance, fast payments, release signing and uptime observers.
- [x] **The default path meets CNSA 2.0 for signatures.** A chain where every account and validator uses the default is at that level.
- [x] **The second scheme is SLH-DSA, for accounts.** It is hash-based and does not rest on lattices. It is for accounts that sign rarely, such as the treasury and issuers. It is a NIST standard (FIPS 205) and is **not** on the CNSA 2.0 list (the NSA's answers say it is "not part of CNSA"), so an account that picks it is outside CNSA 2.0 by choice. It is there so that funds held by such accounts do not rest on one family of mathematics.
- [x] **Signatures come first, then performance.** The new signatures are larger, so every number is measured again after they land.
- [x] **The proper fix, not the quick one,** when both exist.

**What this does not settle: validators.** Consensus still rests on lattices alone. If lattices weaken, validator votes weaken whatever accounts use. One SLH-DSA signature at the 256-bit level is 29,792 bytes. With every validator's vote in two certificates, as today, 25 validators would carry about 1.5 MB of such signatures written in binary, and double that in today's hexadecimal text, against a 4 MB cap on one message between validators. With only the quorum's 17 votes and one certificate it would be about 0.5 MB. So a hash-based fallback for validators is possible only after the block changes of section 3. CNSA 2.0's own hash-based schemes, LMS and XMSS, are no help here: they must never sign twice with the same state, which suits signing a firmware image and not a validator that votes every few seconds.

## Decisions waiting on Alex

| Decision | Proposal | Needed before |
| --- | --- | --- |
| Validator fallback if lattices weaken | Do not build hash-based validator votes now. Make the compact vote format name its scheme, so a second scheme can be added later without a reset | STEP 4 starts |
| Quorum-only votes in a certificate, and one certificate per block in place of two | Both, if the consensus proofs still hold without the extra votes | STEP 4 starts |
| Address length | 32 bytes, as milestone 11 recommends | STEP 4 starts |
| The hash used for addresses and block roots: SHA3-384 today, which CNSA 2.0 does not list; it lists SHA-384 and SHA-512 | Move to SHA-384 at the reset, the only point where it can change | STEP 4 starts |
| The SLH-DSA parameter set, and whether accounts can use it from the first block | SLH-DSA-256s, from the first block, as the spec proposes | STEP 1 ends |
| Private payments: rebuild their proofs for ML-DSA-87, or keep ML-DSA-65 there as a stated exception | Decide from the cost in the spec | STEP 4 starts |
| One parameters file for the first block | Yes, as milestone 11 recommends | STEP 4 starts |
| Who signs off the cryptography in the signatures spec | A named person outside the authoring session. The harness score checks the writing, not the cryptography | STEP 1 ends |
| The budgets in sections 2 to 4 | The proposals in each section | STEP 2 ends |
| The wait before validators skip a proposer that is off, 32 s today | Keep until the six-machine runs show a shorter value is safe | STEP 5 |
| The machine provider | Any provider that allows 25 machines in different places | STEP 3 starts |

## Order of work

1. **STEP 1. Lock the signatures spec.** It is scored by the Text Improvement Harness, the project's review gate: three models read the document and score it out of 100, and a spec is locked at a mean of 86 or above. A second reader then checks every claim against the code. The score checks the writing, not the cryptography, so a named person signs off the cryptography, and a person confirms the NSA release at the source, before the spec is locked.
2. **STEP 2. Set the budgets and write the performance plan.** Alex sets a budget for each number in sections 2 to 4, from what users and validator operators need. The plan says what is measured, on which machines, and what passes. Proposed starting budgets are in each section.
3. **STEP 3. Get machines and take the baseline.** A provider that allows 25 machines in different places. Then measure today's code at 6, 12, 16 and 25. Without this baseline nobody can say what the new formats cost. Owner: Domagoj.
4. **STEP 4. Build the new chain's formats.** ML-DSA-87, SLH-DSA for accounts, the address format, and the compact vote format of section 3. All of these change what goes into the first block, so they are built together. STEP 4 does not wait for STEP 3; the two run side by side.
5. **STEP 5. Measure again and fix.** Run the plan on the new formats. Fix whatever misses its budget, largest miss first. The first block is cut only when every budget holds at 16 validators on separate machines.

**Live faults run beside the steps and come first when they compete for time.** They are faults on today's chain and do not wait for the reset: the live slowdown, the long client wait through the wallet proxy, and the refused transfers. The slowdown's cause may also change the storage design of the new chain, so it must be known before STEP 4 ends.

Each checklist item below carries a tag. **[live]** is a fault on today's chain. **[first block]** must be done before the first block is cut. **[after]** can follow the reset.

## 1. Signature types

Task: `task_1e81b3a8a37006b487ffe4d668fa8ee1`. The [signatures spec](https://github.com/postfiatorg/postfiatl1v2/pull/480) is written, scored 88.4 and fact-checked by a second reader, with all 22 findings corrected. Owner: Alex.

**Today.** The code accepts ML-DSA-65 and nothing else. The sizes are fixed in `crates/crypto_provider/src/lib.rs:17-18` and the first-block key length in `crates/types/src/genesis_registry.rs:61`. About 200 source files name ML-DSA-65. A transfer naming any other scheme is refused in `execute_transfer_checked` (`crates/execution/src/entrypoints.rs:271`).

**What changes in bytes.** Figures are from FIPS 204 and FIPS 205.

| Scheme | Public key | Signature | Role | In CNSA 2.0 |
| --- | ---: | ---: | --- | --- |
| ML-DSA-65 (today) | 1,952 | 3,309 | Replaced at the reset | No |
| ML-DSA-87 | 2,592 | 4,627 | Default | Yes |
| SLH-DSA-SHA2-256s | 64 | 29,792 | Accounts that sign rarely | No |

Each signature grows by 1,318 bytes, which is 40%. Each key grows by 640 bytes, which is 33%. The parameter set for SLH-DSA is fixed in the spec; the row shows the smallest-signature set at the highest level.

- [x] **[first block]** Spec written and scored at 86 or above (88.4).
- [x] **[first block]** Spec fact-checked by a second reader; 4 blockers, 10 smaller faults and 8 nits corrected.
- [ ] **[first block]** A named person signs off the cryptography in the spec.
- [ ] **[first block]** Measured signing and checking times for each scheme, in the node, in the browser wallet and in the proof programs, beside the byte sizes.
- [ ] **[first block]** A person confirms the NSA release and the CNSA 2.0 answers at the source.
- [ ] **[first block]** The scheme is part of the address, so one key cannot be read as another scheme's key.
- [ ] **[first block]** ML-DSA-87 verifies in the node and in the proof programs that check signatures.
- [ ] **[first block]** SLH-DSA verifies in the node for account transactions.
- [ ] **[after]** A tested way for an account to change scheme without moving funds.
- [ ] **[first block]** A tested way for a validator to change its key.
- [ ] **[first block]** Fees charge for the real size and checking cost of each scheme.
- [ ] **[first block]** Wallet, browser wallet and command line create keys and sign with both schemes.
- [ ] **[first block]** The first block's settings list the allowed schemes.
- [ ] **[first block]** The spec sets out what validators fall back to if lattices weaken, with the byte cost of each option.
- [ ] **[first block]** Every other place that still uses older cryptography is listed in the spec with a decision for each.

## 2. Latency and jitter

Task: `task_4b14803a9d2242db987c0c16739856f7` (the performance validation plan covers sections 2 to 4). Owner of the live faults: Domagoj.

**What is measured.** "Time to make a block" is the time from proposal to a finished certificate in the benchmark. It is not the gap between blocks; the hourly figures in section 4 assume one block every 3 seconds.

| Measure | Value | Where |
| --- | --- | --- |
| Time to make a block, 6 validators | 0.44 s median, 0.58 s at the 95th percentile | One machine, #356 |
| Time to make a block, 25 validators | 1.40 s median, 2.05 s at the 95th percentile | One machine, #356 |
| Round, through the wallet proxy | 1.9 s median | Six machines on three continents, 2 December |
| Transfer, through the wallet proxy | 3.6 s median | Same |
| Proposer switched off: time to the next block | 32 to 33 s, 10 of 10 runs | Same |
| Proposer switched off: client wait through the proxy | 85 to 96 s in 4 of 10 runs | Same |

**What is not known.** The live chain slows down and the cause is not found; nobody has yet put a number on it. No run on separate machines gives a 95th or 99th percentile. Nothing measures how much confirmation time varies from one transfer to the next.

- [ ] **[live]** Put a number on the live slowdown and find its cause: replay the live chain on a machine of the live size, file storage against the database.
- [ ] **[first block]** Measure time to confirm at the median, 95th and 99th percentile on separate machines, for a transfer, a fast payment and a swap.
- [ ] **[first block]** Measure the spread between the first and last validator's vote in each block.
- [ ] **[live]** Cut the 85 to 96 s client wait: a separate connection for finality submits and a lighter route refresh (follow-up to [#415](https://github.com/postfiatorg/postfiatl1v2/pull/415)).
- [ ] **[first block]** The 32 s wait when the proposer is off is a setting. Decide its value, or state why 32 s must stay.
- [ ] **[first block]** Budget set by Alex. Proposed, at 16 validators on separate machines, measured as a transfer through the wallet proxy, the same measure as the 3.6 s above: it confirms within two block gaps, which is 6 s, at the 95th percentile. Today's 95th percentile is not known, so whether this is easy or hard is not known either.

## 3. Bloat

Task: `task_4b14803a9d2242db987c0c16739856f7` for the measurements. The compact vote format has no task yet; it belongs with the signature build of STEP 4. Owner: Alex.

**What is measured,** on one machine with one transfer per block (#356):

| Validators | One vote | One certificate | Block | Sent per block, whole network |
| ---: | ---: | ---: | ---: | ---: |
| 6 | 11.6 KB | 71 KB | 196 KB | 2.2 MB |
| 12 | 11.6 KB | 140 KB | 376 KB | 7.6 MB |
| 16 | 11.6 KB | 186 KB | 497 KB | 12.9 MB (arithmetic: 805 KB per validator) |
| 25 | 11.6 KB | 291 KB | 768 KB | 29.7 MB |

**Why a vote is 11.6 KB when a signature is 3.3 KB.** The code writes each vote as text. The signature and the validator's public key are both written in hexadecimal, which doubles them, and the key is repeated in every vote although every validator already holds it (`ConsensusV2Signature` in `crates/types/src/consensus_v2_types.rs:70-75`; `BlockCertificateVote` in `crates/types/src/core_chain.rs:812-822`).

| Part of one vote | Bytes |
| --- | ---: |
| Signature, 3,309 bytes written as hexadecimal | 6,618 |
| Public key, 1,952 bytes written as hexadecimal | 3,904 |
| Everything else (names, round, block reference) | about 1,100 |
| Total | about 11,600 |

So about 7,200 of each vote's 11,600 bytes are avoidable: 3,904 because the key need not be sent, and 3,309 because the signature need not be doubled. Every certificate also carries the votes of all validators, not only the quorum, and a block carries two certificates.

**What this means for the signature change.** This is arithmetic from the table above, not a run.

| Vote format | Scheme | Bytes per vote, about |
| --- | --- | ---: |
| Today's text format | ML-DSA-65 | 11,600 |
| Today's text format | ML-DSA-87 | 15,500 |
| Signature in binary, key not repeated, other fields unchanged | ML-DSA-87 | 5,700 |

In today's format the move to ML-DSA-87 makes each vote about a third larger. A block grows by about 30 KB for each validator added, so a block with one transfer at 25 validators goes from the 768 KB measured to about 1.0 MB. With a compact vote format, a vote on ML-DSA-87 is about half the size of a vote today, and smaller again if the other fields are also written in binary. The compact format pays for the signature change and more. It changes what validators sign and store, so it belongs in STEP 4 with the other first-block formats.

Two limits bound this. The transactions in a block are capped at 2,000,000 bytes (`DEFAULT_MAX_BLOCK_BYTES`, `crates/node/src/validator_loop.rs:96`); the votes are not inside that cap. One message between validators is capped at 4,194,304 bytes (`MAX_NODE_TRANSPORT_FRAME_BYTES`, `crates/node/src/lib.rs:307`). Whether a full block with its votes must fit in one message was not checked.

**What is not known.** Where the remaining bytes go: two certificates explain about 23 of the 30 KB a block gains for each validator. How fast a validator's disk really fills: arithmetic gives 5.6 GB a day at six validators and 22 GB a day at 25, if a block is stored at its measured size every 3 s, and far less when the chain is idle and makes a block every five minutes. Whether an old block's certificates can ever be dropped.

- [ ] **[first block]** A compact vote format: signature in binary, public key looked up from the validator list and not sent.
- [ ] **[first block]** Account for every byte of a block at 6 and at 25 validators.
- [ ] **[first block]** Carry only the quorum's votes in a certificate, or show why all are needed.
- [ ] **[first block]** Decide whether one certificate per block can replace two.
- [ ] **[first block]** Measure disk growth per day on the live chain and at 16 validators.
- [ ] **[after]** Decide whether old certificates can be dropped once a later checkpoint covers them.
- [ ] **[first block]** Tables that grow without limit are found and capped. One is known in the fast payment fix ([#376](https://github.com/postfiatorg/postfiatl1v2/issues/376)).
- [ ] **[first block]** Budget set by Alex. Proposed, at 16 validators on the new formats: a block with one transfer is under 250 KB, half of the 497 KB measured today. Arithmetic says compact votes alone give about 310 KB, so this budget also needs quorum-only votes or one certificate. A validator sends under 350 GB a month at one block every 3 s, also half of today. Arithmetic puts today's code at about 700 GB a month at 16 validators and about 1 TB at 25. Alex sets the real figure from what a validator operator's hosting plan allows.

These savings shrink every block by a fixed share. They do not change the shape: a block still grows with each validator, and data sent per block still grows close to the square. Changing the shape needs one combined signature in place of many, which no standard lattice scheme offers today. That is outside this milestone and is stated so the limit is clear.

## 4. Performance as validators are added

Task: `task_4b14803a9d2242db987c0c16739856f7`. Owner: Alex for the plan, Domagoj for the runs.

**What is measured,** on one 16-CPU machine (#356):

| Validators | Time to make a block, median | Proposer CPU per block | Sent per block, whole network | Sent per validator per hour at one block every 3 s |
| ---: | ---: | ---: | ---: | ---: |
| 6 | 0.44 s | 0.40 s | 2.2 MB | 0.44 GB |
| 12 | 0.68 s | 0.90 s | 7.6 MB | 0.76 GB |
| 16 | 0.86 s | 1.39 s | 12.9 MB (arithmetic) | 0.97 GB |
| 25 | 1.40 s | 2.62 s | 29.7 MB | 1.43 GB |

Validators went up 4.2 times from 6 to 25. Data sent per block for the whole network went up 13.5 times; a pure square would be 17.4 times. These runs leave out distance between machines, which adds about three round trips per block.

**A fault found on six machines:** one sender submitted 50 transfers at once; 1 was finalised and 49 were refused with a sequence error. That is a throughput fault, not a delay.

- [ ] **[first block]** The plan is written: what is measured, on which machines, at which sizes, and what passes.
- [ ] **[first block]** A provider that allows 25 machines. DigitalOcean caps the account at 10 and refused a raise.
- [ ] **[first block]** Baseline at 6, 12, 16 and 25 validators on separate machines in different places, on ML-DSA-65.
- [ ] **[first block]** The same runs on the new formats.
- [ ] **[first block]** Find where the proposer's time goes at 25 validators, on a machine with a core for every validator. It is 2.62 s of a 3 s gap on ML-DSA-65, and ML-DSA-87 costs more to check, so this is the number most likely to break.
- [ ] **[live]** One sender can submit many transfers at once without 49 of 50 being refused.
- [ ] **[first block]** Every budget holds at 16 validators on separate machines (the gate of STEP 5). The runs at 25 show the margin and do not gate.
- [ ] **[after]** The runs repeat on every release, so a slowdown is seen when it is introduced.
- [ ] **[first block]** Budget set by Alex. Proposed, at 16 validators on separate machines: the time to make a block is under 1.5 s at the 95th percentile, so half of the 3-second gap is spare.
