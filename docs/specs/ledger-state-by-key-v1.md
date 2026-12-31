# Ledger state by key — SBK1

## 1. Scope, guarantees and trust boundary

**Which root should a replica compare?** Compare the block header with the complete replicated state. Compare a reconstructed ledger with the wrapped SBK1 component inside that state. Compare two physical copies of the same rows with the bare root. These three comparisons answer different questions.

| Word | Meaning here | Rule |
| --- | --- | --- |
| Bare root | Digest of the rows alone | R4, step 2 |
| Wrapped root | Digest of the bare root with the chain name, genesis and protocol version. It enters the calculation of the header state root as the field `ledger_engine_root`, and is then called the *component* | R4, step 3 |
| Header state root | Digest over the component and all other replicated state. This is what validators sign | R5 |
| Evidence | The bytes from which one block can be checked and executed again | R5 |
| Prior checkpoint | Height and wrapped root of the last block that carried a signed root. It does not say when rows were last packed | R5 |
| Compaction cut | The boundary at which the journal is switched so that rows can be packed | R9 |
| Certified cut | A compaction cut at a block whose signed root was verified. Other blocks are refused as a cut | R9 |
| Generation | One packed set of rows on disk. `CURRENT` names the one in use | R9 |
| Reader lease | One open snapshot of the engine. Each holds a numbered lock on the `GENESIS` file, and the lease limit is their greatest number across all processes | R6 |
| Resident limit, staging limit | Memory allowed for the engine together with the state the node reports to it, and for preparing one block | R6 |

**Status words.** **CODE** means the rule is in the source at this revision. **LIVE** means a running network uses it. **SPEC ONLY** means nobody may rely on it yet.

**CODE.** Rules R1 to R9 cover the row version 1 projection of `LedgerState`, its authenticated tree and the single-writer publication path. The component catalog records **LIVE** use on `postfiat-testnet-1` from height 1. The rules below depend on genesis and build features. They make no assertion about a particular running binary or its current tip.

Given the same valid rows and domain, insertion order, file offsets, local sealing keys and checkpoint timing must leave the wrapped root unchanged. A successful new submission publishes the verified transition after journal sync and any configured witness advance. This assumes correct certified execution, collision resistance, exclusive writer ownership and storage honoring sync. Keep the local seal key secret, because whoever has it can forge stored rows (R6). Detecting replacement of the entire directory with an older valid copy requires an independent reference to the expected history.

A root cannot supply missing rows, prove a range response complete, reconstruct receipts or establish the latest height. **SPEC ONLY** proposals for SBK2 segmentation, LMDB indexing, leased subtree exchange and speculative prefetch impose no SBK1 rules. No secondary index takes part in certification or recovery. Section 6 proposes how the validator holds its files open. It is also **SPEC ONLY**, has its own rule numbers (OWN-1 to OWN-5) and changes no root and no record byte.

A **tip** is the last published height and block ID. A **witness** is a separate service or store that remembers that pair across restarts. If disk says 41 and the witness remembers 42, stop. A valid root at 41 cannot explain the missing block.

**What the node uses today.** The engine supports a witness, but the node configures none. So the node by itself does not notice when its whole directory is replaced by an older valid copy, and it always stops at a damaged complete record. The parts of R7 and R8 that name a witness apply to the engine only. The node also asks for a root in every block (`due = true`).

## 2. Choose the block format and reconstruct the rows

**R1. Read genesis first.** Read the pair (`ledger_engine_activation_height`, `ledger_engine_row_version`). The first number tells you when to begin. The second selects the row encoding. Neither is the protocol version used to hash the ledger in R4.

Four names occur in the tables. The *validator profile* is the genesis record of the first validators, their keys with proofs, and the governance keys. *Ordered history v2* is the running commitment to every ordered batch. *Replicated state v2* adds the FastPay, FastSwap and fast-lane state to the ledger part of the header state root. An *ordered batch* is the list of transactions that consensus placed in one block.

| Pair | `root_account_hash` and validator profile in genesis | Required ordered history v2 activation | Required replicated state v2 activation |
| --- | --- | --- | --- |
| Both absent | Either | No additional engine requirement | No additional engine requirement |
| (1, 1) | Both present | Height 1 | Height 0 |
| (1, 1) | Either missing | Reject genesis | Reject genesis |
| Any other pair | Either | Reject genesis | Reject genesis |

An enabled genesis requires a node built with `new-devnet-accounts`, which enables `keyed-ledger`. Reject an incompatible build before serving. Then choose the outer hash label in the ordered-history path.

| Engine fields | Wrapped root | History and activation | Result |
| --- | --- | --- | --- |
| Both absent | Absent | No engine condition | `postfiat.replicated_state.v2` |
| (1, 1) | Present | At least one ordered batch and replicated state v2 active | `postfiat.replicated_state.v3` |
| Any remaining combination | | | Reject |

