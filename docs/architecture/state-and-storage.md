# State And Storage

PostFiat stores enough data to verify current state, serve account history, and
replay evidence without forcing every validator to retain every byte forever.

## State Objects

- accounts and balances;
- blocks and block headers;
- receipts and transaction finality records;
- validator registry and governance roots;
- Orchard pool roots, commitments, nullifiers, and public telemetry;
- retained-history indexes for account transaction reads;
- snapshots and archive material.

```mermaid
flowchart TB
  Execution[Deterministic execution] --> StateRoot[Canonical state root]

  StateRoot --> Accounts[Transparent account map<br/>address, balance, sequence, flags]
  StateRoot --> Shielded[Shielded pool<br/>note commitment tree<br/>nullifier set<br/>Orchard roots]
  StateRoot --> Registry[Registry state<br/>validator-set root<br/>Cobalt trust-graph root<br/>amendment root<br/>evidence registry root]
  StateRoot --> Parameters[Governed parameters<br/>fee policy<br/>bridge policy<br/>privacy policy<br/>history-retention policy]

  Accounts --> Receipts[Execution receipts]
  Shielded --> PrivacyReceipts[Shielded validity receipts]
  Registry --> GovernanceReceipts[Governance amendment receipts]
  Parameters --> ReplayRules[Deterministic replay rules]
```

## Storage Layers

```mermaid
flowchart LR
  CertifiedBlocks[Certified block stream] --> BlockStore[Block store<br/>headers, payload hashes, certificates]
  CertifiedBlocks --> ReceiptStore[Receipts<br/>transaction results and finality records]
  CertifiedBlocks --> HistoryIndex[History index<br/>account transaction reads and retained windows]

  Execution[State transition] --> StateRootIndex[State root index<br/>height to root mapping]
  Execution --> OrchardPool[Orchard pool storage<br/>commitment tree, nullifier set, pool roots]
  Execution --> ValidatorRegistry[Validator registry storage<br/>active set, trust graph, Cobalt roots]

  StateRootIndex --> Snapshots[Snapshots<br/>export, import, restore evidence]
  BlockStore --> Archive[Archive material<br/>full replay and whitepaper evidence]
  ReceiptStore --> ReadRPC[Read RPC]
  HistoryIndex --> ReadRPC
  OrchardPool --> PrivacyReplay[Privacy replay and restore checks]
  ValidatorRegistry --> GovernanceReplay[Governance replay checks]
```

## FastPay fence certificate storage

