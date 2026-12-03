# One validator off on six machines, and the overnight changes checked

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-02 UTC

## BLUF

**With one validator switched off, today's `main` keeps making blocks on its own: 10 of 10 runs on six machines across three continents** (yesterday's #374 alone: 1 of 4). Through the forward-only wallet proxy the client kept getting confirmations in 6 of 10 runs; in 4 it waited 85 to 96 s, caused by the proxy's FastPay route refresh holding each validator's database. Every change merged overnight has a comment with its read: most close yesterday's findings; three new medium problems (#415, #420, #423); #371's two points are still open. #366 and #391, merged without a second read, are now read twice each: #391 is fine for the reset with one follow-up; #366 is safe while switched off and not safe to switch on (the full reveal table, #376). #401 and #408 are merged. The docs for the overnight merges are in #462.

## Current state

**The chain:** devnet-2 untouched today. `main` is at `86ce9f3ed` plus later merges; rust-ci green on every finished run.

**Six machines, today's main** (DigitalOcean, 2 CPU / 4 GB, Amsterdam, Bangalore, Frankfurt, New York, San Francisco, Singapore; validators run `transport-validator-node` with the separate signer; heartbeat from block 1; the proxy forward-only with `RPC_FLEET`). Results on [#415](https://github.com/postfiatorg/postfiatl1v2/pull/415#issuecomment-7347829320):