For example, take a new chain with a validator profile and (1, 1). Replicated state v2 is active at height 0, but no batch has been ordered yet, so a header with an engine component is rejected. After the first batch the count is 1 and version 3 applies.

**R2. Encode identities, never vector offsets.** Use the literal one-byte field tag and append the identity bytes without a separator. For a typed ledger, call `postfiat_types::keyed_ledger::entries(&ledger)` once and fold every returned pair. For an exported set of raw rows, start directly at R4 to check its root, then call `decode` before using it for execution. Tags are decimal.

The next table gives the identity bytes for every tag. "JSON" is the exact output of `serde_json::to_vec`, and a list in parentheses is a JSON array in that order.

| Tags | Identity bytes after the tag |
| --- | --- |
| 1, 13 | UTF-8 `address` |
| 2, 7 | UTF-8 `asset_id` |
| 3 · 4 · 5 · 6 | UTF-8 `trustline_id` · `escrow_id` · `nft_id` · `offer_id` |
| 8 · 10 · 16 | UTF-8 `packet_id` · `profile_id` · `packet.packet_hash` |
| 9, 21 | UTF-8 `redemption_id` |
| 11, 12 | UTF-8 `registration_id` |
| 17 · 18 · 19 · 20 | UTF-8 `reservation_id` · `receipt_id` · `bucket_id` · `allocation_id` |
| 23 · 26 · 27 · 48 | UTF-8 `route_id` · `receipt_hash` · `id` · `lane_id` |
| 30 · 31 | UTF-8 `certificate_digest` · `lock_id` |
| 55 | UTF-8 certificate digest named by the rows of tags 30 and 31 |
| 25, 46, 49–53, 61–63 | UTF-8 map key |
| 56 | UTF-8 map key for each binding, plus one row with the single byte `ff` that marks the map as present, even when empty |
| 14 | JSON (`program_id`, `policy_hash`, `parameter_hash`, `venue_id`, `pool_config_hash`, `hook_code_hash`, `activation_epoch`) |
| 15 · 22 · 24 | JSON (`asset_id`, `epoch`) · (`asset_id`, `evidence_root`) · (`route_id`, `asset_id`) |
| 42, 43, 44, 47 | JSON (`route_profile_hash`, `route_epoch`) |
| 29 · 38 | BE64 `committee_epoch` · BE64 `domain.committee_epoch` |
| 39 | BE64 `committee_epoch`, then BE64 `policy_epoch` |
| 32 · 33 · 34 | 48 raw bytes: `asset_id` · `deposit_id` · the claim ID |
| 35 · 36 · 37 | 48 raw bytes: `rule_hash()` · `permit_id` · `policy_hash` |
| 40 | 48 raw bytes: `checkpoint_id()` of the first vote |
| 28, 41, 45, 57–60 | Empty. The value is absent when the field is unset |

BE64 is an unsigned integer in 8 big-endian bytes. Every value is the JSON of the record, with these exceptions. The marker row of tag 56 has a zero-length value. Tags 30, 31 and 55 use the certificate form below. Tags 56 to 59 require a node built with `new-devnet-accounts`, also when the ledger is only being read by a tool. Tag 54 is unassigned, and a row carrying it is rejected.

**Complete data tag index.** Use this to locate the first differing field before comparing two projections.

| 1–21 | 22–42 | 43–63 |
| --- | --- | --- |
| 1 · `accounts` | 22 · `vault_bridge_deposits` | 43 · `arc_finality_states` |
| 2 · `asset_definitions` | 23 · `pftl_uniswap_routes` | 44 · `beacon_finality_states` |
| 3 · `trustlines` | 24 · `pftl_uniswap_source_custody` | 45 · `solana_route` |
| 4 · `escrows` | 25 · `collected_private_fees` | 46 · `additional_solana_routes` |
| 5 · `nfts` | 26 · `pftl_uniswap_receipts` | 47 · `fast_ingress_campaigns` |
| 6 · `offers` | 27 · `owned_objects` | 48 · `external_lanes` |
| 7 · `nav_assets` | 28 · `fastpay_recovery_policy` | 49 · `nfts_by_id` |
| 8 · `nav_reserve_packets` | 29 · `fastpay_recovery_committees` | 50 · `used_nft_serials` |
| 9 · `nav_redemptions` | 30 · `fastpay_recovery_reveals` | 51 · `nft_collection_policies` |
| 10 · `nav_proof_profiles` | 31 · `fastpay_version_fences` | 52 · `asset_bridge_holds` |
| 11 · `yolo_target_registrations` | 32 · `fast_lane_reserves` | 53 · `revoked_fast_lane_holder_permits` |
| 12 · `yolo_target_receipts` | 33 · `fast_lane_deposit_receipts` | 54 · unassigned |
| 13 · `nav_attestors` | 34 · `redeemed_fast_lane_exit_claims` | 55 · `shared certificate body` |
| 14 · `market_ops_policies` | 35 · `fast_lane_asset_rules` | 56 · `everyday_key_owners` |
| 15 · `market_ops_envelopes` | 36 · `fast_lane_holder_permits` | 57 · `everyday_retirement_height` |
| 16 · `fx_fix_states` | 37 · `fastswap_policy_snapshots` | 58 · `account_parameters` |
| 17 · `fx_fix_reservations` | 38 · `fastswap_committees` | 59 · `scheduled_lane_control` |
| 18 · `vault_bridge_receipts` | 39 · `fast_lane_prepare_fences` | 60 · `fastpay_mint_version` |
| 19 · `vault_bridge_bucket_states` | 40 · `fast_lane_checkpoint_anchors` | 61 · `nav_cutoff` |
| 20 · `vault_bridge_allocations` | 41 · `fastswap_activation_height` | 62 · `nav_flow` |
| 21 · `vault_bridge_redemptions` | 42 · `ethereum_arbitrum_finality_states` | 63 · `nav_ancestors` |

