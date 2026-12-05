# Ledger state by key — node source inventory

Companion to the [design and acceptance rules](ledger-state-by-key-v1.md). Source locations refer to revision `bdf79d75d` unless another revision is named. This is the working inventory for the port. R44 requires the completed inventory to account for indirect reads and signed evidence before a validator can use the result.

## Source inventory at the reviewed base

All lines are at `bdf79d75d`. "Whole-ledger read" means: decode the one `ledger` value, 47 MB at the archived tip.

### A.1 The store

| What | Where | Change |
|---|---|---|
| The table and its fixed keys `ledger`, `governance`, `shielded`, `bridge`, `node_state` | `crates/storage/src/transactional.rs:81`, `:103-110` | State moves to keyed tables. `node_state` stays one local row |
| Read one whole value, check its tag, decode | `current_state_raw` `:1220-1237`, `ledger()` `:1245-1247`, `NodeStore::read_ledger` `crates/storage/src/lib.rs:478-486` | `get(namespace, id)` returning one entry. `read_ledger` does not exist on the new chain |
| Write whole values in the block's transaction | `write_current_state` `:3948-3965`, `insert_state_json` `:4029-4046`, `encode_json` `:4395` | Write the block's write set, staged nodes and root record in the same transaction |
| Size limits of 256 MiB | `MAX_CURRENT_STATE_BYTES` `:68`; `MAX_STATE_FILE_BYTES` `crates/storage/src/lib.rs:78`, checked by `validate_state_file_value_size` `:122-129` | Removed for state. Replaced by a size cap per entry (R21) and a cap on a block's write set (R19) |
| Integrity tag over each stored value | `authenticated_value` `:4304`, `decode_authenticated_value` `:4319` | Kept, per row |
| Whole-store integrity scan and checkpoint import | `verify_logical_integrity` `:2195`, `verify_and_mark_full_integrity` `:2800` | Gains the `verify-state` recomputation (R15) |

### A.2 The state root

| What | Where | Change |
|---|---|---|
| The root: one SHA3-384 over one byte string built from everything, every list sorted on each call | `replicated_state_root_v2` `crates/node/src/state_commitment.rs:35-107`; `append_ledger_state` `:1284`; `append_shielded_state` `:2126`; `append_bridge_state` `:2219`; `append_governance_state` `:1122` | Replaced by the tree root of 2.3 and the header root of 2.5 |
| The fences inside the root, with certificates under commitment version 2 | `:1834-1841` | A logical fence uses bounded keyed rows under R20 and R21 |
| Supply-cap check inside every root | `:44`, `verify_global_issued_asset_supply_caps` `:580-650`, `global_issued_asset_supply` `:651` | The running totals of R11; the whole-collection sum moves to `verify-state` |
| Native supply sum around replayed effects | `native_pft_live_total` `crates/node/src/block_replay_wallet.rs:3127`, used at `:2235`, `:2283`, `:2360` | The same |
| Legacy root variants kept for replaying the old chain | `state_commitment.rs:109-478`, `:1043`; chosen in `crates/node/src/storage_commit.rs:2033-2092` | Not carried. The new chain has one root function from block 1 |
| Root computed for the proposal, again for the commit, a third time by a voter | `crates/node/src/batch_snapshot.rs:52-61`; `storage_commit.rs:2114-2131`; the voter's rebuild at `crates/node/src/block_finality.rs:4504` | Reuse a stage or recompute on miss (R3) |
| In the block id and every vote | `crates/ordering_fast/src/consensus_v2.rs:348`, `:1459`; format `:1659`; legacy certificate `crates/node/src/consensus_artifacts.rs:1436` | Unchanged |

### A.3 Readers outside the block path that depend on the root's form

| Reader | Where | What it needs | Change |
|---|---|---|---|
| Finality proof library and the egress guest | `crates/pfusdc_proofs/src/lib.rs:363`, `:436`, `:145`, `:208` | 48 bytes, equal to the committed block's | Same field width. Pin the new domain and trust anchor. |
| Lane-export proofs | `crates/pft_lane_proofs/src/lib.rs:82-110`, `:154`, `:204-206` | The same | Same field width. Pin the new domain and trust anchor. |
| Uniswap-receipt proofs | `crates/pftl_uniswap_proofs/src/lib.rs:343-346` | Exactly 48 bytes, hashed into a commitment | Same field width. Pin the new domain and trust anchor. |
| Public-value layouts | `crates/types/src/pfusdc_tier4_types.rs:1533`, `:1572`, `:1644`, `:1702` | A 96-hex field | Same field width. Pin the new domain and trust anchor. |
| Ethereum contracts | `crates/ethereum-contracts/src/PFTLFinalityVerifierV1.sol`, `ThresholdMintSettlementVerifier.sol`; `PFTLReceiptFinalityVerifierV1.sol` and `V2` | A 48-byte field in the first two; a non-zero 32-byte commitment to it in the receipt verifiers | Same field width. Pin the new domain and trust anchor. |
| Solana verifier | `solana/pfusdc-egress-verifier/src/values.rs:57` | A 48-byte field | Same field width. Pin the new domain and trust anchor. |
| Snapshot manifest, import and restore | `crates/types/src/core_chain.rs:873`; `crates/node/src/batch_snapshot.rs:1505-1549`, `:4059`, `:4105`; file list `crates/node/src/lifecycle_queries.rs:127-148` | Restored root equals the manifest's | R24 snapshot format |
| Whole-chain replay | `verify_replayed_blocks_with_exports` `crates/node/src/block_replay_wallet.rs:2161`; `scripts/release-replay-check` | Each block's root | Re-executes with keyed state; ends with `verify-state` |
| Read summary of #491 | built `crates/node/src/rpc_read_summary.rs:133`, written from `crates/node/src/storage_commit.rs:2845`, read `:182` | Trusted only if its tip, root included, equals the tip record | Built from the entries `status` needs, read by key. It stays unsigned and outside the root |
| Wallet proxy, SDK, wallet | `wallet-proxy/rpc-routing.js:1467`; `crates/rpc_sdk/src/response_validation.rs:18-21` | A 96-hex string, compared between servers | Same field width. Pin the new domain and trust anchor. |