| Test | Result |
| --- | --- |
| One validator off (next proposer), blocks on chain | 10 of 10; view 1 at 32 to 33 s; all six agree afterwards |
| One validator off, client confirmations through the proxy | 6 of 10; 4 runs waited 85 to 96 s |
| One validator off, no proxy | works, 7 blocks in the minute, 0 refused |
| Two off | stops, nothing lost, first block 30 s after one returns |
| Round / transfer through the proxy | 1.9 s / 3.6 s median |
| One sender, 50 at once | 1 finalised, 49 refused (`bad_sequence` across the round robin, and the proxy's caps) |

The machines are deleted. Scripts: `~/l1v2-testnet` on the work server (profile `main2`); report `~/.cache/testnet-do-main-20261202.md`.

**The overnight merges** (a comment on each):

| Pull request | Earlier findings | New |
| --- | --- | --- |
| #415 forward-only proxy | the proposer-route stall closed | medium: one waiting finality submit holds the proxy's only connection to that validator for up to 120 s and everything queues behind it; the proxy's 120 s equals the node's own wait |
| #419, #421, #428, #434, #414, #424 | #374's M2 and M3 closed, M1 and M4 partly; the burst point partly | minors (tip sidecar write errors ignored; false stall alarms on devnet-2 without `--heartbeat-seconds 0`; pending-pool resend) |
| #420, #423, #432, #416, #418 | #364's main point closed; #390's code points closed | medium (#420): the signer never releases a cancelled swap's coins; medium (#423): no check that a stage row's signer shape matches the host, so the runbook's default stage would take a key-file canary down |
| #426, #430 | #367 and #369 closed in the code | minor: two non-vacuity statements weaker than the README; main has no branch protection, so a changed pin needs no approval |
| #441, #459 | | minors: client-side loose roster fallbacks |
| #371 | M1 (f + 1 counts blocks) and M2 (attendance vote sent once) not addressed | gated; needed before a chain turns the block clock on |

**#366 and #391** (two independent reads each, comments on both): #366 is safe merged and switched off; not safe to switch on: the 4,096-entry reveal table is never pruned, so once full the payer can cancel a certified, unapplied payment with the voters' own attestations (#376); also split votes can freeze an object, cancels pause during signing-set overlaps, lock tables a snapshot rebuild loses, the web wallet sends no attestations (#378). One reader also notes that before activation a block can carry a decision request older binaries cannot read: upgrade every node before such a request is sent. #391: live chain unchanged, no overflow found, plain `init` keeps the supply; the exported WASM `parse_rpc_response` still rounds integers above 2^53.

**Our repairs:** #401 and #408 merged (every check passed; #408's one red job was an apt download failure in the browser tests). #403, #406 and #409 have `main` merged in locally on the work server (merge commits d32a97b44, 3ae28ce42, 229934911; tests pass); not pushed yet, their second read is next.

## Next decision or action

Ours, in this order:

1. #423's follow-up: preflight refuses a stage row whose signer shape does not match the host (promised on #423).
2. #371's two points: count distinct proposers in the f + 1 rule; resend attendance votes after every apply (promised on #371).
3. Push the main merges of #403, #406, #409, their second read, then merge.
4. #415's follow-up: a separate connection for finality submits, a timeout above the node's wait, and the FastPay route refresh's load on the validators' database; then the six machines again.
5. The live slowdown: replay the live chain on a machine of the live size, JSON storage against the database (not started today).
6. The receipt paper's machine check of its encoding lemmas.

Only on your side (first asked):

- The work server's GitHub sign-in (2026-11-23): every push still goes through my laptop.
- A release from `main` signed with your keys (2026-11-30): the real outside test waits on it.
- The password for the map (2026-12-02).
- #366's switch stays off until #376 is closed; branch protection on `main` (required review, the Lean job as a required check) is your setting (2026-12-02).
- #398's three questions (2026-12-01).

## References

- Six machines: [#415 comment](https://github.com/postfiatorg/postfiatl1v2/pull/415#issuecomment-7347829320)
- #366: [comment](https://github.com/postfiatorg/postfiatl1v2/pull/366#issuecomment-7340520129); #391: [comment](https://github.com/postfiatorg/postfiatl1v2/pull/391#issuecomment-7340558702)
- Docs: [#462](https://github.com/postfiatorg/postfiatl1v2/pull/462)

## End of session (15:20 UTC)

**A lead on the live slowdown.** Replaying the live chain on a machine of the live size (2 CPU / 4 GB) and reading the code shows the per-block cost grows with one table:

- The ledger is stored as one JSON record (redb since height 930, `transactional.rs:1238-1246`, written whole at `:3958`). Every apply decodes it several times (`batch_snapshot.rs:651, 718`; `fastpay_recovery_node.rs:1290`), the state root hashes all of it (`state_commitment.rs:35-107`, fences at `:1836-1842`), and every commit rewrites it whole (`storage_commit.rs:3174`).
- `fastpay_version_fences` is never pruned (pushes at `transactional.rs:5325, 5464`; no removal anywhere): 43 fences at height 1915, 777 at 2059, about 53 KB each, 41.6 MB of the 49.6 MB ledger.
- Measured: one whole-ledger decode (`status`) takes 0.03 s at 22 fences and 0.7 to 1.0 s at 799; an apply on a copy with 799 fences spends about 0.7 s more before execution starts. The replay's apply time rose from 316 to 1128 ms over the first 63 blocks.
- The transport validator runs `status()` (one whole decode) for every request except vote requests and batches (`transport_runtime.rs:1257-1293`).
- Not measured yet: an end-to-end apply above height 63 at the live fence count. The number of files in `transport_inbox` and `consensus-v2-qcs` does not matter (write-only, or fixed by #387).

The direction this points to: prune decided fences (or keep them outside the ledger record), and stop decoding the whole ledger for `status`. To confirm on many machines next.

**The rest of the afternoon:**

- #406 and #409: every check is green, but review points of 1 December are still open (#406: the direct RPC catch-up path has no total deadline; #409: the byte budget and a race at start-up). The two change the same test file, so the second one needs `main` merged in. Not merged.
- #403: `36e1a4c48` handles the case the earlier read found (a rotation admitted before the governance BFT gate that would leave two active validators on one key is now recorded as refused at activation, instead of making the blocks at that height uncommittable). Its second read asks for changes: one blocking (the pfUSDC committee lookup applies a registry update that was recorded as refused) and three medium. Not ready.
- [#467](https://github.com/postfiatorg/postfiatl1v2/pull/467), draft: `safe_rollout` refuses a row whose signer shape does not match the host (the #423 finding). Read by the second reader and approved at `75163764f` (15:16 UTC), with four optional polish notes; it merges once its checks pass on today's `main`.
- [#468](https://github.com/postfiatorg/postfiatl1v2/pull/468), draft: #371's attendance votes are resent after every apply, pushed or pulled, and a vote that arrives before its block is kept and counted. The second reader asked for four changes (the relay budget for repeated or out-of-range messages, temporary files that the buffer clean-up can remove, limits on the early-vote buffer, a store that is opened on every applied block), and its new test fails on GitHub's runner. Not ready; the changes are my next step on it. #371's other point (f + 1 counts blocks, not proposers) needs a choice of yours: `header.proposer` differs by view for the same block id, so counting distinct proposers needs a view-independent identity bound into the block clock fields, for example a signed stamp from the validator that sets the time.
- #415: of the two ways to fix the 4 slow runs of 10 (the quick one, `FASTPAY_ROUTE_WARMUP_ENABLED=false` on the proxy; the proper one, answering `status` and the committee read without the storage writer lease), the meeting of 2 December chose the proper one. It is not written yet; I build it on 3 December.
- #391's rounding in the exported WASM `parse_rpc_response`: #466 has the same fix with more hardening and is merged; my #471 is closed as superseded.

**Next, ours:** #467 merged once its checks pass; #468's four changes; #403's blocking and medium points; #406's and #409's open points, then `main` merged into the second; #415's proper repair (3 December); the slowdown confirmed on many machines; the receipt paper's machine check.

**Yours:** the view-independent identity for #371's f + 1 rule; the map's password; the items listed above in this handoff.