Some collections depend on execution order. For tags 18, 19, 22, 23, 29, 38, 40, 42, 43 and 47 also emit tag + 128 with the same suffix. Store the predecessor identity as a JSON byte array, or `null` at the head. For three receipts added in the order c, a, b, the row for c holds `null`, the row for a names c and the row for b names a. Missing links, forks and cycles fail restoration. These rows are inputs to R4 like any other.

**Certificate form.** A FastPay certificate is large, and a reveal (tag 30) and a fence (tag 31) can carry the same one. The signatures are therefore stored once, under tag 55, as JSON with the votes sorted by `validator_id`. The value of the owning row starts with one marker byte.

| Marker | Bytes that follow, before the owner's own fields |
| --- | --- |
| 0 | None. The owner has no certificate |
| 1 | BE32 digest length and the digest. The original votes were already sorted |
| 2 | As 1, then BE32 count and one BE32 position per vote. They restore the owner's original vote order |

The owner's own fields follow as a JSON array in declaration order without the certificate. Two different bodies under one digest are an error, and so is a body no owner names.

**Check a port before comparing roots.** Project `crates/types/tests/fixtures/all_ledger_fields.json`. In raw key order feed each key and then each value into one SHA3-384 stream, prefixing each separately with its four-byte big-endian length. The expected codec checksum is `ff1545f72f9f03271902c64a471cfaa463f0fdb35f883321e9ad4b6e6ca19cf32b54d47aba7966db7851e12bb96b83bc`. This isolates serialization errors before any tree hashing.

For typed JSON require byte equality after decoding and re-encoding with `serde_json::to_vec`. Reject empty ledger keys, unknown tags, invalid UTF-8 map keys (the `ff` marker of tag 56 is the one permitted exception), duplicate record identities and record/key disagreement. Restore predecessor order and shared certificate references. Reproject all non-account rows and require exact equality to reject orphans and missing markers. Accounts already undergo individual identity and value checks.

**R3. Apply changes against their parent.** A *mirror* holds the rows of the parent block and a token. A collection is *attached* while it carries that token, because it then records each of its own edits. It is *detached* when it was replaced as a whole, for example by deserialization, because the record of edits is then gone.

1. For an attached collection, compare only the recorded edits with the mirror.
2. For a detached collection, compare every row under its tag with the mirror. A row that exists only in the mirror becomes a deletion.
3. On the path that commits a block, refuse a ledger with no attached collection (`detached ledger epoch`). Recover the parent and execute again.
4. The engine counts every submitted change against its limits, including repeats.
5. It refuses two different keys with the same path. For repeated changes to one key it keeps the last.
6. It drops a change whose result equals the parent's bytes. The rest is the net edit list of the block.

A deletion has no value. An empty byte string is a value. Take a parent with rows a = `01`, b = `02` and c = `03`.

| Submitted | Net edits | Why |
| --- | --- | --- |
| Delete a | Delete a | The row is gone and leaves the tree |
| Put a = empty | Put a = empty | The row stays, with a zero-length value |
| Put b = `05`, then put b = `02` | None | The last change equals the parent |
| Collection replaced by {a = `01`, c = `04`} | Delete b, put c = `04` | The comparison covers rows that vanished |

Repeats are legal here. In the fold of a complete row set (R4) a repeated path is an error.

## 3. Compute the commitment

**R4. Fold the complete row set.** Let `H(t, x…)` be SHA3-384 of one byte t followed by the concatenated raw arguments. Each digest is 48 bytes. BE16, BE32 and BE64 encode unsigned integers in 2, 4 and 8 big-endian bytes. Require key length ≤ 2³² − 1 and value length ≤ 2³² − 50 to allow a 49-byte seal.

