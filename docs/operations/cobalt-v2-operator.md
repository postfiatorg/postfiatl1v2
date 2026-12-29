# Cobalt v2 operator procedure

Use this procedure with [Cobalt v2](../specs/cobalt-v2.md) for trust views, threshold coins, recovery and departure.

## Provisioning threshold coins

1. Before agreeing to the Cobalt start, check each dealer, public key, sharing subset and commitment against the start content. Verify each holder’s signed slot-zero SHARE. COB-21 (2) requires at least **2t + 1** proofs in one of each validator’s own subsets for each key. On `postfiat-testnet-1` require all six for every key.
2. Configure `CoinNodeConfig` with the start commitments and a `CoinSecretStore` in a private directory. Use `CoinSecretStore::save` to write the local dealer secrets and holder shares to `cobalt-v2.coin-secrets`. A holder needs one share per assigned key, subset digest and one-based place. Provision an empty store for a nonholder without dealer secrets. The file contains plaintext secrets. Restrict the directory to the validator account and use a regular file with mode `0600` on Unix. Keep it separate from the public log and snapshots.
3. Check startup diagnostics on first start and restart. Missing files, invalid permissions or mismatched shares prevent startup. A valid file can still omit an assigned share. The node warns and lists each affected active public key in `Status.missing_local_coin_keys`. **COB-21 (2) counts a holder missing its share as faulty.** Resolve this with the dealer before agreeing to the start. Recheck the list after provisioning and reopening.

## Diagnosing a coin wait

Check `Status.binary_coins` and `Status.value_coins` for open rounds. For each outstanding key, `Status.pending_coin_keys` shows the slot, tag, public key, subset digest and verified shares collected versus required. Keys, tags and digests are hexadecimal. A whole signature clears the key from the wait. If progress stops, check reachability of the dealer or **t + 1** holders in any one listed subset. Counts from different subsets cannot be added. Check each holder’s missing-key warning and restore connectivity before changing views.

## Before confirming a trust view

1. Use `PrepareViewChange` to discover keys and signed views from both lists. Inspect `ViewChangeReport` before `ConfirmViewChange`. Review the signed views of reachable validators. Compare the old and proposed link reports, starting with lost safety links, then lost full links, then lost subsets and unknown peers. A missing view leaves the link unknown.
2. Check the shared subsets. A link tolerates up to **t** liars in a shared subset. A full link also needs **q** working members and **t ≤ n − q**. The report lists every shared subset before and after the change, with its liar limit **t** and failure limit **n − q**. Check both lists even if the link survives.
3. Coordinate the slot with other operators. If two validators share only one subset, changing it in different slots can break their link. Change in the same slot or keep the old subset alongside the new one until both have changed. With the same **n** and **t** and **q = n − t**, replace at most **n − 3t − 1** members at once. For six members, **t = 1** and **q = 5**, that is two.
4. Start the new view only at an unused slot. The validator waits for the lowest open slot to be ratified. A slot is already in use if the validator sent a message for it, counted a CHECK or voted on a block with that view. Ask for stored CHECKs from newly named members when the view for the lowest open slot changes.

Safety across a change assumes healthy validators cannot be misled, are linked in each slot and have enough overlap across slots. Each operator chooses independently. The report cannot enforce those conditions. The proof does not cover complete turnover of the group or guarantee that decisions finish across changes.

## Connecting

The handshake authenticates each peer’s ML-DSA-87 identity on this chain and establishes AES-256-GCM session keys with ML-KEM-1024. Complete the key exchange within ten seconds. The dialer confirms it with a protected GET-VIEW, GET-AMENDMENT, GET-MESSAGES or GET-KEY request of at most 1 MiB from its authenticated ID. Quiet connections expire after 45 seconds. Frame reads and writes, including the confirmation, expire after ten seconds without progress. The total time limit per frame is ten seconds plus one second per 65,536 declared bytes, rounded up.

Keep at most 64 single requests outstanding per connection. Answer each or close the connection. Send a single request behind an open portion only if no other connected peer can serve it. The requester disconnects after ten seconds of silence from the peer. While a portion is open, its read timers govern. Each outstanding single gets a fresh ten seconds when the portion ends.

Each view member has one reserved place. A newly confirmed member connection replaces its predecessor. Keep the lower ID’s dial if the handshakes overlap or the incoming dial arrives before the first protected frame from the peer on your own dial. A connection key authenticates requests and grants no voting trust.

## After a pause or disk loss

