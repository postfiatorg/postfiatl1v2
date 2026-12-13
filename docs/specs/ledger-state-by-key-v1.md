# Ledger state by key

At `db159c4e1` the SBK1 root commits to logical rows. A checkpoint is a
physical way to recover them. Repacking the same rows must leave the root
unchanged. A root alone cannot recover a value, a receipt or the evidence
needed to verify a later block.

## Reconstruct the root

`crates/types/src/keyed_ledger/mod.rs` defines `Rows` and `Changes`.
`key` prefixes a one-byte field tag to the identity suffix. `encode` serializes
the value as JSON. `read` rejects a decoded value whose serialization differs
from the supplied bytes. A deletion in `Changes` has no replacement value.
When an entire collection is replaced, `replaced` compares its namespace to
the mirror. It cannot assume the changed rows were all recorded individually.
See `crates/types/tests/keyed_ledger.rs` · `rejects_gaps_unknown_tags_and_noncanonical_values`
and `replacing_maps_and_committing_an_old_speculative_branch_is_lossless`.

The independent fold in `crates/state_engine/src/digest.rs` defines
`H(t, pieces...)` as SHA3-384 of one tag byte followed by the concatenated
pieces. `bare_root`, `bit`, `sorted_fold` and `wrap` give this procedure.

1. Compute path `p = H(3, key)` and leaf `H(0, p, H(2, value))`.
   Sort by the full path. Reject even equal-value duplicate paths.
2. An empty range returns 48 zero bytes. A singleton returns its leaf immediately.
   For larger ranges split on the next path bit, most significant first.
   Return `H(1, left, right)`. Empty siblings count until the range becomes
   a singleton. Reaching depth 384 with multiple entries is an error.
3. For a chain ID of 1–64 bytes, use `H(4, "postfiat.state.sbk1", BE16(chain length), chain, genesis, BE32(version), bare)`.
   The literal contributes its bytes without quotes. The same rows on two
   domains need not have the same wrapped root.

`crates/state_engine/tests/roots.rs` · `canonical_vectors_and_duplicate_rejection`
checks the fold. `crates/types/tests/keyed_ledger.rs` ·
`account_rows_ignore_arrival_order_and_middle_delete_writes_one_entry` checks
a different property, the size of an account projection change.

## Publication and restart

| Point in the write | Required evidence and observable result |
| --- | --- |
| Before append | `crates/node/src/keyed_ledger/certified.rs` · `verify_with_genesis_hash` checks certified evidence against a view. `crates/state_engine/src/store.rs` · `publish` rejects an oversized record and a stale or skipped height. An identical nonzero tip retry matches height, ID and evidence and still checks readiness. |
| During append | `publish` stages via `crates/state_engine/src/codec.rs` · `stage`, writes the record, calls `sync_all`, advances the optional witness, then publishes the next in-memory view. A stopped writer requires reopen and reconciliation. A failed response alone cannot tell a client whether the bytes reached disk. |
| During compaction | `begin_checkpoint` switches the journal under the writer barrier. `Checkpoint::build` builds the pinned cut. `finish_checkpoint` installs it while later changes have their own overlay. `crates/node/src/keyed_ledger/runtime.rs` separates `schedule_cut` from `install_cut`. |
| After another opener | `park_writer` releases writer ownership. `resume_writer` checks the parked generation. A lost generation invalidates reuse. `open_locked` and `verify_durable_tip` are the recovery boundaries. |

Read `crates/state_engine/tests/durability.rs` ·
`two_compactions_with_live_writer_pinned_delete_recreate_and_old_current`,
`quotas_hold_across_readers_reopen_and_a_concurrent_cut` and
`durable_tip_reads_the_published_record_after_reopen_and_at_a_cut` alongside
`crates/state_engine/tests/resources.rs` ·
`memory_budget_charges_overlay_entries_retained_for_a_checkpoint`.
They exercise interleavings and budgets. They do not establish a maximum
writer pause, a constant-memory reopen or a bounded cold-disk latency.

## Scaling boundary

A small row delta can still require a synchronous journal flush, resident
index space and a full checkpoint scan. In `crates/state_engine/src/pack.rs`,
`copy_rows` and `visit_verified` operate on packed rows. The overlay remains
charged while a cut is in progress. Reader concurrency, space for the old and
new pack, storage latency and retained evidence therefore matter independently
of the hash cost. A measured row count alone gives no time-to-exhaustion bound.

**SPEC ONLY / NOT YET IMPLEMENTED** — a segmented SBK2 store with an LMDB
secondary index, authenticated range completeness, cross-store atomic recovery,
leased subtree sync and a speculative prefetch ring. No secondary cursor is a
consensus input here. A future cache would have to revalidate reads against
the actual parent and earlier writes in the same block. Dropping a stale hint
must preserve the result of the canonical fold.

## Appendix: Academic Literature & Standards

The QMDB paper credits Isaac Zhang, Ryan Zarick, Daniel Wong, Thomas Kim, Bryan Pellegrino, Mignon Li and Kelvin Wong of LayerZero Labs.

1. [QMDB: Quick Merkle Database](https://arxiv.org/pdf/2501.05262) — LayerZero Research (2025).
2. [RainBlock: Faster Transaction Processing in Public Blockchains](https://www.usenix.org/system/files/atc21-ponnapalli.pdf) — Soujanya Ponnapalli, Aashaka Shah, Souvik Banerjee, Dahlia Malkhi, Amy Tai, Vijay Chidambaram, Michael Wei (2021).
3. [LMDB / Copy-on-Write B+Tree Storage Architecture](https://www.symas.com/lmdb) — Howard Chu / Symas (2024).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Separate the cost of updating authenticated state from repeated disk tree rewrites. | SBK1 commits keyed rows and journals incremental updates. | `crates/state_engine/src/digest.rs` · `bare_root` and `crates/state_engine/src/store.rs` · `publish` | Resident index, checkpoint rewrite and restart costs remain. QMDB performance does not transfer. |
| 2. Move authenticated reads off the critical path and reconcile stale witnesses. | Execution verifies against a specific parent and publishes a checked root. | `crates/node/src/keyed_ledger/certified.rs` · `check_parent`, `execute` | No distributed prefetch tier, stale witness repair or cross-block pipeline guarantee. |
| 3. Copy-on-write snapshots isolate readers from a writer. | A pinned cut and later journal changes preserve different views. | `crates/state_engine/src/store.rs` · `begin_checkpoint`, `resume_writer`, `finish_checkpoint` | The custom journal has its own recovery rules. LMDB reader slots, map resizing and transactional range semantics do not apply. |