1. For each pair (k, v) compute path `p = H(3, k)` and leaf `H(0, p, H(2, v))`. Sort by all 48 path bytes. Reject adjacent equal paths even for identical pairs.
2. Starting at depth 0, return 48 zero bytes for an empty range and the leaf immediately for a singleton. Otherwise split on bit d, most significant bit first, zeros left. Recurse at d + 1 and return `H(1, left, right)`. Include empty siblings until only one entry remains. Reject multiple entries at depth 384.
3. For chain bytes C of length 1–64, raw 48-byte genesis digest G and genesis protocol version V, return `H(4, "postfiat.state.sbk1", BE16(len(C)), C, G, BE32(V), bare)`. The literal is ASCII without quotes or terminator. Never hash hex display text in place of a digest.

**R5. Check both commitments.** The node supplies the engine with evidence for one transition. It contains the block, archived batch, bindings to the states before and after execution, and proposed wrapped root.

1. Match the parent binding to the current state. Reuse a prepared execution only if both the parent block ID and the digest of the evidence bytes match. Otherwise replay the batch on that parent.
2. Compare the resulting non-ledger state with the post-execution binding. Recompute the header state root with the proposed component under `ledger_engine_root`. The node also commits governance, history, shielded and bridge state. Reject a different header root.
3. The node converts the checked execution to an engine block. It sets `due = true`, meaning this block must carry a root. The prior checkpoint here is the height and wrapped root of the last such commitment. It is independent of the last disk compaction.
4. The engine applies the edits, computes R4 and compares the result with the component from step 2. Reject a `signed root mismatch` before append. This catches a wrong set of edits even when the proposed component agrees with the header.

### Reproduction vectors

Start from an empty ledger. Set the fee for `é` to 7 and the activation height to 9. Hex key/value pairs are `19c3a9 → 37` and `29 → 39`. Their paths start with `78` and `53`, so both start with bits 01. At depth 2 the height is left and the fee right. With Z the empty digest and A and F their respective leaves, compute `H(1, H(1, Z, H(1, A, F)), Z)`. The bare result is

```text
2683d6e7d8cfbe9e5014efc628b3853d268eeaa976d3f9390835786021b2c895e5d8fb845a72abbac115e73a3de3822c
```

Replacing `37` with `3720` parses as 7 but fails R2. Supplying the same fee row twice to the fold fails R4. Deleting the fee leaves exactly A, with no branches above it.

For an engine-only check, use one raw key `61` and a zero-length value. Wrap with C = `54` (hex), G = Z and V = 1. The first line is bare and the second wrapped.

```text
06015720c721b09e2591388ee58c5729a0780ad8b0f4a837f3a09d682529bf52aa25c7e6656f04638475c7845098b866
342a900ce8fb1054020da7ab9696c4a0bfac00accff1536085e3f699815e4d3936ec93e55ca6ba5912b34b705fde4fbd
```

## 4. Publish and recover

**R6. Bound and stage.** Staging builds the next view and record privately. Check the following before writing.

