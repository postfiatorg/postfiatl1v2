# A2 safety note · normal payment receipt wakeup

[Track A2](payment-performance-plan-20261217.md) changes when RPC looks for a
receipt. Quorums, both approval rounds, signed votes, locks, certificate
verification, wire formats and the order of durable writes stay unchanged.
Rule 3 requires Alex's approval before merge.

## Write boundaries and restart

1. In `transport_peer_certified_batch_round` the proposer writes the verified
   certificate beside the round artifacts. A certificate alone cannot answer
   RPC. Before delivery jobs exist, recovery depends on the retained proposal,
   votes and locks. A later view can recover the locked payload and certify it
   again. The new certificate can have a different view.
2. `enqueue_durable_certified_send_jobs_batch` already reads and hashes the
   batch and certificate once. Parallel workers sync each peer's batch,
   certificate, job record and staging directory, then rename the directory.
   One outbox directory sync covers the renames before local apply. A kill
   during staging can leave temporary directories or only some published
   jobs. Only complete validated jobs can be resumed. Before the directory
   sync, even a rename can be lost on power failure. As before, an enqueue
   failure can fall back to a best-effort send and peer catch-up.
3. Jobs precede local apply so a failed local write leaves a copy for peers.
   On the next proposal, `certified_delivery_quorum_check` can apply an
   outstanding job above the local tip and resume peer delivery. The outbox
   resume command can also retry published jobs.
   The transactional store commits the block, receipts and tip together.
   A crash before commit leaves the old tip. After commit, even if the
   sidecar is stale, the receipt survives. Startup reconciliation and the
   periodic store probe recover from a lost tip publication.
4. A crash during send or before acknowledgement can cause retransmission.
   Peers check the certified block identity and apply it once. Recovery
   assumes reachable peers, intact durable state and a live quorum. There is
   no guarantee of exactly one network packet or a durable job for a peer
   whose enqueue failed.

## Receipt invariant and failure tests

The validator loop and `rpc-serve` normally run in separate processes.
On Linux, `ReceiptWake` watches the data directory before sampling the tip.
An atomic rename of `chain_tip_generation.v1` wakes the waiter. The validator
may still own redb. After commit, `notify_after_commit_close` attaches a
read-only directory descriptor to the store. Its last field, `OpenRecord`,
drops after redb releases its lock. Closing the descriptor signals waiters
even when the idle cache keeps the database file open. No new file or
durable write is needed.

A same-process reader can share the live handle. A sibling tries the lease
immediately and retries on directory close, with up to six 250 ms waits
before falling back to the ordinary bounded probe. The 50 ms tip poll,
5 s unchanged-tip probe and 750 ms transient-error fallback remain. A lost,
unrelated or duplicated event can only change when RPC checks the store.
Every answer still requires the same transaction-ID lookup, confirmed block
linkage and accepted receipt. Duplicate payment receipts fail verification.
A retry returns the committed receipt even if the original reply was lost.

- `receipt_wait_crash_recovery` uses real process kills at 11 boundaries.
  These cover the start of enqueue, the three staged files, staging sync,
  renames, outbox sync, pre-commit, staged transaction, committed transaction
  and tip publication. Check the certified block ID, all four stores and the
  identical signed request on retry. This tests process loss, not power loss.
- `receipt_wait_missed_notification` drops the wakeup and exercises polling.
- `receipt_wait_wakes_on_tip_and_close` checks that publication and writer
  release interrupt the wait.