- **Check the snapshot first.** First start is an explicit action. Use `create_new` only for a new ID in an unused directory. Normal startup uses `open_existing` and refuses to start without a snapshot, even on an empty replacement disk. **Never put back an older copy or backup of the store under the same ID.** If an existing ID has no snapshot, follow the disk loss procedure. Stop on an unreadable snapshot, a bad checksum or an unsupported format. This step uses snapshot format 4.
- **Disk intact.** Reload stored messages and coin decisions. Ask for messages on connection and every ten seconds while waiting, starting with the lowest unratified slot and first incomplete CHECK time. Supply the current time with `initial_now_ms` or `AdvanceTime` while catching up. Measure forward jumps from the last local CHECK or, before the first CHECK, from the first CHECK time in genesis. For jumps greater than one day, verify the time before using `ConfirmClockJump`. Skipped CHECKs drain in order, up to 64 per batch. A clock jump into the future silences the validator until that time. If the wait is too long, return with a new ID.
- **Disk lost.** Stop using the old ID. Continuing could contradict an earlier signature. Return with a new Cobalt key and ID, which other operators add to their views. The returning validator gets no new coin key. Count a holder that lost its disk as lost.
- **Catching up.** Fetch missing Cobalt keys with GET-KEY before naming their owners in GET-MESSAGES. Keep one GET-MESSAGES open per connection. The signed PORTION header gives the request digest, message count and whether more follow. Verify the original signers and read exactly that many messages, up to 64 MiB of plaintext. Slots come first, then CHECKs by time. Within each slot or time, digests must increase. Check coin point encodings on every frame and verify BLS signatures only for contributions eligible for storage. If verification fails, close the connection. After a failure or interruption, repeat the entire request with its original mark.
- **Continuing a portion.** If more follow, resume after the last digest using Start 1 for a slot or Start 2 for a CHECK. Keep the same senders. Ignored coin frames may advance the mark. If the requested first slot is already ratified and the portion added no messages, stop and let the next sync start at the lowest unratified slot.
- **Storage limits.** Keep messages up to eight slots above the lowest unratified slot and CHECKs up to two minutes ahead of local time. Ask again from the lowest unratified slot as it advances.
- **Traffic limits.** Fresh requests and their answers count against the connection budget. A live duplicate SHARE or COIN costs one ordinary point, including after a PORTION. Requested duplicates are free. Only view members resuming a portion with Start 1 or 2 get paced replies when over budget. Stranger scores decay and follow the IP address for a minute after disconnect.
- **Verifying proofs.** Read the final blocks and verify each slot's ACCEPT and FINISH messages with the validator's own view. Its first view counts for earlier slots. Fetch missing signer keys and amendment texts. Continue sending the required ACCEPT and FINISH messages even for listed slots. A new validator's first CHECK time must follow the last final Z and every CHECK time on disk, and be at or after the first T of COB-21.

**Report the problem and do not vote** if too few proof signers count under the local view, a listed amendment cannot be ratified, or a ratified amendment with T ≤ Z is missing from the blocks. Block signatures alone cannot establish ratification. Agreement with earlier validators depends on a chain of ratifiers linked from one to the next.

Keep every slot proof and the Cobalt public keys of its signers forever. Once a final block lists the amendment, other slot messages can go after ratification and the validator's own ACCEPT. Retain the winning text, value and round for each pruned slot. Never reopen that slot for agreement, even if some peer votes are missing. Keep later matching proof votes from members of any of your installed views. The original slot view still governs ratification. CHECKs through the final Z can go only once the listings match local ratifications in both directions through Z. Keep the highest pruned local CHECK time.

## Monitoring clocks and blocks

Keep each validator synchronized to independent time sources. Inspect `BlockStatus` (`remaining_block_time_ms`, `first_incomplete`, `clock_offset_ms`) alongside `Status`:

- **Clock drift:** alert if `clock_offset_ms` drifts more than five seconds in either direction from peers, or if `first_incomplete.check_signers` shows fewer than five timely CHECKs for the current mark, before block votes or due rule changes stall.
- **Incomplete CHECK marks:** a non-`None` `first_incomplete` (`time_ms`, `check_signers`, `blocking_slot`) together with `remaining_block_time_ms` shows why Z cannot yet advance (`blocking_slot` is the lowest unratified slot named by CHECKs). Restore peer reachability or clock sync before `remaining_block_time_ms` reaches zero.
- **Unknown changes (COB-18):** when a ratified rule switch or setting exceeds the running binary's capabilities, `CobaltV2BlockNode::may_vote` returns `VoteOutcome::AbstainUnknownChange` listing each `UnknownAmendmentReport` (`slot`, `time_ms`, `change`) in slot order, with the first report's `slot` identifying the first unsupported slot. Upgrade before the due rule switch arrives or the change takes effect.

## Before a holder leaves

Check that each coin key remains reachable through unblocked validators that listen to its unblocked dealer or to at least **t + 1** unblocked holders of the same sharing. Every coin needs every listed key.

Remove a key by an operator-approved amendment **before** it becomes unreachable. A holder keeps answering through view changes until final blocks list the removal of every key for which it holds a share. A removal applies from the next slot. Inspect `Status.coin_shares_still_needed` before retiring shares. It remains true while any locally held share lacks a ratified removal listed in a final block. Keep shares until the flag is false and no unpruned slot needs them. Check `missing_local_coin_keys` separately because an absent share cannot be counted as retained. The last key cannot be removed. No holder of that key may leave. The proof that a departed holder is no longer needed assumes fixed views.

At the six-validator start, without relying on dealers, at least two honest working holders must remain reachable for each key. That permits losing four permanently for the coin alone, or three if another may fail. The initial subset still needs five working validators. Change views after each loss, before the next. If a key dies and its dealer cannot sign either, decisions including removal stop. Operators must agree on a new start block.