No reader outside the node proves a ledger entry against the PFTL state root today. Every exit is proven against a separate per-block root. New-chain consumers must still check the new domain and checkpoint.

### A.4 Whole-ledger reads and writes in the node

These are the call sites outside tests that a text search finds at `bdf79d75d`. A reader that reaches the ledger another way would not be in this list; the access inventory and build check in R44 is what closes that gap. Inline test modules are left out. There are 89 lines that call `read_ledger()` in 32 files and 26 that name `read_fastpay_ledger(` in 9 files (the definition and import lines included). Each call decodes the whole ledger. Each becomes reads of the entries it uses.

| Group | Where (file: lines) | Becomes |
|---|---|---|
| Apply a finalized block | `batch_snapshot.rs`: 651, 1103 | The procedure of 2.7 |
| Build or rebuild a proposal; admit a transaction; prune the mempool | `mempool_proposals.rs`: 1309 (`admission_base_ledger`, called at 49, 224, 386, 563, 733, 810, 914, 1095, 1166, 3126), 1803, 3352, 3896, 4306, 4386, 4488, 4613 | Admission reads the sender's account and the entries the transaction names |
| The business view with pending fast-payment effects | `fastpay_recovery_node.rs`: 1262, 1280, 1305, 1325-1332, 2152, 2196, 3087, 3132, 3321 | A local overlay of entries for read calls and admission; the vote and certified-block paths of 2.7 |
| Scan every confirmed fence against the anchor index, several times per block | `fastpay_pre_state_effects_for_next_block`, `block_replay_wallet.rs`: 2894-2925 | Durable obligations under R29/R38 |
| Scan every fence for an input | `owned_transfer_recovery.rs`: 726-741; capacity check 719-724 | One lookup per input of `fastpay_fenced_input`. Replacing the 65,536-fence cap requires approved R22 economics |
| Full ledger copy to a file after every commit | `storage_commit.rs`: 2788-2833 calling `write_fastpay_ledger_snapshot_sidecar`, `fastpay_recovery_node.rs`: 268 | Removed. Its reader reads by key |
| `status`, account, lines, assets, owned objects, fence status and other read calls | `lifecycle_queries.rs`: 852, 1366, 1948, 2072, 2244, 2442, 2674, 2800, 2951, 3171, 3211, 3233, 3486, 3538, 3704, 3735, 3851, 3919, 3955, 4235, 4366, 4405, 4428, 4483, 4529, 4573, 4636, 4710, 4755, 4799, 4818, 4866, 5539; `fastpay_recovery_node.rs`: 3282; `rpc_cli.rs`: 1403; `b23_facility_queries.rs`: 215, 316; `yolo_target_queries.rs`: 21 | One or a few keyed reads in one read transaction (R23) |
| Replay and history | `block_replay_wallet.rs`: 147, 1880, 2194; `history.rs`: 441 | Keyed execution, block by block |
| Shielded and Orchard actions | `shielded_batch_actions.rs`: 323, 433, 1421; `orchard_policy_actions.rs`: 743, 974, 1610, 1778, 2647; `private_action_admission.rs`: 705; `private_pool_snapshot_points.rs`: 195; `asset_orchard_pricing_reads.rs`: 140 | Keyed reads of nullifiers, anchors, balances |
| Bridges, NAV, vault | `market_bridge.rs`: 5, 72, 208, 462, 502, 919, 1230, 1502, 1522, 1566; `vault_bridge_workflows.rs`: 1069, 1627, 3218; `vault_bridge_conservation.rs`: 484; `pfusdc_tier4.rs`: 43, 242; `ethereum_checkpoint_signing.rs`: 72, 499; `ethereum_receipt_proof_builder.rs`: 47; `external_lane_checkpoint_source.rs`: 206; `external_lane_export_proof.rs`: 61 | Keyed reads of the route, bucket, deposit or receipt named |
| FastSwap and committees | `fastswap_control_signing.rs`: 85; `fastswap_service.rs`: 86, 267; `fastswap_committee_migration.rs`: 155; `fastpay_committee_prepare.rs`: 100, 459; `pftl_swap_service.rs`: 417, 748; `atomic_swap_rpc.rs`: 157, 394 | Keyed reads |
| The vote guard, before every vote | `storage_vote_guard.rs`: 110-118 read the ledger, governance, shielded, bridge and `validator_registry` values directly from the store, not through `read_ledger()` | Preserve the exact parent hash, domain, verification marker and ordered-tip checks (R28) |
| Governance, certificates, migration | `governance.rs`: 97, 2806; `consensus_artifacts.rs`: 5102, 5173, 5241, 5301; `storage_migration.rs`: 247, 545 | Keyed reads. The migration to the transactional store is not needed on the new chain |
| Writers of the whole ledger | `storage_commit.rs`: 2788, 3049, 3206; `storage_migration.rs`: 328, 343, 352, 403, 412; `fastpay_recovery_node.rs`: 2955, 3069; `consensus_artifacts.rs`: 5117, 5188; `history.rs`: 658; `lifecycle_queries.rs`: 831, 868; `mempool_proposals.rs`: 19 | Every writer goes through the one commit of 2.7 with a write set |
| Execution on the in-memory lists | `crates/execution/src/entrypoints.rs` and the 29 other non-test files of `crates/execution/src`; lookups by scan in `market_nav_asset_types.rs`: 4371-4546 | Reads and writes through a state-view interface (slice 4). This is the largest part of the work |

