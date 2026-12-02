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
