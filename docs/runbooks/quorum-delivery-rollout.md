# Rolling out quorum delivery and pull catch-up

Status: controlled-testnet operator procedure (pull request #377).

## What changes for an operator

- **A proposer no longer waits for every peer.** It proposes once a quorum of
  the validators (5 of 6, 11 of 16), counting itself, holds every block it
  still owes. Deliveries to the others carry on in the background. One
  validator down no longer stops the chain.
- **A peer far behind is not pushed old blocks.** Once a peer is more than 32
  blocks behind, its proposers retire the older per-block deliveries.
- **A returning validator pulls what it missed.** `transport-validator-serve`
  pulls from its peers over the validator link when it starts, when it is
  asked to vote on a block whose parent it lacks, and when it is sent a block
  above its tip + 1. Each pulled block is applied only with its certificate,
  checked against the validator registry the blocks before it produced, so a
  pull crosses a key rotation or an admission (#405). `transport-validator-node`
  (#374) pulls in the same way when it starts.
- **A delivery set aside as bad (quarantined)** no longer blocks proposals
  once a quorum holds its block, and old markers move to
  `certified-send-outbox/resolved-quarantine/`.

## Order of the rollout

1. Start with all validators up and at one tip.
2. Upgrade one validator at a time: stop its units, install the release,
   start the units.
3. Before the next one, wait until it is back at the chain's tip and has
   voted on a new block.

What to expect while versions are mixed:

- **An old-version proposer still waits for every peer.** If any validator is
  down while an old-version validator has its turn, that turn stalls as
  before (#357). Keep every validator up until all run the new release.
- **An old-version validator does not answer pull requests.** It refuses the
  new request as an unknown schema and records a rejection in its event log.
  An upgraded validator then asks its next peer.
- **An upgraded validator restarted mid-rollout** pulls from the upgraded
  peers only. With no upgraded peer ahead of it, it waits for pushes as
  before.

## Do not downgrade while a validator is behind

Do not move any validator back to a release without this change while any
validator is down or more than 32 blocks behind. The new release has already
retired the old deliveries to it. An old release never pushes them again and
does not answer pull requests, so the behind validator would be stranded, and
the old proposer would also stop at its first owed delivery. Downgrade only
when every validator is at the same tip.

## When pulling cannot work

A validator that was away longer than its peers keep history (after
`history-prune`, or on peers seeded from a pruned checkpoint) cannot pull the
blocks it needs. Since #408 it decides this only when f + 1 active validators
(f from the active set that certifies its next block) report a tip above its
own and no longer hold its next block, and no block was applied and no other
peer failed in that pass; one peer making that claim, or a peer at its own
tip, is not enough. Its service then logs, at most once a minute:

```text
ERROR validator catch-up `validator-N`: no peer still holds block H (history pruned on ...).
This validator cannot catch up by pulling. Restore it from the signed snapshot: ...
```

Restore it from the signed snapshot:
[Signed validator snapshot recovery](signed-validator-snapshot-recovery.md).

## Log lines to watch

| Line | Meaning |
| --- | --- |
| `certified delivery: block H is held by K of N validators, below the quorum of Q; ... refusing a new proposal` | Fewer than a quorum hold this node's last block. The chain cannot move until more validators are up. |
| ``validator catch-up `validator-N`: from `validator-M`: ...`` | A pull from one peer failed; the validator tries the others. A refused connection at start, while peers are still starting, is normal. |
| ``WARN certified block H not queued for `validator-N`: ...`` | The outbox bound was reached. The block is still applied; that peer pulls it. |
| `WARN certified send job ... left in place, not retired: ...` | An old delivery directory holds a file the outbox does not know (for example a repair note). It never blocks a proposal. Remove the file and the job is retired at the next round. |