The inventory also includes the Solana exit checker. It searches historical registry updates, amendment activations and redemption state before voting and replay (`crates/node/src/solana_exit_governance.rs:518–542,555–576`). For an active lane, maintain equivalent bounded keyed guards and compare decisions at each historical transition. For a retired lane, verify the signed retirement and settlement. Slice 0b must trace indirect access as well as direct calls.

### A.5 Rule-to-source cross-references

Paths starting with a crate name are under `crates/`. Redb paths refer to the 4.2.0 dependency.

| Rule | Additional source readers and checks |
|---|---|
| R11 | `crates/node/src/block_replay_wallet.rs:2767-2813`, `crates/node/src/state_commitment.rs:601-628`, `block_replay_wallet.rs:3131`, `state_commitment.rs:651`, `crates/execution/src/issued_asset_ledger_helpers.rs:1412-1630`, `state_commitment.rs:760` |
| R21 | `types/src/core_chain.rs:265`, `types/src/market_nav_asset_types.rs:3083–3088,3145–3155` |
| R27 | `ordering_fast/src/consensus_v2.rs:1086–1107`, `types/src/core_chain.rs:936–941`, `node/src/block_replay_wallet.rs:2293–2301` |
| R29 | `node/src/block_replay_wallet.rs:3016–3024,3042–3063` |
| R30 | `node/src/governance.rs:2823–2836`, `node/src/execution_actions.rs:3011–3019`, `types/src/shielded_bridge_governance.rs:1602–1607`, `node/src/consensus_artifacts.rs:1118–1132` |
| R37 | `ordering_fast/src/consensus_v2.rs:343–360`, `node/src/block_finality.rs:4504–4518`, `node/src/block_clock.rs:372–378,409–447` |
| R38 | `execution/src/owned_transfer.rs:591–598,806–815`, `node/src/block_replay_wallet.rs:2816–2843`, `node/src/tests/fastpay_payment_safety.rs:2719`, `node/src/consensus_v2_finality.rs:115–125` |
| R40 | `types/src/fastpay_recovery_types.rs:1811–1820,1990–1999,2085–2096`, `node/src/fastpay_recovery_node.rs:2105–2119,3204–3255,3321–3356`, `types/src/pq_payment.rs:93–120,369–387`, `storage/src/pq_pool.rs:83–117`, `node/src/pq_payment_fixture.rs:91–99`, `node/src/pq_payment_actions.rs:327–349`, `node/src/vault_bridge_conservation.rs:1028–1039` |

## Namespace inventory

Today's ledger is the 53 fields of `LedgerState` (`crates/types/src/market_nav_asset_types.rs:3766-3887`), most of them lists searched front to back (for example `account()` at `:4371`). Each field becomes one namespace, or a fixed single entry when it is one small record. The same is done for governance, the validator registry, the shielded state and the bridge state, which are also single values today (`crates/storage/src/transactional.rs:103-110`).

