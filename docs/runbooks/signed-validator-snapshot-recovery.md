# Signed validator snapshot recovery

Status: controlled-testnet operator procedure

!!! warning "Release boundary checked 2026-11-30"
    Use **the release after `v0.5.0-devnet2` or later** to import the public
    full snapshot at height 2059. `v0.5.0-devnet2` includes
    [#334](https://github.com/postfiatorg/postfiatl1v2/pull/334)'s 4 GiB
    `blocks.json` bound, but its separate 512 MiB canonical-export bound
    still refuses this snapshot. [#350](https://github.com/postfiatorg/postfiatl1v2/pull/350)
    (`31aee26f4`, merged 30 November) raises that export bound to 8 GiB and
    streams the export bytes. It also fixes `storage-rebuild-transactional`
    and its `--verify-only` path; the published v0.5.0 binary is unchanged.

    Import still holds the block log and sorted export records in memory;
    the fix is not a constant-memory or unbounded-history claim. Catch-up
    shrinks oversized RPC block windows down to one block; a single block
    exceeding the reply limit still fails. Pruned checkpoint seeding remains
    unresolved in [#320](https://github.com/postfiatorg/postfiatl1v2/issues/320)
    (read 30 November). Use full history, not the historical pruned-role design.

Use it also for a validator whose pull catch-up logs that no peer still holds
the blocks it needs (history pruned on every peer); see
[Quorum delivery rollout](quorum-delivery-rollout.md).

This procedure replaces manual validator-directory copying. It preserves the
chain state and mempool policy while excluding validator keys, faucet private
keys, leases, sockets, logs, RPC spool files, and the certified-send outbox.

## Safety gates

- Stop and fence the validator being replaced before assigning its signer.
- Keep the failed disk or image for forensics; do not repair the only copy.
- Never copy `validator_keys.json`, `faucet_key.json`, deployment private keys,
  or another validator's signing identity into the snapshot.
- Import into a new empty directory. Do not overlay a live data directory.
- The replacement remains RPC/read-only until chain, genesis, protocol,
  height, tip, state root, and signed publisher identity all verify.

## Public devnet-2 snapshot (2026-11-30)

The Foundation's deployment handoff reports a signed full snapshot at
[latest.json](https://archive.testnet.postfiat.org/l1v2/snapshot/latest.json),
refreshed every six hours. The manifest names the archive file, SHA-256,
chain ID, height, tip, state root and publisher. Fetch it once, use that
file/hash pair, and check the downloaded archive before extracting it.
The height-2059 snapshot requires the fixed release described above.

Pin publisher `pfd4d86c91e96cfe7404205460da76b73ebd3a1d3f` and the public
key file SHA-256
`67de1bf85c5a291526856ce55a6344db3118d4d5a87d15d7eede31361beb8cf7`
through an independently trusted channel. A convenience copy is
[snapshot-publisher.public.json](https://archive.testnet.postfiat.org/l1v2/snapshot/snapshot-publisher.public.json);
do not trust a key merely because the snapshot server supplied it.
The archive checksum is not a substitute for the publisher signature checked
by `snapshot-import-signed`.

A non-voting follower imports into its own empty directory and installs no
validator signer. Do not seed it by copying a validator directory and deleting
known key filenames: other secrets and host-local integrity keys can remain.
After import, follow either [public read server](../rpc/overview.md#public-devnet-2-reads-2026-11-30)
with `rpc-catch-up --follow` on the packaged timer. A follower does not join
the voting committee.

## One-time publisher key

Use a dedicated snapshot publisher key. It is not a validator key.

```text
postfiat-node snapshot-publisher-key-export \
  --publisher-key-file /secure/snapshot-publisher.private.json \
  --public-key-file /etc/postfiat/snapshot-publisher.public.json
```

Distribute the public file through the pinned deployment configuration. Keep
the private file outside validator data directories and snapshots.

## Export

Quiesce writes or export from a verified recovery copy, then run:

```text
postfiat-node snapshot-export-signed \
  --data-dir /var/lib/postfiat/validator-healthy \
  --snapshot-dir /srv/postfiat/snapshots/height-N \
  --publisher-key-file /secure/snapshot-publisher.private.json
```

The command verifies governance, bridge, shielded state, mempool, and block
history before export. The signed manifest binds:

- chain ID, genesis hash, protocol version, source node, state root, height,
  tip hash, and last certificate ID;
- the source build revision/profile;
- the explicit `preserve-verified-empty-or-pending` mempool policy;
- every replicated file's byte length and content hash; and
- `signer_material_included=false`.

Archive the complete snapshot directory by content hash. Do not add excluded
runtime or key files afterward.

## Import and replacement

Provision a fresh directory and the replacement validator's own isolated
signer. Then run:

```text
postfiat-node snapshot-import-signed \
  --data-dir /var/lib/postfiat/validator-replacement \
  --snapshot-dir /srv/postfiat/snapshots/height-N \
  --trusted-publisher-key-file /etc/postfiat/snapshot-publisher.public.json \
  --node-id validator-0
```

Import verifies the publisher signature before reading state, verifies every
file hash and byte length, writes into the new directory atomically, replaces
only the public node ID, then re-verifies chain/genesis/protocol/root/height/
tip plus governance, bridge, shielded, mempool, and block history.

Install the replacement validator's signer separately. Confirm the old host is
fenced and that exactly one signer can answer before enabling transport.

## Cold and warm restart drill

Record monotonic time for each drill:

1. `time-to-first-read`: process start until local `status` succeeds.
2. `time-to-ready`: process start until both circuit verifiers are warm, the
   deployment manifest is loaded, RPC health is green, and the transport ready
   marker exists.
3. Run a warm restart of the imported copy without changing files.
4. Run a cold restart after dropping only operating-system page cache on the
   disposable recovery host; do not mutate chain state.
5. Require the identical height, tip, and root after both restarts.

Store timings with the snapshot and deployment-manifest hashes. A test result
without those identities is not comparable evidence.

## Rollback

If signature, content hash, domain identity, state root, or signer uniqueness
fails, keep transport disabled, stop the replacement, preserve its logs and
directory, and return traffic to the still-fenced known-good validator. Never
edit the signed snapshot to make import pass; create a new signed export after
the source problem is understood.

## Vote outcome records (SCT-08 item 4)

For the native reliability input
([decision](../review/sct08-evidence-campaign-20261023.md#decision-the-native-reliability-input-2026-10-23)),
the proposer of each certified batch round keeps one vote record per
finalized height:

```text
<data-dir>/block-vote-records/height-<20-digit height>.json
```

Each record (`postfiat.block_vote_record.v1`) names the height, view, block
hash, certificate ID, proposer, quorum and round deadline (`--timeout-ms`),
and has one entry per validator the round asked, the proposer included:

- `accepted` with its `vote_id`;
- `refused` with a `refusal_class`, the validator's reason without paths or
  quoted values;
- `late_after_deadline` with its `vote_id`: an accepted vote that arrived
  after the round deadline but before the record was written;
- `no_answer`: the writer received no answer from the validator (no
  connection, a failed read, or nothing by the time the record was written).

`answered_after_quorum` marks an answer that arrived after the last vote the
quorum needed. In a quorum-early round (`--allow-peer-failures` or
`--quorum-early-full-propagation`), such a vote is recorded but is not in the
certificate. The record writer waits for missing answers until the round
deadline and then takes every answer already received before it classifies
them, so a vote that arrived after the quorum and inside the deadline is
`accepted` with `answered_after_quorum: true`, also when the round reaches the
writer only at the deadline (a full-propagation send to a slow validator holds
the round up to its timeout). An answer that arrives after the record is
written is not seen: the record is written once and that entry stays
`no_answer`. Records that contain `late_after_deadline` (written by builds with
the VR-01 fix) cannot be read by the `index-v3-20261027` executable or an older
`vote_reliability.py`. Only the
proposer writes the record, after the block and its receipts are durable.
Each validator therefore holds the records of the heights it proposed. A
record is written once: a restart never rewrites it, and a failed write never
fails the round. A height without a record is **not available**; the
reliability window then holds on `missing_reliability`.

Per validator, count accepted votes over a window of records:

```bash
jq -r '.entries[] | select(.outcome == "accepted") | .validator' \
  /var/lib/postfiat/validator-0/block-vote-records/height-*.json | sort | uniq -c
```

That counts one proposer's records. For the reliability window over all six
directories, with the not-available rule, use `python -m
postfiat_rpc.vote_reliability`
([campaign](../review/sct08-evidence-campaign-20261023.md#deriving-the-fact-from-the-vote-records-2026-10-26)).

**Not yet in the signed snapshot.** `snapshot-export-signed` does not carry
these records yet; adding them needs a new snapshot version (follow-up). Until
then, read them from each validator's data directory.
