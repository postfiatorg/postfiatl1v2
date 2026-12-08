# Network P0s: signature types, latency and jitter, bloat, performance

> **Status:** updated **8 December 2026** (opened 2 December 2026 from the 2 December stand-up and signature decision; baseline code on `main` at `bb28e8cef`, current `main` at `769ccea41`). `postfiat-testnet-1` is now live on 6 Vultr Option D post-quantum validators (`SLH-DSA-SHA2-256s` root + `ML-DSA-87` everyday keys, 32-byte `pf<64-hex>` addresses, keyed ledger, height-gated compact consensus votes), with the public explorer live at [postfiat.org/explorer](https://postfiat.org/explorer/), Option D `wallet_wasm` bindings merged ([#616](https://github.com/postfiatorg/postfiatl1v2/pull/616), `769ccea41`), and Task Node cut over to `postfiat-testnet-1` with a 5 PFT starter faucet and live Solana mainnet `PFSOLRC2` `USDC -> PFUSDC` bridge (`4FznXyqn2bYX8c5fdQaNqrZWKvwEmSwCwJAyngunN2G9`, route binding `a6146b29...`, live `1.50 PFUSDC` deposit proven and credited on-chain; [`tasknode#512`](https://github.com/postfiatorg/tasknode/pull/512)). Measurements below pair the 2 December ML-DSA-65 baseline ([#356](https://github.com/postfiatorg/postfiatl1v2/issues/356)) with Domagoj's 8 December Option D WAN measurements ([`2026-12-08-six-validators-on-six-machines.md`](../../docs/research/validator-round-time/2026-12-08-six-validators-on-six-machines.md), [#610](https://github.com/postfiatorg/postfiatl1v2/pull/610)) and [8 December handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/handoffs/2026-12-08___dravlic__six_validators_on_six_machines_the_bridge_proofs_merged_and_a_recovery_filing_for_25_validators.md) ([#609](https://github.com/postfiatorg/postfiatl1v2/pull/609), [#617](https://github.com/postfiatorg/postfiatl1v2/pull/617)). Milestone 11, [Network scaling and expanded testing](11-network-scaling-and-expanded-testing.md), keeps the validator-outage and reset work.

## Read these limits first

- **The 2 December baseline tables were measured on ML-DSA-65** (`bb28e8cef`); 8 December WAN numbers (`999cfb821`, [#610](https://github.com/postfiatorg/postfiatl1v2/pull/610)) were measured on the new Option D root-key / keyed-ledger profile with empty heartbeat blocks (`--heartbeat-ms 5000`).
- **The 12-, 16-, and 25-validator tables still come from one 16-CPU machine.** Multi-machine WAN runs have completed at 6 and 7 validators ([#610](https://github.com/postfiatorg/postfiatl1v2/pull/610)); 12-, 16-, and 25-validator multi-machine runs remain next.
- **Vultr now hosts the live 6-validator `postfiat-testnet-1` fleet** (removing the 10-machine DigitalOcean cap for future multi-machine runs).
- **The NSA [release](https://www.nsa.gov/Press-Room/Press-Releases-Statements/Press-Release-View/Article/4662430/nsa-advises-immediate-transition-to-post-quantum-cryptography-to-protect-nation/) names no algorithm.** The site refuses automated readers, so it was read from an archive copy of 2 December. The named schemes come from the NSA's CNSA 2.0 questions and answers, version 2.2 of October 2026. A person should open both and confirm them.
- **The NSA advice is addressed to United States national security systems.** It does not bind this chain. Meeting its level is Alex's choice.
- **Figures marked "arithmetic" are sums from measured points and published sizes, not runs.** The six-machine and one-machine figures are different measures.

## The four problems

| P0 | The problem in one line | State (8 December 2026) |
| --- | --- | --- |
| 1. Signature types | Move off ML-DSA-65 to CNSA 2.0 `ML-DSA-87` + hash-based `SLH-DSA-SHA2-256s` root keys. | **Shipped & live on `postfiat-testnet-1`.** Option D (`SLH-DSA-SHA2-256s` root + `ML-DSA-87` everyday keys, 32-byte `pf<64-hex>` addresses) live on 6 Vultr validators ([#556](https://github.com/postfiatorg/postfiatl1v2/pull/556), [#567](https://github.com/postfiatorg/postfiatl1v2/pull/567), [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568), [#596](https://github.com/postfiatorg/postfiatl1v2/pull/596)), `wallet_wasm` Option D merged ([#616](https://github.com/postfiatorg/postfiatl1v2/pull/616)), Task Node cut over ([`tasknode#512`](https://github.com/postfiatorg/tasknode/pull/512)). Remaining: ML-DSA-87 validator link signing, external crypto sign-off, release keyset rotation. |
| 2. Latency and jitter | Time to confirm is not steady; WAN round time dominated by link reopens. | **Keyed ledger live; 6/7-machine WAN measured ([#610](https://github.com/postfiatorg/postfiatl1v2/pull/610)).** 164 blocks in 61 min across NY/AMS/SGP with 0 stalls/view changes; median round **15.6 s**, of which **9.8 s** is reopening the ML-KEM-1024 validator link after a 10 s idle close (~5.7 s without reopen). Next: persistent validator links across rounds + link hardening ([#603](https://github.com/postfiatorg/postfiatl1v2/pull/603), [#605](https://github.com/postfiatorg/postfiatl1v2/pull/605), [#606](https://github.com/postfiatorg/postfiatl1v2/pull/606)) and keyed-ledger cold-start fix ([#613](https://github.com/postfiatorg/postfiatl1v2/pull/613)). |
| 3. Bloat | Legacy text votes made 6-validator blocks 196 KB and grew ~30 KB/validator. | **Compact consensus votes & bridge proofs merged.** Height-gated compact certificates wired in the node ([#547](https://github.com/postfiatorg/postfiatl1v2/pull/547), [#579](https://github.com/postfiatorg/postfiatl1v2/pull/579)) and active on `postfiat-testnet-1`; bridge proof fixes merged ([#586](https://github.com/postfiatorg/postfiatl1v2/pull/586), [#608](https://github.com/postfiatorg/postfiatl1v2/pull/608)) and lane export identity recorded ([#599](https://github.com/postfiatorg/postfiatl1v2/pull/599)). Remaining: deploy updated bridge provers/verifiers and measure disk growth under live load. |
| 4. Performance as validators are added | Scaling and recovery payload sizing across 16–25 validators on WAN. | **6/7-machine WAN proven; 25-validator compact recovery filing in draft.** Autonomous 6- and 7-machine WAN runs passed ([#610](https://github.com/postfiatorg/postfiatl1v2/pull/610)); keyed-ledger lock ordering merged ([#593](https://github.com/postfiatorg/postfiatl1v2/pull/593), [#602](https://github.com/postfiatorg/postfiatl1v2/pull/602)); compact FastPay recovery filing for 25 validators / 64 inputs in draft ([#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)) alongside FastPay fixes ([#601](https://github.com/postfiatorg/postfiatl1v2/pull/601)). Remaining: land persistent links & #604, then run 12/16/25-validator WAN baselines. |

**How many validators this must hold.** These are existing decisions, not new ones. The new chain starts with six (milestone 11, decision 6). It must be proven at 16 on separate machines before any outsider gets a vote (decision 7). The validator program sets a launch minimum of 12. The measurements go to 25 to show the margin.

## Decisions made (2 December 2026)

- [x] **The default signature scheme on the new chain is ML-DSA-87.** It is the signature scheme CNSA 2.0 names for general use. The spec proposes it for every role that signs with ML-DSA-65 today: accounts, validator votes, governance, fast payments, release signing and uptime observers.
- [x] **The default path meets CNSA 2.0 for signatures.** A chain where every account and validator uses the default is at that level.
- [x] **The second scheme is SLH-DSA, for accounts.** It is hash-based and does not rest on lattices. It is for accounts that sign rarely, such as the treasury and issuers. It is a NIST standard (FIPS 205) and is **not** on the CNSA 2.0 list (the NSA's answers say it is "not part of CNSA"), so an account that picks it is outside CNSA 2.0 by choice. It is there so that funds held by such accounts do not rest on one family of mathematics.
- [x] **Signatures come first, then performance.** The new signatures are larger, so every number is measured again after they land.
- [x] **The proper fix, not the quick one,** when both exist.

**What this does not settle: validators.** Consensus still rests on lattices alone. If lattices weaken, validator votes weaken whatever accounts use. One SLH-DSA signature at the 256-bit level is 29,792 bytes. With every validator's vote in two certificates, as today, 25 validators would carry about 1.5 MB of such signatures written in binary, and double that in today's hexadecimal text, against a 4 MB cap on one message between validators. With only the quorum's 17 votes and one certificate it would be about 0.5 MB. So a hash-based fallback for validators is possible only after the block changes of section 3. CNSA 2.0's own hash-based schemes, LMS and XMSS, are no help here: they must never sign twice with the same state, which suits signing a firmware image and not a validator that votes every few seconds.

## Decisions waiting on Alex

| Decision | Proposal | Status (8 December 2026) |
| --- | --- | --- |
| Validator fallback if lattices weaken | Do not build hash-based validator votes now. Make the compact vote format name its scheme, so a second scheme can be added later without a reset | **Implemented in compact votes ([#547](https://github.com/postfiatorg/postfiatl1v2/pull/547))** |
| Quorum-only votes in a certificate, and one certificate per block in place of two | Both, if the consensus proofs still hold without the extra votes | Open for post-launch optimization |
| Address length | 32 bytes, as milestone 11 recommends | **Decided & shipped:** 32-byte `pf<64-hex>` addresses live on `postfiat-testnet-1` ([#556](https://github.com/postfiatorg/postfiatl1v2/pull/556), [#567](https://github.com/postfiatorg/postfiatl1v2/pull/567), [#571](https://github.com/postfiatorg/postfiatl1v2/pull/571)) |
| The hash used for addresses and block roots: SHA3-384 today, which CNSA 2.0 does not list; it lists SHA-384 and SHA-512 | Move to SHA-384 at the reset, the only point where it can change | Open for mainnet reset decision |
| The SLH-DSA parameter set, and whether accounts can use it from the first block | SLH-DSA-256s, from the first block, as the spec proposes | **Decided & shipped:** Option D (`SLH-DSA-SHA2-256s` root + `ML-DSA-87` everyday keys) live from genesis on `postfiat-testnet-1` |
| Private payments: rebuild their proofs for ML-DSA-87, or keep ML-DSA-65 there as a stated exception | Decide from the cost in the spec | Open |
| One parameters file for the first block | Yes, as milestone 11 recommends | Live on `postfiat-testnet-1` |
| Who signs off the cryptography in the signatures spec | A named person outside the authoring session. The harness score checks the writing, not the cryptography | Open |
| The budgets in sections 2 to 4 | The proposals in each section | Open (re-evaluating after persistent validator links land) |
| The wait before validators skip a proposer that is off, 32 s today | Keep until the six-machine runs show a shorter value is safe | Open |
| The machine provider | Any provider that allows 25 machines in different places | **Vultr** hosts the 6 live `postfiat-testnet-1` validators; 12/16/25-machine WAN runs next |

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

**Current state (8 December 2026).** Option D post-quantum root/everyday accounts (`SLH-DSA-SHA2-256s` root + `ML-DSA-87` everyday keys, 32-byte `pf<64-hex>` addresses) are merged on `main` ([#556](https://github.com/postfiatorg/postfiatl1v2/pull/556), [#567](https://github.com/postfiatorg/postfiatl1v2/pull/567), [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568), [#596](https://github.com/postfiatorg/postfiatl1v2/pull/596)) and live on `postfiat-testnet-1` across 6 Vultr validators. Option D `wallet_wasm` keygen, appoint, and signing bindings merged in [#616](https://github.com/postfiatorg/postfiatl1v2/pull/616) (`769ccea41`), Solana bridge v3 32-byte root-account recipient support merged in [#571](https://github.com/postfiatorg/postfiatl1v2/pull/571), and Task Node cut over in [`tasknode#512`](https://github.com/postfiatorg/tasknode/pull/512) (with 5 PFT starter faucet and live Solana mainnet `PFSOLRC2` `USDC -> PFUSDC` deposit proven on-chain). Validator transport links still need ML-DSA-87 signing (link hardening drafts [#603](https://github.com/postfiatorg/postfiatl1v2/pull/603), [#605](https://github.com/postfiatorg/postfiatl1v2/pull/605), [#606](https://github.com/postfiatorg/postfiatl1v2/pull/606)), and the signed release channel keyset has not yet rotated off `ML-DSA-65`.

*(Historical 2 December baseline: `bb28e8cef` accepted `ML-DSA-65` only.)*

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
- [x] **[first block]** The scheme is part of the address / Option D 32-byte `pf<64-hex>` root-account format ([#556](https://github.com/postfiatorg/postfiatl1v2/pull/556), [#567](https://github.com/postfiatorg/postfiatl1v2/pull/567), [#571](https://github.com/postfiatorg/postfiatl1v2/pull/571)).
- [x] **[first block]** ML-DSA-87 verifies in the node (and compact-vote bridge proofs updated in [#586](https://github.com/postfiatorg/postfiatl1v2/pull/586), [#608](https://github.com/postfiatorg/postfiatl1v2/pull/608); release prover deploy pending).
- [x] **[first block]** SLH-DSA (`SLH-DSA-SHA2-256s` root keys) verifies in the node for account root/appoint transactions ([#556](https://github.com/postfiatorg/postfiatl1v2/pull/556), [#567](https://github.com/postfiatorg/postfiatl1v2/pull/567), [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568)).
- [ ] **[after]** A tested way for an account to change scheme without moving funds.
- [ ] **[first block]** A tested way for a validator to change its key.
- [ ] **[first block]** Fees charge for the real size and checking cost of each scheme.
- [x] **[first block]** Wallet, browser wallet (`wallet_wasm` [#616](https://github.com/postfiatorg/postfiatl1v2/pull/616), Task Node [`tasknode#512`](https://github.com/postfiatorg/tasknode/pull/512)) and command line create keys and sign with Option D `SLH-DSA-SHA2-256s` root + `ML-DSA-87` everyday keys.
- [x] **[first block]** The first block's settings list the allowed schemes (`postfiat-testnet-1` genesis).
- [ ] **[first block]** The spec sets out what validators fall back to if lattices weaken, with the byte cost of each option.
- [ ] **[first block]** Every other place that still uses older cryptography is listed in the spec with a decision for each.

## 2. Latency and jitter

Task: `task_4b14803a9d2242db987c0c16739856f7` (the performance validation plan covers sections 2 to 4). Owner of the live faults: Domagoj.

**What is measured (8 December 2026, Option D root-key + keyed-ledger profile at `999cfb821`, [#610](https://github.com/postfiatorg/postfiatl1v2/pull/610)).** Autonomous `transport-validator-node` runs with `--heartbeat-ms 5000` (empty heartbeat blocks, no operator commands):

| Measure | Value | Where |
| --- | --- | --- |
| 6-validator autonomous WAN soak (61 min) | **164 blocks**, 0 stalls, 0 view changes, 0 restarts, all 6 on tip 164 | 6 DigitalOcean `s-4vcpu-8gb` machines (2 NY, 2 AMS, 2 SGP), #610 |
| 7-validator autonomous WAN soak (30 min) | Blocks committed continuously, all 7 in agreement | Same 6 machines + 1 in AMS, #610 |
| WAN round time (`round_ms`, 6 validators) | **15.6 s median** (15,645 ms; p10 14,442 ms / p90 17,410 ms) | 6 machines (NY/AMS/SGP), #610 |
| Link handshake (`postfiat-validator-session-mlkem1024-v1`, 820 sessions) | **9.8 s median** (9,799 ms; ~62 KB hello + ~62 KB reply), reopened almost every round due to 10 s idle close | 6 machines (NY/AMS/SGP), #610 |
| Computed WAN round without link reopen | **~5.7 s** (keeping links open across rounds is the immediate next fix) | Derived from #610 |
| 6-validator single-machine round (15.5 min, 84 blocks) | **5.1 s median** (5,098 ms; p10 3,783 ms / p90 6,152 ms) | One 16-vCPU server, #610 |

**Historical baseline (2 December 2026, ML-DSA-65 at `bb28e8cef`).** "Time to make a block" is the time from proposal to a finished certificate in the benchmark. It is not the gap between blocks; the hourly figures in section 4 assume one block every 3 seconds.

| Measure | Value | Where |
| --- | --- | --- |
| Time to make a block, 6 validators | 0.44 s median, 0.58 s at the 95th percentile | One machine, #356 |
| Time to make a block, 25 validators | 1.40 s median, 2.05 s at the 95th percentile | One machine, #356 |
| Round, through the wallet proxy | 1.9 s median | Six machines on three continents, 2 December |
| Transfer, through the wallet proxy | 3.6 s median | Same |
| Proposer switched off: time to the next block | 32 to 33 s, 10 of 10 runs | Same |
| Proposer switched off: client wait through the proxy | 85 to 96 s in 4 of 10 runs | Same |

**What is not known yet on `postfiat-testnet-1`.** WAN round and confirmation latency after validator links stay open across rounds (removing the 9.8 s handshake reopen), under real payment traffic, and at 12/16/25 separate machines. Keyed-ledger lock ordering is merged ([#593](https://github.com/postfiatorg/postfiatl1v2/pull/593), [#602](https://github.com/postfiatorg/postfiatl1v2/pull/602)), while cold-start store-writer recovery ([#613](https://github.com/postfiatorg/postfiatl1v2/pull/613)), FastPay vote-order/fence fixes ([#601](https://github.com/postfiatorg/postfiatl1v2/pull/601)), and validator link hardening ([#603](https://github.com/postfiatorg/postfiatl1v2/pull/603), [#605](https://github.com/postfiatorg/postfiatl1v2/pull/605), [#606](https://github.com/postfiatorg/postfiatl1v2/pull/606)) remain open drafts.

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

- [x] **[first block]** A compact vote format: signature in binary, public key looked up from the validator list and not sent — height-gated compact consensus certificates merged in [#547](https://github.com/postfiatorg/postfiatl1v2/pull/547) (pre-signature refusal tests [#579](https://github.com/postfiatorg/postfiatl1v2/pull/579)), active on `postfiat-testnet-1`; bridge proof compact-vote updates merged in [#586](https://github.com/postfiatorg/postfiatl1v2/pull/586) & [#608](https://github.com/postfiatorg/postfiatl1v2/pull/608) with lane export identity recorded in [#599](https://github.com/postfiatorg/postfiatl1v2/pull/599).
- [x] **[first block]** Tooling to account for every byte of a block from a live data folder (`block-byte-account`, [#584](https://github.com/postfiatorg/postfiatl1v2/pull/584)); 25-validator WAN byte accounting still to run.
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

- [x] **[first block]** The plan is written: what is measured, on which machines, at which sizes, and what passes ([#504](https://github.com/postfiatorg/postfiatl1v2/pull/504); validator set size spec updates in [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573)).
- [x] **[first block]** A provider that allows >10 machines (Vultr hosts the 6 live `postfiat-testnet-1` validators; 6- and 7-machine WAN runs completed in [#610](https://github.com/postfiatorg/postfiatl1v2/pull/610)).
- [ ] **[first block]** Baseline at 6, 12, 16 and 25 validators on separate machines in different places (6 and 7 validators completed on the Option D / keyed-ledger profile in [#610](https://github.com/postfiatorg/postfiatl1v2/pull/610); 12, 16 and 25 remain, plus compact FastPay recovery filing for 25 validators / 64 inputs in draft [#604](https://github.com/postfiatorg/postfiatl1v2/pull/604)).
- [ ] **[first block]** Re-run multi-machine baselines after keeping validator links open across rounds (removing the 9.8 s link-reopen cost from the 15.6 s median round in [#610](https://github.com/postfiatorg/postfiatl1v2/pull/610)).
- [ ] **[first block]** Find where the proposer's time goes at 25 validators, on a machine with a core for every validator. It is 2.62 s of a 3 s gap on ML-DSA-65, and ML-DSA-87 costs more to check, so this is the number most likely to break.
- [ ] **[live]** One sender can submit many transfers at once without 49 of 50 being refused.
- [ ] **[first block]** Every budget holds at 16 validators on separate machines (the gate of STEP 5). The runs at 25 show the margin and do not gate.
- [ ] **[after]** The runs repeat on every release, so a slowdown is seen when it is introduced.
- [ ] **[first block]** Budget set by Alex. Proposed, at 16 validators on separate machines: the time to make a block is under 1.5 s at the 95th percentile, so half of the 3-second gap is spare.