| Namespace | Key after the namespace | Today | Note |
|---|---|---|---|
| `account` | address | `accounts` list | Balance, sequence, public key, flags. Never deleted in v1 |
| `asset`, `trustline`, `escrow`, `offer` | the id each record already has | lists | |
| `offer_book` | directed asset pair, exact residual price, created height, owner sequence, offer id | sorted candidates | Raw ordered index and matching rules under R2 |
| `nft`, `nft_serial_used`, `nft_collection_policy` | `nft_id`, `nft_id`, policy key | already keyed maps inside the one value (`:3872-3880`) | |
| `owned_object` | object id after a uniqueness audit | current inventory rejects duplicate (id, version) | R7 blocks lossy conversion |
| `fastpay_fence` | `lock_id` | `fastpay_version_fences` list | Retain decision fields and signed-evidence identity under R20; archive the body while a reader still needs it |
| `fastpay_fenced_input` | object id, version | none: found today by scanning every fence (`crates/execution/src/owned_transfer_recovery.rs:726-741`) | Value: the `lock_id` that fenced it |
| `fastpay_reveal` | lock plus version-specific identity | certified reveal list | Verified fields, order/certificate identity and conflict state under R20 |
| `fastpay_revealed_input` | object id, version, reveal identity | overlap scan | Distinct contributing reveals plus a per-input count under R20 |
| `fastpay_policy`; `fastpay_committee`; `fastpay_committee_member` | none; committee epoch; epoch, validator id | one record; a list of at most 64 committees, each holding up to 128 members' keys | Each member row stores that epoch's `(algorithm_id, public_key)` (~2.6 KiB for ML-DSA-87, well under R21), so later validator key rotations do not break older epochs. A committee row holds no keys and no chain identity; `registry_root` excludes chain identity (R25) |
| `supply_native`; `supply_asset`; `supply_asset_family` | none; asset id; family id | none: summed from whole collections on every root (`state_commitment.rs:594-650`) and around every block (`crates/node/src/block_replay_wallet.rs:3127`) | Running totals (R11) |
| `count` | namespace, and owner where the cap is per owner | none: `.len()` of a list, or a scan per owner (`crates/execution/src/owned_transfer.rs:102-165`) | One counter for every cap the code enforces by length today (R32) |
| `history_ordered` | none | the ordered-history accumulator in the root (`state_commitment.rs:88-102`) | Count and accumulator only. Absent in genesis. Seed the first block from the genesis file and the ordered batch commitment under D7. |
| `ordered_batch` | batch id | none: looked up in the history table `ordered_by_id_v1` (`next_ordered_history_commitment`, `crates/storage/src/transactional.rs:1011-1040`) | Needed only while a batch id can repeat (Q10) |
| `recent_block` | height | block-clock history | Time, signing-roster digest, attendance-roster reference under D5 and an optional historical id. At the tip the id is absent (R37). |
| `validator_set_epoch` | signing-roster digest, ordinal | reconstructed historical membership | Immutable ordered id, algorithm, public key and voting weight or threshold inputs. Pin through every reader’s lifetime (R30/R37). |
| `late_vote_seen` | voted height, validator | none: found by reading the late votes of up to 64 stored blocks | Deleted with its `recent_block` |
| NAV, vault bridge, PFTL-Uniswap, fast-lane, finality and route fields | route or record id plus child id for nested maps | lists and maps | Bounded rows including route nonces, packets and returns (R21) |
| `governance_*`, `validator` | per record | one 3.7 MB value; one 24 KB value | |
| `orchard_nullifier`, `orchard_anchor`, `orchard_output`, `orchard_root` | nullifier; anchor; position; index | lists inside one value; the nullifier check scans its list (`crates/types/src/shielded_bridge_governance.rs:356-358`, `:409-411`) | The Orchard note tree itself is unchanged (below) |
| `pq_pool_*` | owner-defined records | committed PQ head, immutable pair pages and separate payment bodies | Rebuild and verify the full indexed pool and wallet artifacts (R40) |
| `bridge_*` | per record | one small value | |

Before freezing codecs, specify the exact key of every namespace and verify the conversion against an archived public snapshot (R7).

**The Orchard note tree is not replaced.** Its hash (Sinsemilla) and depth are fixed by the circuit (`crates/privacy_orchard/src/verify.rs:55`). Its frontier becomes one entry. Nullifiers and anchors become keyed entries, so "was this nullifier used" is one read and not a scan.

## Founder and lane decisions

