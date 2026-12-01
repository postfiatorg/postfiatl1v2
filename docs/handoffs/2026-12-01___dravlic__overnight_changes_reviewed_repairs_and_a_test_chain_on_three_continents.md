# Overnight changes reviewed, repairs, and a test chain on three continents

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-01 UTC

## BLUF

I worked from the [1 December brief](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/HANDOFF-2026-12-01.md). **Every change merged into `main` overnight had two independent reads**, each by a different model, and most findings were shown by a failing test. Nothing lets two honest validators finalise different blocks. There were five serious problems, all in rare cases and none reachable on devnet-2 today: a returning validator cannot pull across a key rotation; one slow peer can hold catch-up; moving back to an older release can reopen FastPay double signing; two pending registry updates stop the chain at activation; one key can count as several governance signers. Each finding is a comment on its pull request. The repairs are ten pull requests (#400 to #409), each with a failing test first and a second read; #400, #404, #405 and #407 are merged. **A test chain on six rented machines in America, Europe and Asia** gives about 2 s per block, set by distance; 4 CPU / 8 GB changed nothing. With one validator off it keeps going only when the wallet proxy's route is warm. **#374 on the same machines** does not yet keep the chain going with one validator off (1 of 4 runs through the proxy); details on #374. **The live chain's 9 s per block** is spent inside the live machines (building and applying a block take 1 to 4 s each there, 0.03 s on the test machines). A ready-for-production gate is proposed in [#398](https://github.com/postfiatorg/postfiatl1v2/pull/398). Nothing on a validator was changed.

## Current state

**The chain:** devnet-2 at height 2252, six validators, untouched (read through the public read server at 12:15 UTC: state root `7d8add88b778b8a7…`). `main` is at `5b024a800`; its long test is green again (rust-ci passed on `659d4328e` and `6814cbc97`).

**The overnight merges, read twice each** (a comment on each pull request):

| Pull request | Result | Serious | Medium | Repairs |
| --- | --- | --- | --- | --- |
| #387 skip rounds | fine as merged | 0 | 0 | none needed |
| #377 one validator down | needs follow-up | 2 | 2 | #405 (merged), #406, #408, #409, script #407 (merged) |
| #386 governance quorum, with #389 and #365 | needs follow-up | 3 | 1 | #401, #402, #403, #404 (merged) |
| #364 separate signer | needs follow-up | 0 | 2 | not yet |
| #390 faucet removal | needs follow-up | 0 | 1 | not yet |
| #367 timeout fix, #369 Lean checker | needs follow-up | 0 | 3 | not yet |

**The repairs and where each stands:**

- [#400](https://github.com/postfiatorg/postfiatl1v2/pull/400), merged: the validator set change test failed when a pooled stream went stale on a slow runner (a third connection the test never accepted). With #397 (your side's repair of the replica read test; our #399 was the same repair and is closed), main's long test should be green.
- [#401](https://github.com/postfiatorg/postfiatl1v2/pull/401): a registry update is refused while another is pending, admitted only if it projects onto the current registry with the activation code's own checks, and at most 100,000 blocks ahead. Two reads plus a confirming read: fine to merge. Merging once its hosted checks pass (main merged in and the proof input inventory re-pinned for `execution_actions.rs`).
- [#402](https://github.com/postfiatorg/postfiatl1v2/pull/402): node FastPay lock records in a format older releases refuse, kept through snapshot export and import. Confirming read: fine to merge. Merging once its hosted checks pass.
- [#403](https://github.com/postfiatorg/postfiatl1v2/pull/403): each public key counted once in a governance quorum, including Cobalt. Not ready: the confirming read found that a `validator_set` amendment and a key rotation, in one batch or across blocks with the rotation pending, can still end with two active ids on one key, because each is projected alone. A third round that checks the combined active set with pending updates was running at the close.
- [#404](https://github.com/postfiatorg/postfiatl1v2/pull/404), merged: FastPay committee health counts only active validators.
- [#405](https://github.com/postfiatorg/postfiatl1v2/pull/405), merged: a returning validator verifies and applies each pulled block against the registry in force at that block, so it can pull across a key rotation or an admission.
- [#406](https://github.com/postfiatorg/postfiatl1v2/pull/406): one deadline per catch-up request through dial, write and reads, sized for a 3 MiB answer at 128 KiB/s; the window halves on a deadline. Confirming read: fine after bounding the resolver threads that outlive their deadline; that commit was being added at the close.
- [#407](https://github.com/postfiatorg/postfiatl1v2/pull/407), merged: `scripts/one-validator-off-local-check` works without a faucet key in the validator folder.
- [#408](https://github.com/postfiatorg/postfiatl1v2/pull/408): a validator is called stranded only when f + 1 distinct active validators agree, f from the active set. Confirming read: fine to merge as it is; merging once its hosted checks pass.
- [#409](https://github.com/postfiatorg/postfiatl1v2/pull/409): catch-up keeps only requested archives, staged per window within a budget. Confirming read: fine after clearing stage folders left by an earlier process; that commit was being added at the close.

**Your open changes, read before merge:** [#374](https://github.com/postfiatorg/postfiatl1v2/pull/374) by reading: fine to merge, with four points before the switch to `transport-validator-node` (the loop can die while the process keeps serving; vote request files are never deleted; private actions never finalise while the loop runs; a proposer-only size cap); **on real machines it does not yet keep the chain going with one validator off** (see below). [#371](https://github.com/postfiatorg/postfiatl1v2/pull/371): fine to merge, two points before any chain turns the clock on (the f+1 rule counts blocks, not proposers; an attendance vote is sent once and can be lost). #391 and #366 were merged on your side this morning without our read.

**Task Node #489, #490, #487, #491** (your brief: "with the founder"; read by me, not run; a comment on each): nothing serious. #489: a burn before the new-chain account exists and a double mint are both blocked, migration 178 is safe; one decision: an unclassified mint error (and image_digest_unavailable) counts as transient and does not stop the next burn. #490: not a pure no-op before activation: the facility cash-in path changes from floor to ceil now; confirm the chain rounds up there. #487 and #491: merge one, rebase the other; before deploying, check the live keyset (exactly four fields per observer, whole numbers); a wrong setting fails closed and also stops bindings and the dashboard.

**Test chain on rented machines** (six machines: New York, San Francisco, Amsterdam, Frankfurt, Singapore, Bangalore; `main` at 3bd944ed4 with the separate signer; scripts in the work server's `~/l1v2-testnet/`; the machines are deleted between runs):

| Measure | 2 CPU / 4 GB | 4 CPU / 8 GB |
| --- | --- | --- |
| Proposer's round, median | 2.02 s | 1.98 s |
| Submit to final through the proxy, median | 2.72 s | 2.80 s |
| One validator off, last block under 10 s before | kept going 6 of 6 | kept going 5 of 5 |
| One validator off, last block over 10 s before | stalled 7 of 7 | stalled 5 of 5 |
| Disk per block (from genesis) | 0.97 MB | 0.94 MB |
| CPU per block per validator | 0.19 to 0.26 s | 0.18 to 0.28 s |

- The round follows the distance to the proposer's fourth-closest peer: about 4.4 round trips per vote phase (likely a new connection per request; not proven).
- **One validator off on `main`:** the validators skip the missing one when asked (15 to 17 blocks a minute at view 1), and a returning validator is back in step in about 5 s. The proxy stalls the chain when its route cache is cold: "deterministic proposer ... is not in the converged majority" (`wallet-proxy/rpc-routing.js:804-832`), with no view change tried. On devnet-2, with sparse traffic, that is the normal case.
- **#374 (head a385c748) on the same machines**, a new chain with the heartbeat at height 1, `transport-validator-node`, the proxy forwarding only: the heartbeat works; the round is the same 2.0 s but a transfer takes 4.5 s through the proxy; with one validator off, blocks came through the proxy in 1 of 4 runs, the first block 49 to 283 s after the switch-off; the proxy's upstream validator hit `storage_writer_busy` while its rpc-serve held waiting finality submits; the proxy's 30 s timeout equals the view-0 timeout; one sender's 16 transfers went into 16 blocks. Written on #374.
- Tool findings for a chain on separate machines: the unit stager refuses public addresses; no command sets a validator's identity in a copied data folder; the transport refuses a public bind (plaintext; a DNAT was used); `tx-latency-benchmark` assumes one machine; the staged units need a signed deployment manifest; **the genesis hash does not commit to the validator keys or the funded account** (two chains with one chain id share it; `crates/execution/src/tx_hashing.rs:55-58`); the proxy's default fleet is the work server's live forwards.

**Where the live 9 s go** (read only: validator-1's own `rpc-finality-round.json` timings, 20 to 28 November): proposal 1.0 to 3.6 s, local apply 0.5 to 3.8 s, local vote 0.3 to 2.1 s, setup 0.5 to 1.2 s, post-apply status 0.5 to 1.0 s; the same steps take about 0.03 s on the test machines of the same size. The rounds grew from about 7.6 s (20 November) to 13 to 18 s (28 November). The machine has swap in use, one node process at about 1 GB and 29 % CPU on average, and a 4.1 GB data folder. Which part grows is not settled.

**Docs:** [#410](https://github.com/postfiatorg/postfiatl1v2/pull/410), 20 pages the merges made wrong (status pages, the faucet and signer pages, the committee and quorum runbooks). Merged. `request_faucet_pft()` and `pftl-transfer.py faucet` still read `<data_dir>/faucet_key.json` and fail on new chains (a code change).

**The 24-hour outside rehearsal** (from 30 November): the chain made 193 blocks overnight; all three followers ended in step at 2252; one ran out of memory for about two hours on a machine shared with an old validator and recovered by itself. The three machines are emptied; the old validators were not touched.

**Ready-for-production gate** ([#398](https://github.com/postfiatorg/postfiatl1v2/pull/398), a draft, from our meeting of 30 November): ten properties that must never fail, how each is shown (Lean proof, machine check, real machines) and where it stands, a stop rule for reviews, an outside audit of the core, a time at scale.

**The receipt paper** (`docs/security/two-key-validator-receipt-research-spec.md`, branch `research/two-key-validator-receipt-20261130`, head fc56c84c): proofs re-derived twice by an independent reader (the second round found nothing), a final read (seven corrections of status and wording, made; claims and proofs unchanged), and the Text Improvement Harness gate passed: average 89.1 (88.8, 87.4, 91.2). Open: a machine check of the encoding lemmas. Not a pull request yet.

**Devnet:** not touched (one read-only look at validator-1's round timings). **Task Node:** substantial steps through the lifecycle; one fix round could not reach Task Node ("explicit model/provider pair `gpt-6.1-terra` + `claude-plan` is incompatible") and went on without it.

## Next decision or action

1. Merge the repairs as their reads and checks pass: #401, #402 and #408 when their hosted checks pass; #406 and #409 after their last commit and its read; #403 after its third round and its read.
2. The remaining follow-ups, each a pull request with a failing test first: #364 (an unchecked FastSwap cancel vote frees objects; `lower-marks` at the committed height), #390 (release `transfer` still falls back to the data-folder key; plain `init` loses the supply), #367/#369 (the general liveness theorem, a non-vacuity example, statement fingerprints in the Lean checker).
3. #374 on real machines again once its points are addressed; then the 16-validator run (the rented account allows 10 machines today; 20 is requested).
4. Time proposal and apply on a copy of a live store on a test machine, to find what grew on the live validators.
5. Yours: whether a pending registry update needs a cancellation action (#401); a key shared by three or more ids cannot be cleared one rotation at a time (#403); whether a FastPay committee that loses more than its spare mid-window should be replaceable early (#365); the three questions in #398.
6. Open from 30 November: a signed release from `main` (the real outside test waits on it); a third hosting company for observer 3 (the rented account can host it if you want).
7. One item I will tell you directly.

## References

- [1 December brief](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/HANDOFF-2026-12-01.md), [Network scaling and expanded testing](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/11-network-scaling-and-expanded-testing.md), [Scaling work](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/11-scaling-work.md).
- Review comments: #377, #386, #364, #390, #367, #369, #374 (two), #371. Repairs: #400 to #409. Docs: #410. Gate: #398.
- [30 November handoff](2026-11-30___dravlic__outside_follower_path_read_servers_and_import_fix.md).

## End of session (13:25 UTC)

- Merged after the handoff above: [#402](https://github.com/postfiatorg/postfiatl1v2/pull/402) (node FastPay locks in a format older releases refuse). Merged today in all: #400, #402, #404, #405, #407, #410 and this handoff.
- [#408](https://github.com/postfiatorg/postfiatl1v2/pull/408) passed both reads and every hosted check, but now conflicts with `main` in `crates/node/src/validator_catch_up.rs`; `main` is being merged into it and it merges once its checks pass again. [#401](https://github.com/postfiatorg/postfiatl1v2/pull/401) merges once its last checks finish.
- The last commits are pushed and not read by a second reader yet; please do not merge before that read, which is the first step tomorrow: [#403](https://github.com/postfiatorg/postfiatl1v2/pull/403) `c2631938e` (the combined active set of amendments and pending registry updates is checked at admission; the live replay passes all 2,252 blocks), [#406](https://github.com/postfiatorg/postfiatl1v2/pull/406) `7e4822290` (bounded resolver threads), [#409](https://github.com/postfiatorg/postfiatl1v2/pull/409) `fb4285ca4` (stage folders cleared at start).
- `main`'s long test passed on `659d4328e` and `6814cbc97`.
- One validator down on today's setup: the stop comes from the wallet proxy, not the validators. The simple fix (go straight to the view change when the expected proposer is missing, about half a day with a test) is written on [#357](https://github.com/postfiatorg/postfiatl1v2/issues/357#issuecomment-7314540322). Take it if you want; otherwise I do it tomorrow and rerun the six-machine test.