The ledger keeps a fence for each decided lock. It records the input object IDs and
versions, their successors, the decision, and the committee. FastPay checks these
records before spending an input version again. A recovery request can arrive after
the recovery window closes. For an already confirmed lock, recovery v2 checks the
request signer against the owner in the original certificate. Cancelled fences
carry no certificate. [Input-version check](https://github.com/postfiatorg/postfiatl1v2/blob/6f570456021e79dabe80f6814dfac749d0da2542/crates/execution/src/owned_transfer_recovery.rs#L726-L741) and [replay owner check](https://github.com/postfiatorg/postfiatl1v2/blob/6f570456021e79dabe80f6814dfac749d0da2542/crates/execution/src/owned_transfer_recovery.rs#L1142-L1162)

| How the payment was confirmed | Where the certificate can be read |
|---|---|
| Direct FastPay, awaiting its first block | The speculative effect carries the certificate for replay and rollback. The anchor is written when a certified block includes the effect. |
| Direct FastPay, anchored by a block | The transactional store keeps the full effect by lock ID. A retained checkpoint restores that entry from its ledger fence. |
| Ordered recovery, confirmed from a reveal | Execution writes an ordered-recovery fence. Its certificate is available in the ledger. The block anchor index only covers confirmed consensusless pre-state effects. |

[Ordered confirmation](https://github.com/postfiatorg/postfiatl1v2/blob/6f570456021e79dabe80f6814dfac749d0da2542/crates/execution/src/owned_transfer_recovery.rs#L1462-L1492)
and the [block evidence rule](https://github.com/postfiatorg/postfiatl1v2/blob/6f570456021e79dabe80f6814dfac749d0da2542/crates/node/src/block_replay_wallet.rs#L3074-L3104)
explain the difference between the two confirmed cases.

A validator that reopens an intact database retains its existing anchors. A validator
that restores a retained checkpoint rebuilds them. Pruning clears the index and
repopulates it from the checkpoint ledger and the remaining blocks. For a direct
payment whose block was pruned, the checkpoint fence supplies the certificate.
Removing its copy would also remove the input needed to reconstruct the index.
[Pruning and rebuild](https://github.com/postfiatorg/postfiatl1v2/blob/6f570456021e79dabe80f6814dfac749d0da2542/crates/storage/src/transactional.rs#L2086-L2137)
and [checkpoint anchor construction](https://github.com/postfiatorg/postfiatl1v2/blob/6f570456021e79dabe80f6814dfac749d0da2542/crates/storage/src/transactional/fastpay_index.rs#L169-L229)

At archive height 2,259 the compact ledger occupied 47,262,406 bytes. All 777 fences
were direct, anchored confirmations. Their certificate values accounted for
40,848,757 bytes. Omitting the certificate field would give about 6.40 MB for that
ledger and about 825 bytes per fence on average. These are size estimates for that
sample. Each payment would still add a fence, and the current limit is 65,536 fences.
[Ledger growth profile and measurement packet](https://github.com/postfiatorg/postfiatl1v2/pull/506)

Before governance can schedule this storage change, validators need a durable source
for both kinds of confirmed certificate, available during block execution and
authenticated on checkpoint restore. A release would also need a height-specific
state commitment, exact historical replay, and mixed-version activation tests.

## Transactional finality-path store

The storage-scaling milestone selected an embedded transactional `redb`
store for finalized blocks, receipts, archived batches, ordered membership,
current state, history indexes, and chain-tip metadata. One finalized height is
committed in one write transaction with an expected-parent check. Proposal,
validation, state commitment, and finalized commit use a constant-size
ordered-history accumulator and indexed membership instead of materializing the
full ordered-batch history.

Authenticated JSONL v2 heads remain available for bounded legacy import, audit,
and comparison. Each transactional rebuild also emits a deterministic
`canonical-history.jsonl` audit export whose record count and SHA3-384 root are
verified against the authenticated database; missing, corrupted, or substituted
exports fail closed during independent verify-only. The export is streamed to
and from its file, removing the extra whole-export byte buffers; memory still
grows with the store because its records are collected and sorted in memory.
The file is bounded at twice the block log's bound (8 GiB); the reader also
bounds each record line to 513 MiB and the footer to 64 KiB. **Release boundary,
2026-11-30:** these limits come from #350 (`31aee26f4`) and reach operators
from the release after `v0.5.0-devnet2`. That earlier release still refuses
exports over 512 MiB during signed snapshot import, transactional rebuild and
`--verify-only`. Canonical bytes and their SHA3-384 root are unchanged. The
export is never read or written by proposal, voting, or finalized commit. The
fixed-slot bitmap remains
a superseded bounded-work experiment; neither JSONL surface is the selected
primary finality-path store. Legacy heights retain their exact list-based state
roots, and the transactional generation can be rebuilt or verified offline
with:

```bash
postfiat-node storage-rebuild-transactional --data-dir PATH --output-dir PATH \
  --expected-tip HASH --expected-state-root HASH --offline-confirmed
postfiat-node storage-rebuild-transactional --data-dir PATH --output-dir PATH \
  --expected-tip HASH --expected-state-root HASH --verify-only \
  --offline-confirmed
```

Both forms require `--expected-tip` and `--expected-state-root`: the source
node's `status` `block_tip_hash` and `state_root`.

The verification form is strictly non-mutating. It requires existing source
and target directories plus the existing source integrity key, opens the
transactional database through `redb`'s read-only interface, and refuses a
pending source journal instead of recovering it. In-memory chain-tip
reconstruction is allowed, but chain-tip repair, JSONL v1-head upgrades,
crash-suffix truncation/checkpointing, manifest writes, and export writes are
not. Whole-directory mutation-sentinel tests cover successful verification and
each repair/refusal boundary.

**Deployment (read on 25 November 2026).** The controlled devnet has run this
store since height 930 (2026-08-31). Since then the fleet moved through several
releases: `vote-records-20261030` (binary `87cfe797…`, source `ae70d66d`,
recorded on 30 October), `main-r64-20261121` (source `674dbb18a`) on 21 November
([Master State](../status/master-state.md)), and the Solana exit releases of
23 and 24 November. On 25 November all six validators were at height 1897
with one state root on build `04600868`. Validator 0's `status` reported
`storage.backend` `redb` (4.2.0), `storage_format` `postfiat-redb-v1` and
`scheduled_activation_height` 930. At height 1900 all six reported
`transactional_active` true and `integrity_status`
`verification_stale_or_missing`, with the last full verification at height 927
(`reason_code` `storage_full_verification_stale` on validator 0).

**Qualification: `OFFLINE QUALIFIED` (2026-10-23).** The packet for
`store-handle-20261021`, binary `eea96ba6…`, source `86706699`, covers
G1, G2 and G4 (attempt 4), and the exact height-924 replay with
its verify-only output. It also covers the height-1123 replay in place of the
lost 915 archive, and the six-clone migration rehearsal (924–934). It is on
the work server, not in git: `~/.cache/storage-packet-20261023/packet-r3/`,
checksum manifest `357f06ee…`. `python -m postfiat_rpc.storage_scaling verify`
accepts it offline; verifier output `e4fba47e…`. Offline qualification is not
G6 (`CLONE QUALIFIED`) and not a deployment decision, and public testnet
remains blocked. These results stay bound to that source and binary; they do
not automatically qualify later releases.

The redaction-safe G2 reports are committed under
[`benchmarks/storage-scaling/g2-eea96ba6/`](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/storage-scaling/g2-eea96ba6).
The gate list and history are in the completed
[storage milestone](../plans/completed/storage-scaling-milestone.md) and the
[Storage Scaling Fix specification](storage-scaling-fix-spec.md).

## FastPay hot-path sidecars and commit-time WAL pruning

Because `redb` enforces single-writer access and opening the database file on
post-block FastPay requests previously triggered writer-lease stalls (`352 ms`
co-located p95, `3.78 s` WAN p95), the validator maintains dedicated FastPay
sidecar files alongside the transactional store (`crates/node/src/fastpay_recovery_node.rs`,
`crates/node/src/storage_commit.rs`):

- **`owned_locks.wal` (guarded by `owned_locks.guard`):** Append-only `fdatasync`
  journal written before signing any `owned_sign_v3` vote
  (`reserve_owned_input_locks` in `crates/node/src/consensus_artifacts.rs`).
- **`fastpay_speculative_effects_v2.wal`:** Append-only CRC32C-framed CBOR
  journal of certified FastPay effects applied ahead of the next block.
- **`chain_tip_generation.v1` and `fastpay_ledger_snapshot.v1.json`:** Atomic
  sidecars refreshed on every finalized block commit in
  `apply_transactional_ordered_commit_delta()`. Freshness checks compare the
  snapshot inode and finalized tip commitment rather than `redb` file length
  (which changes on close-time compaction).
- **`rpc_read_summary.v1`:** Node-local read summary (`crates/node/src/rpc_read_summary.rs`),
  removed before and rewritten after every commit in
  `apply_transactional_ordered_commit_delta()`, before the tip sidecar. It
  lets `rpc-serve` answer `status`, `server_info` and
  `fastpay_recovery_committee` without opening `redb` while it names the
  sidecar's tip and database file (path and inode); otherwise they read the
  store. If it cannot be removed, the transactional database commit does not
  start; `postfiat-storage-verify`, `history-prune` and a storage migration
  remove it; `rpc-serve` removes it
  at start-up without opening `redb` (one it cannot remove stops start-up).
  After restoring or replacing `redb` in place, delete it before starting the
  services: the validator's own reads use it too. Not hashed or replicated.
- **Commit-time WAL pruning:** `prune_fastpay_speculative_wal_after_block_commit`
  runs inside `apply_transactional_ordered_commit_delta()` after each block
  commit so anchored records are removed immediately (`v2.wal` drops to `0 B`),
  preventing post-block `owned_apply_v3` calls from opening `redb`.
- **Synchronized background pre-warmer:** Triggered at most once per finalized
  tip. It reads and parses `fastpay_ledger_snapshot.v1.json` off-lock, then
  acquires `lock_ordered_commit()` before replaying `v2.wal` and installing the
  cache (without overwriting a newer in-block cache). Never read or truncate
  `v2.wal` off-lock: doing so races concurrent `owned_apply_v3` WAL appends.

## Validator-registry activation on continuation

When a node commits a new height, it activates due validator-registry updates
from the recorded governance history against the persisted registry file. Two
paths share this behavior in `crates/node/src/block_replay_wallet.rs`: the
ordered commit-side activation and the live activation that finalizes the
registry written with the block.

Both paths derive an **applied-history prefix**
(`applied_validator_registry_update_prefix_len`). The persisted registry always
equals the state produced by the most recently applied update, so applied
history runs through the *latest* recorded update whose affected validator set
reproduces its `new_registry_root` from the current registry. Everything at or
before that point is settled history and is never reapplied — including
accepted updates that a later update to the same validator record has
superseded, whose own roots are no longer reproducible. Updates after the
prefix are pending and chain through the unchanged fail-closed previous-root
and new-root checks in `crates/node/src/storage_commit.rs`: wrong-root,
reordered, or missing history rejects the commit without durable mutation.

Testing each update in isolation instead of deriving the prefix is what
stopped the 2026-08-30 exact height-924 G6 clone rehearsal: a superseded drill
rotation was treated as due again and correctly failed the previous-root check
(see the [postmortem](../postmortems/devnet-storage-g6-rehearsal-stop-2026-08-30.md)).
The repair landed at commit `2c7aa36f` with an exact regression — drill
rotation, signed rollback, later rotation of the same validator record, then a
successful next certified height — plus stale, reordered, duplicated, missing,
and wrong-root history coverage in
`crates/node/src/tests/validator_registry_continuation_tests.rs`. The repair is
part of the repository lineage: it does not make the historical `d0ae79f3`
candidate deployable. The later G5 qualification is recorded above; G6
remains open in the storage milestone.

## Partial History

**Release boundary checked 2026-11-30:** the role diagram below is not proof
that a pruned devnet snapshot can seed a new node. `v0.5.0-devnet2` includes
#334's larger block-log bound but still cannot import the height-2059 full
snapshot because of the separate canonical-export bound. Use
[full signed snapshot recovery](../runbooks/signed-validator-snapshot-recovery.md)
from the release after `v0.5.0-devnet2`, which carries #350. Pruned checkpoint
seeding remains open in [#320](https://github.com/postfiatorg/postfiatl1v2/issues/320).
This docs pass did not repeat an import.

Validators can have history roles. Full archive behavior and retained-history
behavior are separated so ordinary validators can operate without unbounded
chain-size growth.

```mermaid
flowchart TD
  Chain[Certified chain and canonical state roots] --> FullArchive[Full archive node<br/>all blocks, receipts, reports, and historical indexes]
  Chain --> Retained[Retained-history validator<br/>current state plus configured recent history window]
  Chain --> Pruned[Pruned validator<br/>current state, root commitments, snapshots, and minimal proofs]

  FullArchive --> FullReplay[Full replay and Appendix A hash reconciliation]
  FullArchive --> HistoricalQueries[Long-range account and receipt queries]

  Retained --> OperationalRPC[Operational account history RPC within retention window]
  Retained --> ValidatorDuties[Validator duties without unbounded disk growth]

  Pruned --> ConsensusParticipation[Consensus participation from current state root]
  Pruned --> RestoreFromSnapshot[Restore from trusted snapshot plus certificate chain]
```

Important sources:

- `crates/storage/src/lib.rs`
- `crates/node/src/history.rs`
- `docs/runbooks/validator-history-retention.md`
- `docs/runbooks/account-tx-index.md`
- `docs/status/controlled-testnet-history-roles.json`

## Snapshot And Replay

Snapshot export/import is part of the operator evidence surface. Privacy
snapshot evidence verifies Orchard pool counters and roots after restore.
Governance replay evidence verifies Cobalt lifecycle and amendment bundles.