| ID | Owner and decision | Evidence before approval |
|---|---|---|
| Q1 | Consensus and proof owners select raw SHA3-384 or SHA-384. | Two independent vector sets and maximum-depth SP1 cycles for each. |
| Q2 | Storage owner selects redb or another engine. | Same approved R42 profile, root equivalence and R13 crash boundary. |
| Q3 | FastPay owner and founder set fence lifetime, evidence availability and archive mirrors. | Show every replay guard and signer-status reader still works after allowed deletion. |
| Q4 | Private-pool owners decide carry, exit or drain for each pool. | R40 spend/exit, backing and spent-claim rejection fixtures. |
| Q5 | Signature and asset owners select identity mapping or old-key compatibility. | Injective mappings for every beneficiary, escrow and owner reference, with domain-bound claims. |
| Q6 | Lane owners and founder sign the disposition of each source namespace. | R26 typed source manifest, authority for disputed claims, lane backing and carry/exit audit. |
| Q7 | Founder authorizes native supply and named allocations. | Independent audit reconciles old assets, unclaimed custody and new allocations atom for atom. |
| Q8 | Storage and proof owners set the historical proof window. | Pin roots and nodes under partial prune. Preserve old value bytes when a service promises them (R35). |
| Q9 | Market and protocol owners approve ordered index bytes, expiration and range-proof needs. | Ties, bounded maintenance, refunds, price changes and crossed residuals (R2). |
| Q10 | Ordering owner selects parent-bound batch ids or preserves the replay guard. | D7 first-block and replay fixtures. |
| Q11 | Domagoj owns consensus design and review of shadow execution and validator integration. Assign implementers before either starts. | Reviewed validator storage qualification and approved protocol choices for the affected path. |
| Q12 | Consensus, storage and FastPay owners set N1/N2, block and admission limits together. | R19/R31/R42 with compulsory work, dependencies, frame limits and service slots. |
| Q13 | Founder approves the fee and reserve schedule and exhaustion cost. | R22 under the cheapest legal growth workload and cap-edge progress. |
| Q14 | Operators name trusted checkpoint publishers, maximum age and recovery authority. | Refuse wrong, conflicting or stale pins; verify boundary rosters. |
| Q15 | Migration and consensus owners choose continued or reset height. | R41 fixtures for both choices, signed deadlines, genesis parent and activation rules. |
| Q16 | Founder fixes validator hardware, workload/service floor and disk reserves. | Sign R42 before running it; on a profile change publish a new qualification. |
| Q17 | Storage owner approves single-writer operation and archive/recovery duties. | R13/R34/R35 concurrent reads, process kill and durable publication. |
| Q18 | Lane owners approve signature projections and retention. | R20/R44 name each signed preimage, reader and challenge horizon. Split still-required attestations by signer. |
| Q19 | Consensus and FastPay owners name the authority and evidence for restoring a signer. | A lost journal fences voting until R39 proves a complete reconstruction or drain. |

## Operator verification

The operator milestone exposes the same authenticated facts through an offline Python CLI and a running-node interface. For example, after restoring a snapshot, the operator needs the trusted checkpoint, verified tip and reason signing is fenced. The CLI must verify those values with the database offline. The live view reads them from the node’s single database owner. An unsigned status summary cannot authorize voting (R14, R28, R34, R39).

## Source fixtures for the numbered rules

