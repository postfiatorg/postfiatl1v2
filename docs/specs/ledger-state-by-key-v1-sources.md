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
