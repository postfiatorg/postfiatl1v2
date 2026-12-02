# Before the chain reset: what is closed, what is open

> **Status:** for the meeting of 1 December 2026. Built from Domagoj's [1 December handoff](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/handoffs/2026-12-01___dravlic__overnight_changes_reviewed_repairs_and_a_test_chain_on_three_continents.md), the pull requests on GitHub at 15:00 UTC, the code on `main` at `ba39bd9fa`, and Anthropic's four lattice papers. It lines up with milestone 11, [Network scaling and expanded testing](11-network-scaling-and-expanded-testing.md).

## Discussion Points and Decisions

Tick each one as it is settled. The first option is the recommendation.

- [x] **1. Signature schemes on the new chain.** Today the code accepts ML-DSA-65 and nothing else.
  - **Decided 2 December: ML-DSA-87 by default, SLH-DSA as the second scheme, for accounts.** ML-DSA-87 is the level CNSA 2.0 names. SLH-DSA is hash-based and outside CNSA 2.0; it is for accounts that sign rarely, such as the treasury and issuers, and it is the fallback. The rules are in the [signatures spec](https://github.com/postfiatorg/postfiatl1v2/pull/480); the work is on [Network P0s](12-network-p0s.md).
  - Proposed in the spec, not yet decided: ML-DSA-87 for every role that signs today (validators, governance, fast payments, release signing, observers); the SLH-DSA-256s parameter set; SLH-DSA open to accounts from the first block; no validator vote signed with both, which would be 37 KB a vote against 7 KB.
  - Still open: whether validators get a path that does not rest on lattices.

- [ ] **2. Address length.** Today 20 bytes, which gives 80 bits against a quantum search.
  - **Recommended: 32 bytes, with the signature scheme folded into the address.** It can only be changed at a reset.
  - Option: keep 20 bytes. Shorter to read and type. Below the strength the signatures claim; ML-DSA-87 is the highest level, category 5.

- [ ] **3. One place for the first block's settings.** Today two chains with the same name share a first-block hash, even with different validators and balances.
  - **Recommended: one signed parameters file, hashed whole into the first block:** name, supply, validator keys, starting balances, every feature switch, signature schemes, timing.
  - Option: only add the validator keys and the funded account to the hash. Smaller. Leaves the switches and timing scattered.

- [x] **4. The wallet proxy.** This is what still stops the chain when one validator is down.
  - **Decided 1 December: the proper fix.** Validators make blocks and skip a dead proposer themselves; the proxy only forwards. It is a placeholder in milestone 11, [section 1a](11-network-scaling-and-expanded-testing.md), with what "done" means. It comes before the reset.
  - Not chosen: the small fix inside the proxy. It would stop the stall and leave the chain depending on one web service.

- [ ] **5. The issuer key on the new chain.** The current key sat on six internet-facing machines from July to November.
  - **Recommended: a fresh key that has never been on a validator,** held with the separate signer or offline.
  - Option: carry the current key over. No work. Treats an exposed key as clean.

- [ ] **6. The fast payment take-back fix (#366).** It is merged behind a switch, and one hole is still open.
  - **Recommended: leave it switched off at the reset** until the hole is closed and Domagoj has read it. Write that down.
  - Option: switch it on at block 1. Closes the main attack. Leaves the known hole live.
  - Option: start the new chain with fast payments off.

- [ ] **7. What size the chain is proven at before the reset.**
  - **Recommended: six on real machines for the reset; 16 before any outsider votes.** As already decided.
  - Option: 16 before the reset as well. Stronger. Waits on a larger rented account.

- [ ] **8. The live slowdown.** Rounds went from 7.6 s to 13 to 18 s in a week and the cause is not found.
  - **Recommended: find it before the reset,** by timing a copy of a live store on a test machine. Whatever grows may grow on the new chain too.
  - Option: reset first. The new chain starts small and fast, and the cause comes back later.

- [ ] **9. A pending registry change (#401).** Two pending changes stop the chain.
  - **Recommended: refuse a second change while one is pending, and add a way to cancel one.** Domagoj's proposal.
  - Option: refuse only, with no cancel. A wrong pending change then has to run its course.

- [ ] **10. One key shared by several validators (#403).**
  - **Recommended: count each key once, and refuse any change that leaves two active validators on one key.**
  - Option: allow it and count once. A key shared by three or more cannot then be cleared one step at a time.

- [ ] **11. A fast payment signing set that loses its spare mid-window (#365).**
  - **Recommended: let governance replace it early, with a quorum.** Otherwise one more failure stops fast payments until the window ends.
  - Option: no early replacement. Simpler rule. Accepts the stall.

- [ ] **12. The ready-for-production gate ([#398](https://github.com/postfiatorg/postfiatl1v2/pull/398)).**
  - **Recommended: adopt it as the bar for the reset,** with its ten properties and its outside audit of the core.
  - Option: adopt the ten properties and leave the outside audit for after the reset.

- [ ] **13. Pull requests merged without a second read (#366, #391).**
  - **Recommended: Domagoj reads both now; nothing is activated until he has.**
  - Option: accept them as merged.

## One screen

| # | Problem | Where it stands |
| --- | --- | --- |
| 1 | NAVCoin issuer key kept on validators | **Closed on the live machines.** Code fix merged. One decision left. |
| 2 | One validator down stops the chain | **Fixed in the validators. Still stops through the wallet proxy.** The proper fix is decided and not yet working on real machines. |
| 3 | Block time swings between 2 and 9 seconds | **Half explained.** 2 s is distance. 9 s is our live machines. The cause on the live machines is not found. |
| 4 | Other serious faults, found with the Lean work and the reviews | **Eight fixed and merged. Five repairs still open.** |
| 5 | Anthropic's lattice papers | **No break of our signatures.** Decided 2 December: ML-DSA-87 by default, SLH-DSA for accounts. Address length still open. |
| 6 | Chain name and supply fixed in the wrong place | **Supply fixed in code. Name was never hard-coded.** The first block still does not pin everything it should. |

```mermaid
flowchart LR
    A[Validators drive the chain<br/>proxy only forwards] --> B[One validator off<br/>passes on six real machines]
    C[Repairs #401 #403<br/>#406 #408 #409] --> B
    B --> D[16 validators<br/>on real machines]
    E[Find the live<br/>slowdown] --> D
    F[First block pins<br/>keys, balances, switches] --> G[Rehearsal reset]
    H[Second signature<br/>family chosen] --> G
    D --> G
    G --> R((Chain reset))
```

## 1. NAVCoin issuer key on validators

**What was wrong.** The key that issues B24 and the NAVCoins sat in every validator's folder: 72 copies across six machines. A test command printed it.

**Now.**

- Removed from all six validators on 30 November. Two sealed copies remain on the operator machine.
- New chains no longer write a spendable key into a validator's folder, and the `faucet` command is gone from release builds ([#390](https://github.com/postfiatorg/postfiatl1v2/pull/390), merged).

**Still open.**

- Release `transfer` still falls back to the key in the data folder, and plain `init` loses the supply setting. Domagoj's follow-up to #390.
- `request_faucet_pft()` and `pftl-transfer.py faucet` still look for the old file and fail on a new chain.
- [#379](https://github.com/postfiatorg/postfiatl1v2/pull/379), the B24 job's move to the sealed key, is unmerged and conflicts with `main`.

**Decide.** The key sat on six internet-facing machines from July to November. On the new chain the issuer of B24 and the NAVCoins should be a fresh key that never touched a validator.

## 2. One validator down stops the chain

Three separate causes were found. Two are fixed.

| Cause | Fix | State |
| --- | --- | --- |
| A proposer waited for every validator to have the last block | [#377](https://github.com/postfiatorg/postfiatl1v2/pull/377) | Merged. Repairs open: #406, #408, #409. |
| A skip round re-checked every certificate since the chain began: 40 s at block 1,640 against a 20 s deadline | [#387](https://github.com/postfiatorg/postfiatl1v2/pull/387) | Merged. Read twice, nothing found. |
| The wallet proxy gives up when the next proposer is missing | [#415](https://github.com/postfiatorg/postfiatl1v2/pull/415), or Domagoj's simple fix on [#357](https://github.com/postfiatorg/postfiatl1v2/issues/357) | **Open.** |

**Domagoj's test on six rented machines in America, Europe and Asia, one validator switched off:**

| Setup | Result |
| --- | --- |
| `main`, proxy route warm (last block under 10 s ago) | Kept going, 11 of 11 |
| `main`, proxy route cold (last block over 10 s ago) | **Stalled, 12 of 12** |
| #374, validators drive themselves | Blocks came in **1 of 4** runs |

The validators themselves do skip the missing one, 15 to 17 blocks a minute, and a returning validator is back in step in about 5 seconds. The stop comes from the proxy. On the live chain, with little traffic, the route is always cold.

**Before the reset.**

1. Make the validator loop carry the chain on real machines: fix what Domagoj found on #374 and rerun. Pass means 10 of 10 with one validator off and the chain idle beforehand.
2. Reduce the proxy to forwarding (#415), and show the chain keeps going with the proxy switched off.
3. Merge the catch-up repairs #406, #408, #409 after their second read.

## 3. Block time: 2 seconds or 9 seconds

These are two different things.

**2 seconds is the floor on a spread-out chain.** On the rented machines the proposer's round took 2.0 s, and going from 2 processors and 4 GB to 4 and 8 GB changed nothing. The time follows the distance to the proposer's fourth-closest peer: about 4.4 round trips for each vote phase. That count is high. The likely cause is a new connection for every request. Not proven.

**9 seconds is our live machines.** Read from validator-1's own records, 20 to 28 November:

| Step | Live validator | Test machine, same size |
| --- | --- | --- |
| Build the proposal | 1.0 to 3.6 s | about 0.03 s |
| Apply the block | 0.5 to 3.8 s | about 0.03 s |
| Local vote | 0.3 to 2.1 s | about 0.03 s |
| Set-up and status read | 1.0 to 2.2 s | about 0.03 s |

It is getting worse: rounds went from about 7.6 s on 20 November to 13 to 18 s on 28 November. The machine has swap in use and a 4.1 GB data folder. **Which part grows is not settled.**

Disk grows by about 0.95 MB per block.

**Before the reset.**

1. Time proposal and apply on a copy of a live store on a test machine. This says whether the cause is the store's size, the machine, or leftover files.
2. Prove or fix the 4.4 round trips. Reused connections should cut the 2 s floor.
3. Then the 16-validator run. The rented account allows 10 machines today; 20 is requested.

## 4. Other serious faults

None is reachable by an outsider today: all six validators are ours. Every one was found by reading or by a review, not in production.

| Fault | Found by | Fix | State |
| --- | --- | --- | --- |
| A certified fast payment could be cancelled by the payer | Lean work | [#366](https://github.com/postfiatorg/postfiatl1v2/pull/366) | Merged behind a switch. **Not safe to switch on.** Merged without Domagoj's read. |
| A faulty proposer could leave a block height stuck | Lean work | [#367](https://github.com/postfiatorg/postfiatl1v2/pull/367) | Merged behind a switch. Three medium follow-ups. |
| NAVCoin rounding took a millionth of a USDC too much per redemption | Lean work | [#368](https://github.com/postfiatorg/postfiatl1v2/pull/368) | Merged behind a switch. |
| One validator alone could change any governance setting | Review | [#386](https://github.com/postfiatorg/postfiatl1v2/pull/386) | Merged. **Repair #403 open:** one key can still count as several signers. |
| Removing or suspending a validator stopped the chain | Review | #386, [#405](https://github.com/postfiatorg/postfiatl1v2/pull/405) | Merged. **Repair #401 open:** two pending registry changes stop the chain. |
| An honest validator could sign two conflicting fast payments across signing sets | Review | [#389](https://github.com/postfiatorg/postfiatl1v2/pull/389), [#402](https://github.com/postfiatorg/postfiatl1v2/pull/402) | Merged. #416 open. |
| A healthy but slow validator scored as offline | Domagoj | [#363](https://github.com/postfiatorg/postfiatl1v2/pull/363), [#385](https://github.com/postfiatorg/postfiatl1v2/pull/385), [#371](https://github.com/postfiatorg/postfiatl1v2/pull/371) | First two merged. #371 open; two points before the clock is switched on. |
| The code could only create a chain with 1,000 PFT | 30 November | [#391](https://github.com/postfiatorg/postfiatl1v2/pull/391) | Merged. Merged without Domagoj's read. |

**On the Lean work.** Four proof packages went in. Three of them found real faults in the Rust: fast payments, the consensus timeout, and NAVCoin rounding. The fourth, on the bridge contracts, found no fault in code; it recorded two hardening notes ([#372](https://github.com/postfiatorg/postfiatl1v2/issues/372), [#373](https://github.com/postfiatorg/postfiatl1v2/issues/373)). All four are hand-written models. Nothing ties them to the Rust or Solidity, and the live B24 contracts are not covered.

**Domagoj's verdict on the overnight merges:** every one had two independent reads. Nothing lets two honest validators finalise different blocks. Five serious problems in rare cases; repairs are #400 to #409, four merged.

## 5. Anthropic's lattice papers

I read the repository's description and the four abstracts. The repository holds four papers and their Lean proofs. It holds no timeline.

**What they say.**

| Paper | Result | Good or bad for us |
| --- | --- | --- |
| 1 | A quantum computer can solve the lattice problems behind ML-DSA and ML-KEM in quasi-polynomial time, for the structured ("module") lattices those schemes use. Before this, the known attacks on them were far slower. | **Bad in theory.** |
| 2, 3, 4 | Proofs that breaking plain lattice schemes is as hard as hard lattice problems, with better bounds than before. | Good. They strengthen the foundations for unstructured lattices. |

Paper 1's own words: the algorithms are "galactic". The running times are asymptotic "and the algorithms are not practical for the parameter sets of ML-KEM and ML-DSA".

**What it means.** Nobody can forge our signatures with this, with any quantum computer that could be built. What changed is the long-run picture. The structure that makes ML-DSA small and fast is now shown to be weaker, in theory, than an unstructured lattice. Attacks tend to improve once the first one exists.

**Where we stand.**

| Where | What we use | Depends on lattices |
| --- | --- | --- |
| Account signatures | ML-DSA-65 only today. New chain: ML-DSA-87 by default, SLH-DSA by choice. | Default yes; SLH-DSA no |
| Validator votes, governance, fast payments | ML-DSA-65 today. Proposed for the new chain: ML-DSA-87. | Yes |
| Validator link (parked, #370) | ML-KEM-768 with X25519. Below CNSA 2.0, which names ML-KEM-1024. | Yes |
| Private transfers (PFSH02 and PFSH03) | Hash-based proofs | No |
| Addresses | 20 bytes of a SHA3-384 hash of the public key. CNSA 2.0 lists SHA-384 and SHA-512, not SHA3-384. | No |

**The gap.** We are not flexible today. Every transaction carries a field naming its signature scheme, but the code accepts exactly one value. If ML-DSA weakens, there is no second scheme to move to, and no tested way for an account or a validator to move. Decided 2 December; see the [signatures spec](https://github.com/postfiatorg/postfiatl1v2/pull/480).

**Before the reset.** These cannot be added cleanly afterwards, because they touch the address and the transaction format.

1. **A second signature family that does not rest on lattices.** The standard one is SLH-DSA (hash-based, FIPS 205). At the highest level its signatures are 29.8 KB against 4.6 KB for ML-DSA-87, so it suits accounts that sign rarely, such as the treasury and issuers, not validator votes.
2. **The scheme is part of the address.** Today the address is a hash of the key alone, with no scheme in it.
3. **A tested way to change a key's scheme,** for an account and for a validator, without moving funds.
4. **Decide the address length.** 20 bytes gives 80 bits against a quantum search. ML-DSA-87 is category 5, the highest. 32 bytes would match.

None of this is a reason to delay the validator work. It is a reason not to cut the first block before the address format is settled.

## 6. Chain name, supply and the first block

**The name is not hard-coded.** It is a setting in the first block. What is true is that it can never change afterwards, because it is inside every signature. That is correct and should stay.

**The supply was hard-coded** at 1,000 PFT. It is now a first-block setting up to 100 billion (#391).

**What the first block fixes today:**

| Setting | Where it lives | Problem |
| --- | --- | --- |
| Chain name | First block | None |
| Supply | First block | Plain `init` drops it |
| Number of validators | First block | A count only |
| **Validator keys** | A separate registry file | **Not covered by the first block's hash** |
| **Who holds the starting balance** | Written at creation | **Not covered by the first block's hash** |
| Twelve feature switches, and more set by governance | First block, each optional | A new chain must remember to set every one |
| Signature scheme | Code | One scheme today. The new chain lists the allowed schemes in the parameters file |
| Address length and prefix | Code | Fixed |
| Heartbeat interval, late-vote window | Start-up flag; first block in #371 | Not in one place |

Domagoj's finding is the sharp one: **two chains with the same name share the same first-block hash,** even with different validators and different balances. Every signature is tied to that hash.

**A coherent structure.** One signed parameters file, hashed whole into the first block:

- Name and supply.
- The validator set with its keys.
- The starting balances, as one root hash. This is where the 100 billion and everyone's balance from the old network go.
- Every feature switch, stated, with "on from block 1" as the default for a new chain.
- The allowed signature schemes and the address format version.
- The timing settings: heartbeat, vote deadline, late-vote window.

**Before the reset.** Build that file and its check. Then run a full rehearsal reset from it, more than once, before the real one.

## What must be true before the reset

| # | Item | Milestone 11 section |
| --- | --- | --- |
| 1 | The chain runs without the proxy: one validator off, 10 of 10 on six real machines; proxy off, the chain keeps going | 1a |
| 2 | Repairs merged with a second read: #401, #403, #406, #408, #409, #416 | 1, 7.13, 7.14 |
| 3 | The live slowdown explained | 7.4 |
| 4 | 16 validators on real machines | 3 |
| 5 | The first block pins validator keys, balances and every switch | new |
| 6 | ML-DSA-87 and SLH-DSA-256s built, the scheme in the address, the address length decided | [Network P0s](12-network-p0s.md) |
| 7 | A fresh issuer key for B24 and the NAVCoins | 6 |
| 8 | The copy of balances and NFTs into the first block, rehearsed | 7.12 |
| 9 | Fast payment take-back fix made safe to switch on, or left off with that written down | 7.15 |
| 10 | A signed release, and the outside follower test | 5 |
| 11 | The ready-for-production gate agreed ([#398](https://github.com/postfiatorg/postfiatl1v2/pull/398)) | 6 |

## Not known

- Why the live validators are slow, and what is growing.
- Whether the 4.4 round trips per vote phase are new connections.
- Anything at 16 validators on real machines.
- Whether #374 can carry the chain alone.
- I did not read the lattice papers past their abstracts and the repository's own description. They run to 541 pages.