These inputs and expected outcomes supplement the [acceptance table](ledger-state-by-key-v1.md#numbered-rules-and-acceptance-cases). Some require an owner-selected new-chain rule. Use the source revision above when constructing the old-side fixture.

### R2

**Ordered offers.** Index each directed asset pair by exact residual-price ratio, comparing `u64` values through `u128` cross-products, then created height, owner sequence, and offer id. Subject to the market and protocol owners approving ordered-index behavior (Q9 in the owner register), a fee-authorized maintenance request may remove a bounded expired prefix and refund escrow and reserve even if a separate taker fails; invalid blocks publish no cleanup. Check: ties, repricing, exhaustion, repeated cleanup, failed takers, and crossed residuals preserve order and never post a crossing remainder. Light-client best-price claims additionally require a range proof.

### R7

**Lossless projection.** Destination keys are injective, and export audits live object-id uniqueness across every creator before conversion. Preserve owners, balances, sequences, order, evidence digests, and replay facts; a source collision stops migration until a lossless key exists. Check: multiple versions, framed-key collisions, and owner changes preserve all semantics except separately approved offer, recovery, genesis, and lane transformations.

### R11

**Supply and NAV conservation.** Use checked wide integers and keep separate native, asset and family totals.

1. For each touched total, sum each eligible custody delta once. Include accounts, trustlines, open escrows, offer collateral and reserves, owned objects, bridge/lane holds, bonds, private fees, route custody and PQ/Orchard reserves. Reject unknown or duplicate assets.
2. Recompute native supply as prior supply minus independently executed fast pre-state burns and transaction-receipt burns. Count fee-bearing failures. Native supply cannot grow or exceed genesis supply.
3. Enforce applicable asset and family `max_supply` even when only a cap changes. Finalized net asset value (NAV) supply cannot exceed `circulating_supply`.

For example, with prior native supply 100 atoms, a 2-atom pre-state burn and a failed transaction charging 1 atom yield 97. Reject 98 even if someone also increased a balance so the stored balance sum matches 98. Test custody-only transfers, family minting, zero fees and a cap reduction independently.

### R18

**Consumer trust boundary.** Verify chain id, genesis hash, protocol version, namespace, id, value or absence, bare root, wrapper, and accepted height or age. Genesis anchors in the trusted genesis file; later headers require an authenticated certificate under the actual signing roster. Check: wrong-domain, stale-height, modified-value, and wrong-roster proofs fail.

### R19

**Deterministic work meter.** Derive the final write set by last-write-wins, removing unchanged puts and absent deletes. Charge once for each canonical nibble-prefix position in the union of all changed keys’ pre- and post-state paths, including root through lifted terminal or first empty slot, counting a shared prefix once across all changed keys. Charge delete bytes as `1+4+key length` and put bytes as `1+4+key length+4+value length`. Separately meter reads, writes, absent reads, intermediate no-ops and bytes, range candidates, worst-case signatures, certificates, and canonical wire bytes. For parent leaf prefix `0` and inserted key prefix `8`, insertion and inverse each charge `{root, slot 8}`. Numeric limits require signed owner approval. Check: independent engines report identical charges at each boundary and abort one unit above it.

### R20

**Versioned recovery projection.** A reveal supplies signed evidence for a FastPay recovery decision. Dispatch by the active recovery version, subject to D4. V1 preserves certificate identity because signer subsets can change confirmation. The V2 alternative verifies repeats, deduplicates by `(lock,order digest)`, retains the first certificate digest, records conflicting orders, and blocks ambiguity.

Preserve every distinct `(input id,version,reveal identity)` overlap edge while any source reader needs it; unrelated terminal locks cannot clear it.

Retry checks preserve owner, expiry, versions, and recovery conditions. Confirmed recovery uses the verified owner; cancellation requires every advanced object at the expected version under the requester.

The pre-anchor digest binds domain, epoch, lock, order, operation, inputs, decision, and evidence identity; only a detached proof binds eventual anchor id and height. Check: both versions, changed owners, signer subsets, repeats, conflicts, closed reveals, imported status, and checked `version+1` preserve exact source semantics.

### R21

**Bounded records.** Cap every value at 64 KiB while separating import maxima from new-admission maxima. Partition larger legal source structures by input ordinal, committee member, signer, or `(route,id)`, preserving counts and parent digests. Required reconstructions include 2,048 `(32-byte id,u64 version)` inputs at 80 KiB, next versions at 160 KiB, 128×2,592-byte records at 324 KiB, fifteen 4,627-byte signatures at 69,405 bytes, and 8,192 route nonces at 256 KiB. Check: each reconstructs exactly; only newly admitted rows exceeding their applicable cap fail.

### R22

**State pricing.** Before genesis the founder signs usable state bytes, the growth horizon, a minimum cost in burned fees and/or locked capital to exhaust that space, and an affordable ordinary workload. Include growth of existing values, permanent indexes and compulsory writes. Keep room and service for exits and cleanup when state is full. Distinguish refundable reserves from burned fees and reclaimed from resident bytes.

At 10⁶ atoms/PFT, a hypothetical 21 atoms per 2,700 bytes exhausts 200 decimal GB for about 1,556 PFT, roughly 0.0000016% of 100 billion PFT. Today's ML-DSA-65 transfer public key and signature hex alone use 10,522 bytes, or at least 21 fee quanta of 512 bytes, before the 10-atom creation fee and funded reserve. A new recipient starts without a stored key. FastPay charges 25 plus byte, input and net-new-object charges.

Test the cheapest legal mix of account creation, updates and system writes against the signed floor. Fail qualification if a cheaper mix can fill the disk or if a legitimate exit cannot progress at the cap.

### R24

**Snapshot publication.** Export all 4,096 prefixes from one immutable read snapshot or checkpoint. Enforce local limits on encoded and expanded bytes, rows, chunk count, per-row size, temporary disk and simultaneous downloads. Serve each chunk by its digest. After checking every chunk, rebuild indexes and root in staging, then publish atomically.

Keep a reader pinned during a concurrent block, interrupt an import, and offer a manifest that folds correctly but mislabels a singleton. None may publish partial state. If the publisher cannot supply the matching chunk, discard that manifest and restart from an independently acquired one.

### R25

**Nonrecursive genesis.** Derive genesis from a closed source manifest and bare entry root. Neither the resulting genesis hash nor any recursively dependent digest appears in its inputs. Ordered history starts after genesis. Roster digests cover version, epoch, ordered members, algorithms, keys, and threshold inputs but exclude chain identity, which verification binds separately. Pre-genesis registration signs the old checkpoint/domain, target parameters, and unique claim; post-genesis claims sign the final destination genesis. Never edit old signed bytes. Check: independent nested-preimage recomputation and cross-domain roster replay accept only the correctly bound result.

### R26

**Independent import audit.** Verify a closed manifest from pinned old genesis through F using the original registry lineage and certified full history. Refuse missing prefixes, substituted registries and missing page, batch or wallet bodies. The independent auditor enumerates the verified source independently of the exporter and derives the complete sorted destination set, indexes, supplies, allocations, unclaimed custody, ownership, and replay constraints. Inclusion proves one holder, not completeness. Carry open escrow, collateral and reserve, trustlines, NFT used serials, NAV attestor/packet and vault challenge bonds, fast-lane holds, route custody, native external remainder, and both private reserves. Identify unmatched claims, authorized mappings and named allocations. For a rehearsal, remove one PQ page, substitute the initial validator registry, redirect an escrow beneficiary without changing its amount, and omit an off-ledger obligation from the freeze. Each independently prevents publication. A complete manifest must produce the same entries and receipt roots on both audit implementations.

### R27

**Self-contained certified replay.** Replay from the pinned parent with an empty local QC graph and a bounded bundle containing canonical block and header, certificate, prepare/precommit and timeout evidence, referenced QCs, exact transactions, FastPay effects, and witnesses. Local files may locate bytes but cannot repair validity. Reject missing, duplicate, out-of-scope, oversized, or wrong-domain references and recompute payload hashes and signed block id. Check: warm and history-free nodes produce identical roots, receipts, acceptance, and rejection.

### R28

**Exact voting parent.** A signer possesses the exact committed parent and verifies chain, genesis, version, scheduled activation, full-verification marker, parent hash, finalized height, ordered tip, and cleared obligation journal. Check: wrong parent at the correct height, missing marker, stale ordered tip, or incomplete restart reconciliation keeps voting disabled.

### R29

**Durable payment promise.** After acknowledgement, preserve full evidence, promised spendable result, conflicts, and dependency closure across omission, certification, restart, recovery, and roster change. Neither height nor omission discharges the promise.

An outstanding vote, prepare lock, or unsent signature that could certify a conflicting result blocks admission. For mandatory inclusion, that includes omission at the reserved height.

Under deferral, rebuild the spendable overlay from each certified parent while retaining unserved ancestors and children. Contradictions preserve evidence and fence signing. Only D2’s explicit terminal proof releases the obligation. Check: `P` and child `C` remain spendable through several omitting blocks and restart, then anchor without a conflicting certified outcome.

### R30

**Checkpoint signing roster.** Subject to D5, derive height `h`’s signing roster after due pre-execution activations and before governance execution, for both registry updates and numbered-set amendments. Store immutable ordered keys and quorum inputs independently from the post-block roster.

Recompute the header id from its signed fields and match the trusted (height,id) pin before trusting its root. A wrong but internally consistent pin authenticates the wrong history. Operators must agree on distribution, maximum age and how to stop on disagreement. A QC valid only under the post-block roster fails; overlapping signatures pass only when they independently satisfy the actual height-`h` roster. Check: six-to-five transitions, key rotation, checkpoint boundaries, and late attendance select the authenticated historical roster.

### R31

**Composite admission capacity.** Reserve every resource dimension for the complete dependency closure and compulsory non-payment work, including rows, supplies, counters, clock, committee transitions, evidence, and transport. Bounds hold for every permitted parent until anchoring unless a parent is immutably scheduled. One effect with 2,048 inputs, eight outputs, one fence, and guards produces 4,105 enumerated writes; 64 produce 262,720 before other work. Check: an otherwise valid closure exactly at every agreed limit fits. Reject before signing if any dimension exceeds its cap, including one byte above the current 4 MiB transport envelope.

One possible admission mechanism is a reservation in an earlier certified block. It assigns an exclusive (height, slot) to an operation and its evidence digest, locks the complete read/write conflict set and debits all dimensions of a common capacity ledger. This costs an ordered round. A separate admission certificate would need equivalent agreement, availability and interlock with outstanding votes. Test two signers concurrently attempting to reserve the same slot: at most one payment can earn a promise against it. The consensus owner must determine whether either mechanism meets the service promise.

### R36

**Local tree validation.** Starting from an authenticated bare root, derive every consumed child’s kind and hash from a tagged leaf or branch preimage. For lifted leaves verify the full key prefix and slot. Reject empty or singleton internal branches, excessive depth, missing rows, future versions, and parent/preimage disagreement; apply identical checks during deletion promotion. Equal historical hashes do not authorize row retirement. Check: kind, slot, stale-row, missing-row, promotion, reopen, and prune corruptions fail.

### R37

**Lagged block identity and clock (D1, D5).** The candidate retains time and roster data at h while delaying storage of `id(h)` until the next block.

1. Authenticate the proposal’s parent link. For the first block, map its parent marker to the new domain's genesis-parent digest and start with an empty clock. This also applies at nonzero genesis. D1 must settle the marker and initial time under both height conventions.
2. Stage the exact proposed time and late votes before execution. Require increasing time if the parent has a timestamp. Only a voter applies its local future-drift check. A late vote at v requires an active clock, admissible time, the D5 attendance roster, `G < v < h`, `h−v ≤ 64` and a fresh (v, validator), including duplicates in the same block.
3. Check v = h−1 against the authenticated parent link and earlier v against stored history. Validate h−64 before eviction. Fill the former tip's id from the link, retire expired seen keys, and keep each referenced roster until its final reader expires.
4. Commit (h, time, signing-roster reference, attendance-roster reference, id absent). Then wrap the state and compute the header id. At G = 0, height 1 stores no id(1); height 2 can fill it from its authenticated parent link. No signed row is patched.

Repeat the first two blocks at G = F. Accept valid votes at h−1 and h−64, reject h−65 and duplicate votes, and obtain the same root after restart or snapshot replay.

### R38

**Crash-safe admission and reproposal.** 1. Authenticate the proposal, epoch, ancestors, inputs, outputs and absence claims. Compute the bounded ready queue in deterministic order. Reserve ancestors first and allocate distinct slots to parent and child.
2. Check the full conflict set, including absent output ids, balances, caps, policy, supply and governance. Refuse admission when a lock or reservation is unknown, or when the promised delay is no longer achievable under the approved synchrony assumption.
3. Before sending any acknowledgement or vote, durably record its decision and bindings under the same barrier as vote and prepare locks. On restart or timeout, include recorded but unsent decisions. A delayed prepare certificate cannot override this check.
4. Exercise a child arriving first with one slot left, a delayed certificate, an output collision, a locked reproposal and crashes on either side of the journal write. No case may release an incompatible signature.

### R39

**Cross-epoch drain or handoff.** 1. Close admission and in-flight signing, then fence the outgoing keys by epoch. Obtain a signed complete inventory or authenticated empty inventory from every signer in every still-capable epoch. Each seal binds the domain, epoch, cutoff, sequence and retrievable evidence.
2. Verify continuity from the prior seal. Take the union of all records, including minority acknowledgements, ancestors, locks and unsent signatures. A missing signer, journal, body or predecessor seal stops the handoff. The alternative is a replicated backlog with a completeness proof approved under D3.
3. For rotation, drain all promises or have the incoming signers durably adopt the sealed union, spendable effects, conflict vetoes and reservations **before the first vote**. For the freeze, require matching terminal receipts for the full union. A minority record clears only on positive proof that confirmation is impossible and its dependants are cleared.
4. Test an off-ledger quorum payment at cutoff, an unavailable archive, a lost journal, a restored disk and a successor committee with no common members. An affected signer stays fenced until independently verified reconstruction, drain or complete handoff and explicit authority to resume.

### R40

**Imported spendability and backing (D4, D8).** Audit each subsystem, or lane, through its first post-migration use. Orchard is the existing shielded-note pool; the PQ pool is the separate post-quantum payment system.

- **FastPay.** Carry the original signed bytes, old domain and roster/epoch, order or decision digest, true certified anchor height/id, typed import identity and spent-input guards. The SDK verifies genesis membership or later certified membership under its own new-chain tuple. A valid imported claim must work after old validators retire. Reject forged provenance, cross-domain receipt reuse and repeated execution. Current V2 requires `0 < anchor ≤ observation` and binds the old domain in its registry digest. Select a versioned import proof or authorized old-domain settlement.
- **Private pools.** Verify the post-quantum (PQ) pool’s immutable page chain, rebuilt indexes, old anchors, spent serials, wallet discovery bodies and reserve backing. The lane owner must demonstrate discovering and spending or exiting a carried note and rejecting an already spent note. Make an explicit carry/exit decision for Orchard as well.
- **Bridges.** Give every pending deposit and exit exactly one settlement domain. Independently verify backing in both directions, including observed, released, unallocated and burned-but-unsettled claims.

Test a height-zero import followed by an authorized owner spend, a spent private note and an in-flight exit at the cutoff. Missing evidence or lane-owner approval requires a drain or postponement.

### R41

**Typed height migration.** 1. Inventory every local deadline, duration, zero sentinel, historical anchor, activation, foreign height and signed record at the old certified freeze height F. Classify each before choosing a convention.
2. For continuation, set G = F and evaluate carried local deadlines at F+1. For reset, set G = 0: for a local deadline D greater than F, use checked G+(D−F); explicitly mark an already eligible state. Preserve zero where it means “never,” as well as durations, foreign heights and historical provenance.
3. Preserve signed bytes. An old permit needs original-domain verification and one-time migration authorization, authorized reissue, or old-domain settlement.
4. Exercise just before, at and after expiry for offers and refunds, live escrows, challenges, exits and signed orders under both conventions. A mature conditional escrow still requires an authorized finish or cancel transaction.

### R42

**Signed qualification profile.** Use the 11M run as the controlled comparison and the 21M run as the service test. Require the same 250 ms and 20 ms medians at both cardinalities. Only the integrated 21M run can qualify the validator. Before timing, publish payments per second `P`, maximum acknowledgement-to-anchor delay, N1 median `≤250 ms` for 1,000 updates, N2 median `≤20 ms` for ten, tail percentile and timeout, duration `T`, pruning backlog and growth, recovery allowance, and disk reserves; an empty field fails. Run the control and candidate on dedicated 4-vCPU, 8 GB, 200 GB local NVMe against about 21M real rows, completing at least `P×T` payments with six and sixteen validators. Include dependencies, counters, history, evidence, inserts/deletes, competing pruning, memory, categorized disk, restart, kill recovery, and identical durability. Permit final drain only inside the signed lag. Any missed gate rejects the engine/profile and requires a smaller cap, larger validator, or stopped port.

### R44

**Exhaustive dependency inventory.** For every enabled execution, admission, signing, replay, and challenge path, enumerate reads, writes, signed preimages, and retention horizons. Replace each historical dependency with a bounded keyed lookup, authenticated bundle input, or authorized lane retirement. Only a D4-approved projection may strip recovery certificates; all other attestations remain through their last reader, including PQ pages, ordered history, vote guards, and bridge activation/redemption evidence. Check: with whole-state tables, caches, local history, or still-required signatures removed, each path succeeds from declared evidence or fails closed.