| Check | Refuse when |
| --- | --- |
| Configuration | Seal key length differs from 32 bytes, reader lease limit or staging limit is zero, resident limit is below staging limit, or the chain name is not 1 to 64 bytes long (as in R4). |
| Identity | Height overflows or skips the next number, the claimed ID differs from execution, or the parent or prior checkpoint differs from the view. |
| Root | A due block carries no signed component, or a block that is not due carries one. |
| Record | The configured limit is below 220 bytes or the evidence or encoded record exceeds it. The 220-byte minimum covers length and magic (14), heights and IDs (160), two presence flags (2), three lengths/counts (12) and checksum (32). Two present roots add 96 bytes. |
| Capacity | Staging exceeds its allowance, publication would exceed the memory budget including retained edits and reported host state (the node's in-memory data), or the disk reserve would be breached. |

**Record layout.** Integers are big-endian. Digests are 48 raw bytes.

| Order | Field | Bytes |
| ---: | --- | ---: |
| 1 | Length of the whole record, including this field and the checksum | 8 |
| 2 | ASCII `PFWAL2` | 6 |
| 3 | Height | 8 |
| 4 | Parent ID, then block ID | 48 + 48 |
| 5 | Height of the prior checkpoint, then its wrapped root | 8 + 48 |
| 6 | Flag 1 and the bare root, or flag 0 alone | 1 or 49 |
| 7 | Flag 1 and the wrapped root, or flag 0 alone | 1 or 49 |
| 8 | Evidence: length, then bytes | 4 + n |
| 9 | Number of receipts, then for each its length and bytes | 4 + … |
| 10 | Number of net edits, then the edits sorted by raw key | 4 + … |
| 11 | SHA-256 of all bytes before this field | 32 |

One edit has these parts in order: one byte, 1 for put or 2 for delete. The 4-byte key length, then the key. One flag byte, 1 if the parent had the row, followed in that case by the 48-byte `H(2, old value)`. For a put, the 4-byte length of the sealed value, then the sealed value.

Local seals are byte 1, a 48-byte HMAC-SHA3-384 and the value. The MAC covers ASCII `postfiat.transactional-store.value.v1`, bytes `00 00 08`, ASCII `state_v1`, BE32 key length, key, BE64 value length and value. The fixed prefix names the store. Keep both zero bytes and the length byte 08 before the eight bytes of `state_v1` to match the initialized MAC. Verify before trusting stored bytes. R4 hashes the original value.

**R7. Commit in order.** Write the complete `PFWAL2` journal record, call `sync_all`, advance the optional witness from parent to child, then install the view and return the tip. Once writing begins, failure leaves the writer stopped until reopen. A timeout leaves the outcome uncertain.

**R8. Reconcile before retrying.** Reopen under the writer lock. If a witness is configured, recovery must find its height and matching ID in the verified history. Stop on conflict or missing ancestry. Advance a lagging witness through verified successors one by one and recheck its final tip.

| Journal observation | Action |
| --- | --- |
| Complete record | Check framing and checksum. Rebuild the record from its evidence and compare every byte. |
| Short interior segment | Stop. A later segment cannot justify skipping an incomplete predecessor. |
| Partial final append | Validate the available prefix and require witnessed ancestry if configured. Truncate to the verified boundary and sync. |
| Damaged complete record | Stop unless every condition below holds. |

The damaged-record exception requires all three checks.

1. The failure is invalid data in a bounded suffix consuming the remaining bytes of the last segment.
2. Recovery has verified the witnessed ancestor. The witness independently confirms this exact damage using the verified tip, segment, offset, length and SHA-256 of the suffix.
3. The witness still reports the same tip it reported at open. Only then may recovery truncate and sync.

For example, after a lost response to block 42, verify the durable tip. At 41 resubmit 42 against that parent. At 42 only an identical ID **and identical evidence bytes** count as a retry, and the engine still checks readiness including the witness. It neither executes nor appends again. At 43 reconcile history first. Sending 42 now fails as stale, just as sending 44 at 42 fails for a gap.

**R9. Preserve later writes during compaction.** Briefly exclude writes and switch journals. Keep a fixed snapshot at that boundary (the cut). While the checkpoint worker copies those rows into a packed file, accumulate later edits in a separate map (the overlay). Install the pack with the overlay. A delete after the cut must hide the packed value. A subsequent recreation must expose the new bytes. A writer that pauses to let a sibling open the store is called parked. It releases ownership and must revalidate its generation before reuse.

A one-row deletion can still require a sync, space for overlapping generations and memory for a retained deletion. Measure resident index and host state, overlay growth, cold reads, sync latency, pack build time and verified reopen separately. A row count alone yields neither a deadline guarantee nor a storage runway.

### Local work limits

`Config::with_work_limits` in `crates/state_engine/src/api.rs` rejects zero limits. The keyed node sets the following ceilings in `crates/node/src/keyed_ledger/runtime.rs`. They control host capacity. No limit changes the root format or lets a validator skip verification.

| Work | Node setting | Enforcement |
| --- | ---: | --- |
| Raw changes per staged record | 262,144 | `codec::stage` checks before key hashing, including repeat writes. |
| Incremental tree reconstruction | 128 MiB | A shared atomic allowance charges branch allocations and packed subtree expansion across all workers in addition to the staging limit. Exhaustion stops before WAL append. |
| Final checkpoint rebase | 8,192 distinct late paths | `finish_checkpoint` returns WouldBlock before draining a larger overlay or changing `CURRENT`, the small file that names the installed pack. Retry at the next certified cut against the durable journal. |
| Background compaction | 4 MiB per cooperative slice | `Checkpoint::build_generation` yields before the next closed-WAL record or packed row crosses the slice. A single larger item runs alone under the record limits. |

`Tree::patch` partitions sorted paths by successive prefix bits, splitting work with Rayon above 64 changes. Untouched children reuse their digest. These partitions share a writer and a root. There are no independent consensus shards. The block still waits for changed paths, root comparison and journal sync. Background compaction copies the full cut. Cooperative yielding cannot bound a disk stall. The node schedules cuts every 32 blocks and can fall back to synchronous work after eight blocks of lag.

Run `cargo test -p postfiat-state-engine --features work-counts --test resources incremental_commitment_work_sample -- --ignored --nocapture --test-threads=1`. The sample measures one insert over 16, 2,048 and 16,384 rows in isolation. Compare hash, node and visit counts separately from elapsed time. The default test `commitment_work_stops_before_publication_and_compaction_can_retry` checks failure before publication, an over-budget rebase, installation at the next certified cut and reopening at its verified tip.

## 5. Rule → code → test

Paths below are relative to `crates/`. E denotes `state_engine`, N denotes `node/src`, and T denotes `types`. Tests exercise the indicated cases, without proving every branch.

| Rules | Implementation | Regression case |
| --- | --- | --- |
| R1 | T `src/core_chain.rs` genesis checks, N `state_commitment.rs::ordered_history_inner_root` | N `state_commitment.rs::streaming_roots_match_buffered_canonical_order` checks v1, v2 and v3 against independent buffered inputs |
| R2–R3 | T `src/keyed_ledger/mod.rs` · `decode`, `Mirror::pending_attached`, `replaced` | T `tests/keyed_ledger.rs` · `rejects_gaps_unknown_tags_and_noncanonical_values`, `replacing_maps_and_committing_an_old_speculative_branch_is_lossless` |
| R4 | E `src/digest.rs` · `bare_root`, `sorted_fold`, `wrap` | N `keyed_ledger.rs::fixed_sbk1_root_for_utf8_fee_and_activation_height`, E `tests/roots.rs::canonical_vectors_and_duplicate_rejection` |
| R5 | N `keyed_ledger/certified.rs::checked_block`, E `src/codec.rs::stage` | N `validator_loop_tests.rs::keyed_ledger_commit_updates_transactional_tip_sidecar` exercises publication. The refusal itself (`signed root mismatch`) has no named test yet |
| R6–R7 | E `src/api.rs::Config::new`, `src/codec.rs::stage`, `src/store.rs::publish` | E `tests/durability.rs` · `record_limits_old_seal_and_surplus_changes`, `retry_and_rejection_do_no_second_execution_or_journal_io` |
| R8 | E `src/store.rs` · `open_locked`, `scan`, `verified_record`, `verify_durable_tip` | E `tests/durability.rs` · `every_byte_cut_of_uncertain_last_record`, `witnessed_corrupt_final_requires_bound_external_reconciliation` |
| R9 | E `src/store.rs` · `begin_checkpoint`, `Checkpoint::build`, `finish_checkpoint`, `resume_writer` | E `tests/durability.rs::two_compactions_with_live_writer_pinned_delete_recreate_and_old_current`, N `keyed_ledger/engine_reload_tests.rs::another_writer_invalidates_parked_handles` |

Run the engine vectors and crash cases with `cargo test -p postfiat-state-engine --test roots --test durability`.

## 6. Proposal: one owner of the open store

**SPEC ONLY.** Nothing in this section is in force until every test in its last table passes. R1 to R9 say how one block is written and recovered. They leave open who holds the files between two blocks, and that turns out to decide much of the speed.

**Two stores.** The *journal* is the `PFWAL2` record of R7, and with its packed rows it holds the accounts. The *node store* is a redb database beside it. It holds blocks, batches, receipts and all state outside the ledger. Today no process holds the node store while idle. Callers inside one process share an open handle, and some answers come from a cache, but the last caller closes it. Each close of a writable handle rewrites the allocator state and forces it to disk.

**What was measured.** In a lab trial with 200 payments at once, six validators on one machine and 16 connections for each, the six together forced 212 writes to disk per payment, nearly all from opening and closing. With the node store held open the same load forced 21. This was a single run on test data. It shows where the time goes and proves no rate.

Three terms are used below. The *owner* is the running validator process. The *payment view* is an immutable copy in its memory of what wallets ask for. It is separate from the engine view that R7 installs. The *pending mark* is a record in the node store saying that a block is saved there and its tip is not yet published. It holds the evidence, net edits and receipts of that block, so that a restart can compare its own result with them.

**OWN-1. One process owns the node store for its whole life.** The validator opens it once at start, recovers under R8, and keeps it open until the process ends. No other process opens it meanwhile. The operating system releases the file lock when the process ends, also after a crash. The next start recovers before it answers anyone.

This replaces parking for a running validator: under R9 a writer can release the store so that a sibling opens it, and under OWN-1 no sibling does. Parking stays for tools that work while no validator runs. Reader leases of R6 stay as they are. Under this section only threads of the owner take them.

**OWN-2. Wallets are answered from the last published block.** The payment view holds one height, its block ID, the account rows and the receipts of that height. Receipts of older blocks come from a read snapshot of the node store that the owner took at that same height and keeps until the next view. Every answer names its height. The commit replaces view and snapshot together as its last step. Nobody watches a file for changes.

**OWN-3. The order of saves for a block stays as it is.** The pending mark, too, exists today. The table follows block N, whose parent is N − 1. "Saved" means forced to disk. The last column says what the next start does when the process ends after this step and before the next is complete.

| Step | Saved after it | A balance or receipt question gets | A payment of block N sent again gets | Next start |
| --- | --- | --- | --- | --- |
| 0. Block N certified | The validator's own vote and lock. Nothing of N in these two stores | Height N − 1 | In progress at N | Serve at N − 1 and fetch the certified block N again |
| 1. Node store commit | Block, batch, receipts, state outside the ledger and the pending mark, in one transaction | Height N − 1 | In progress at N | Execute N again in memory, compare with the pending mark, then steps 2 to 5 |
| 2. Journal record | The record of R7, with the accounts of N | Height N − 1 | In progress at N | Verify the record under R8 and compare it with the pending mark, then steps 3 to 5 |
| 3. Witness. The node configures none, so this step is empty there and exists only in the engine | The witness reports N | Height N − 1 | In progress at N | Verify that both agree, then steps 4 and 5 |
| 4. Tip published | The record that ties the journal to block N. The same transaction removes the pending mark | Height N − 1, until step 5 | In progress at N | Build the view of N |
| 5. View and snapshot replaced | Nothing new | Height N | Final at N, with its receipt | Build the view of N |

Five cases lie between or beside the steps.

| Case | Rule |
| --- | --- |
| The journal record is cut off in the middle | R8 removes the partial record. The start continues as after step 1 |
| The journal record is complete but damaged | R8 stops the start, except under its three conditions |
| Step 1, 2, 3 or 4 reports an error | The save may have happened or not. The owner signs and answers nothing more and ends its process. The service manager starts it again, and the start recovers as after a crash. The stores are never reopened inside a running process, because other threads could still use the old handles |
| Only step 5 fails | Repeat it. Until it succeeds, answers keep height N − 1 and the owner reports itself as behind |
| A compaction installed a new pack, but its record in the node store is missing | The start verifies the pack under R8 and writes that record before it serves |

While the owner recovers at its start, every question and every payment gets "recovering, try again".

**No second payment.** Step 0 begins at the moment this validator has checked a certificate for block N. For the proposer that is when the votes reach the quorum, for the others when the certificate arrives. The function that checks the certificate enters block N in a list in memory, before anything is applied: its payments, the accounts that pay in it or whose keys or settings it changes, and the coins it spends. An account that only receives money is not entered, because two payments to one shop do not disturb each other. The entry is removed at step 5. If block N cannot be applied, the process ends as above. Before step 0 a validator does not know that the block is final, and the payment is an ordinary pending one.

From step 0 to step 5 this list decides. A payment of block N gets "in progress". Another payment, or a FastPay promise, that uses an entered account as payer or an entered coin **waits** until step 5. Then it is examined against block N like any other. While the list of block N is still being made, every new payment waits, because the validator does not yet know which accounts it contains. The wait ends with the deadline of the request. Only then does the answer say "try again", and nothing was stored or promised. No waiting request holds a lock that steps 1 to 5 need. Nothing is ever judged by the old view when it depends on an entered account or coin.

**After a crash at step 0** the list is gone, but the validator's vote is on disk. If its stored votes name a height above its last saved block, the validator accepts no payment and gives no FastPay promise until it holds a certified block of that height. This may be another block than the one it voted for. Without this rule it could promise a coin that the certified block N already spends. It answers questions at height N − 1 meanwhile, and fetches the block from the others. If it never voted for N, it did not take part in the certificate, and the general limits for faulty and slow validators cover it.

Before the crash a payment of N may have been waiting in the queue. A payment sent again can then enter the queue a second time, but it cannot be executed twice: when block N arrives, the account's sequence or the coin's version moves on, and the copy is refused.

A journal ahead of the node store is a conflict and stops the start. No grouping of writes may therefore move step 2 before step 1.

**OWN-4. Save together what belongs together, and first what others rely on.** Steps 1, 2 and 4 are the only durable commits that an ordinary block needs in these two stores: two redb transactions and one journal record. One redb transaction can make the operating system force the disk more than once. Both numbers are reported, and only the three commits are the limit. The queue of waiting payments, the outbox for other validators and the files of a compaction have their own forced writes, which this section does not change. They are counted separately. Reading, answering and checking a payment force none. Blocks that change the validator list or the private pool also save the files of those parts, as today. Three records outside the block keep their own forced write:

| Record | Saved before |
| --- | --- |
| Vote and its lock | The vote leaves the validator |
| FastPay promise, a validator's signed undertaking to honor one payment | The promise leaves the validator |
| Signing position, the last height and round signed | The validator signs again after a restart |

**OWN-5. Everyone else asks the owner.** The RPC program and the tools use a local socket that only the same operating system user can open. The RPC program never opens the files itself. Every method that reads the stores today is passed on by its name, with request and answer unchanged. Methods that sign or that belong to the private pool stay with the service that has them today.

| Situation | What happens |
| --- | --- |
| Owner running | The question goes through the socket |
| Owner starting or recovering | It holds the file lock and answers "recovering, try again" |
| Owner absent | The RPC program answers "validator not running". Wallets use another validator's RPC. Today it can still give some answers from the file. We give that up, because the accounts are not in the node store and a reader could delay the validator's start |
| Tool, owner absent | It takes the exclusive lock, also when it only reads. A validator started meanwhile tries again for its limited waiting time, then exits with that reason |
| Second validator on the same directory | It does not get the lock and exits with that reason |

**Source.** The XRP Ledger server publishes each validated ledger as an immutable object and answers from it ([`LedgerMaster.cpp`](https://github.com/XRPLF/xrpld/blob/11de3ab5c29e4b5a985922738f21adea3ff0c312/src/xrpld/app/ledger/detail/LedgerMaster.cpp#L366-L371)). We take the published view. We do not take its way of acquiring a missing ledger from peers, because R8 replays our own certified blocks.

**What stays the same.** Roots, record bytes, checksums, R7 and R8. A validator with this change and one without it hold the same root at every height and can run in one network.

**Tests that put this section in force.** Until all of them pass, the code is built only behind a switch at compile time that is off. None exists yet. The names are fixed here so that a later check can look for them.

| Rule and step | Test to write | It passes when |
| --- | --- | --- |
| OWN-1 | `owner_opens_store_once` | 100 blocks with payments and questions count one open and no close |
| OWN-2 | `answers_name_one_height` | Questions during commits and checkpoints never mix two heights |
| OWN-3, step 0 | `crash_before_store_commit` | The start is at N − 1 and N is applied once |
| No second payment | `no_promise_until_the_voted_height_is_known` | After a restart with a stored vote for N, a FastPay promise on a coin that N spends is refused until a certified block N is there, and works after it if the coin is still unspent |
| OWN-3, step 1 | `crash_after_store_commit` | N is replayed and its root equals the certified one |
| OWN-3, step 2 | `crash_after_journal_sync` | N is not executed into the journal twice |
| OWN-3, step 3 | `crash_after_witness_advance`, engine only | Witness and journal agree on N |
| OWN-3, step 4 | `crash_after_tip_publication` | The first answer names N |
| OWN-3, beside the steps | `torn_record_and_failed_commit` | A cut record, a reported error at steps 1 to 4 and an unrecorded compaction each end at N, applied once |
| OWN-3, step 5 | `view_replacement_fails_once` | Answers stay at N − 1, the owner reports itself behind, then N appears |
| OWN-3, sent again | `resend_at_every_step` | One debit, and the answers of the table at each step |
| No second payment | `conflicting_payment_while_saving` | A second payment by the same payer or a FastPay promise on the same coin waits, is examined against block N after step 5, and is never accepted before it |
| No second payment | `shared_recipient_does_not_wait` | 200 payers pay one shop while blocks are saved. None waits for another, and none is refused |
| No second payment | `waiting_requests_hold_nothing` | With all request places waiting, steps 1 to 5 finish as fast as without them |
| OWN-4 | `durable_commits_per_block` | Three commits in the two stores, plus the named records. Forced writes of the operating system are reported beside it |
| OWN-4 | `power_loss_after_each_save` | The test records every write and every forced write. It then rebuilds the disk without the writes that were not yet forced, at each point, and starts from it. No vote, promise or signing position seen by another party is missing |
| OWN-5 | `rpc_opens_nothing` | The RPC program opens neither store, with the owner running, recovering or absent |
| OWN-5 | `second_owner_refused` | A second validator and every tool, also a reading one, exit with the reason |

## Appendix: Academic Literature & Standards

The appendix compares three costs in order. QMDB [1] addresses tree updates, RainBlock [2] addresses read latency and LMDB [3] addresses reader isolation. Each numbered row describes how far the corresponding comparison applies here.

1. [QMDB: Quick Merkle Database](https://arxiv.org/pdf/2501.05262) — Isaac Zhang, Ryan Zarick, Daniel Wong, Thomas Kim, Bryan Pellegrino, Mignon Li, Kelvin Wong, LayerZero Labs (2025).
2. [RainBlock: Faster Transaction Processing in Public Blockchains](https://www.usenix.org/system/files/atc21-ponnapalli.pdf) — Soujanya Ponnapalli, Aashaka Shah, Souvik Banerjee, Dahlia Malkhi, Amy Tai, Vijay Chidambaram, Michael Wei (2021).
3. [LMDB / Copy-on-Write B+Tree Storage Architecture](https://www.symas.com/lmdb) — Howard Chu / Symas (2024).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Separate the cost of updating authenticated state from repeated disk tree rewrites. | SBK1 commits keyed rows and journals incremental updates. | `crates/state_engine/src/digest.rs` · `bare_root` and `crates/state_engine/src/store.rs` · `publish` | Resident index, checkpoint rewrite and restart costs remain. QMDB performance does not transfer. |
| 2. Move authenticated reads off the critical path and reconcile stale witnesses. | Execution verifies against a specific parent and publishes a checked root. | `crates/node/src/keyed_ledger/certified.rs` · `check_parent`, `execute` | No distributed prefetch tier, stale witness repair or cross-block pipeline guarantee. |
| 3. Copy-on-write snapshots isolate readers from a writer. | A pinned cut and later journal changes preserve different views. | `crates/state_engine/src/store.rs` · `begin_checkpoint`, `resume_writer`, `finish_checkpoint` | The custom journal has its own recovery rules. LMDB reader slots, map resizing and transactional range semantics do not apply. |
