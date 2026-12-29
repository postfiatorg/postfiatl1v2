# Existing execution on keyed ledger rows

The opt-in Cargo feature `postfiat-node/keyed-ledger` exposes a lossless projection and change journal for the current `LedgerState`. The default node keeps its existing Rust collections, execution, root and commit. A genesis with ledger_engine_activation_height and ledger_engine_row_version both set to 1 uses the certified engine profile from height 1.

## Experimental row projection

The archive experiment maps valid, uniquely identified records from the carried-over node. Each key begins with its one-byte namespace. Text IDs use their exact UTF-8 bytes, digest wrappers use their raw bytes and standalone epochs use big-endian u64. Composite identities use the typed tuples in [identity.rs](../../crates/types/src/keyed_ledger/identity.rs). Duplicate identities are errors on both initialization and incremental writes. Reload preserves all fields and reconstructs unordered collections in raw-key order.

| LedgerState collection | Identity | Treatment of order in finalized state |
|---|---|---|
| accounts | address | Unordered. Transfers address the account. |
| asset_definitions | asset_id | Unordered. Execution resolves the issued asset by ID. |
| trustlines | trustline_id | Unordered. Pruning a line deletes its own entry. |
| escrows, nfts, offers | escrow_id, nft_id, offer_id | Unordered. The order book breaks price and time ties with the offer ID. |
| nav_assets, nav_reserve_packets, nav_redemptions | asset_id, packet_id, redemption_id | Unordered. Finalization identifies the packet and pays all eligible challenge bonds. |
| nav_proof_profiles, nav_attestors | profile_id, address | Unordered. The pinned-policy resolver rejects an ambiguous result without a unique active profile. |
| yolo_target_registrations, yolo_target_receipts | registration_id within each namespace | Unordered. |
| market_ops_policies | program, policy, parameter, venue, pool, hook, activation epoch | Unordered. Envelope execution tests for existence of a matching policy. |
| market_ops_envelopes | asset_id and epoch | Unordered. The ledger prohibits two envelopes for the pair. |
| fx_fix_states, fx_fix_reservations | packet hash, reservation_id | Unordered. |
| vault_bridge_receipts | receipt_id | Predecessor link. Redemption top-up takes the first eligible receipts until funded. |
| vault_bridge_bucket_states | bucket_id | Predecessor link. Solana exit selects the first bucket matching its payout predicate. |
| vault_bridge_allocations, vault_bridge_redemptions | allocation_id, redemption_id | Unordered. Supply allocation release sorts by creation height and allocation ID. |
| vault_bridge_deposits | asset_id and evidence_root | Predecessor link. The lifecycle selection may match more than one deposit under a policy. |
| pftl_uniswap_routes | route_id | Predecessor link. The NAV overlay allocates shared settlement backing in route order. |
| pftl_uniswap_source_custody, pftl_uniswap_receipts | (route_id, asset_id), receipt_hash | Unordered for execution. |
| owned_objects | object ID | Unordered. A swap removal moves another object in local memory. |
| fastpay_recovery_committees, fastswap_committees | committee epoch in each namespace | Predecessor links. Committee activation and signing consult the last committee. |
| fastpay_recovery_reveals, fastpay_version_fences | certificate_digest, lock_id | Unordered. Decision selection sorts eligible reveals. Local speculative rollback has a separate application sequence. |
| reveal and fence certificate bodies | certificate_digest in shared namespace 55 | Unordered. Owner metadata carries an optional reference. |
| fast_lane_reserves, fast_lane_deposit_receipts, redeemed_fast_lane_exit_claims | asset ID, deposit ID, exit claim ID | Unordered. Checkpoint construction sorts contributing IDs. |
| fast_lane_asset_rules, fast_lane_holder_permits, fastswap_policy_snapshots | rule_hash(), permit_id, policy_hash | Unordered. Execution selects the registered digest or permit. |
| fast_lane_prepare_fences | committee epoch and policy epoch | Unordered. Registration requires a unique pair. |
| fast_lane_checkpoint_anchors | checkpoint_id() from the signed checkpoint | Predecessor link. New anchors extend the last checkpoint. |
| ethereum_arbitrum_finality_states, arc_finality_states, fast_ingress_campaigns | route_profile_hash and route_epoch | Predecessor links. Carried-over execution also selects the first matching policy hash without specifying an epoch. |
| beacon_finality_states | route_profile_hash and route_epoch | Unordered. The beacon update selects both fields. |
| external_lanes | lane_id | Unordered. Releases and exports name a lane. |
| collected_private_fees, additional_solana_routes, nfts_by_id, used_nft_serials, nft_collection_policies, asset_bridge_holds, revoked_fast_lane_holder_permits | existing map key | Unordered. |
| fastpay_recovery_policy, fastswap_activation_height, solana_route | singleton namespace | An absent value has no entry. |

Each predecessor is a separate small row under namespace 128 + the data tag and the same record identity. A missing predecessor denotes the first element. Decode requires exactly one chain containing all records. The storage format keeps nested fields and signed arrays in their original order. The table covers top-level ledger collections. [Order links](../../crates/types/src/keyed_ledger/order.rs) · [Vault execution](../../crates/execution/src/nav_vault_asset_execution.rs) · [Order book](../../crates/execution/src/fees_offer_planning.rs) · [Checkpoint execution](../../crates/execution/src/fastswap_checkpoint.rs)

Values use the slice's compact typed JSON. Certified metadata prefixes its tuple with marker 0 for no body, or marker 1 plus the big-endian u32 length and UTF-8 certificate digest. The body sorts votes by validator ID. Marker 2 adds a big-endian u32 vote count and one u32 original position per sorted vote, preserving each owner's wire order. The fence inputs also carry the spent-version guard. Restore rebuilds its in-memory lookup.

Keyed redb lock and order indexes each store a 13-byte reference (marker 1, big-endian u64 block height, big-endian u32 effect position) inside the 49-byte authentication envelope. Both the redb block and the engine's certified replay evidence still carry the full witness. The active engine checkpoint manifest also retains its tip evidence until replacement. Retained-history checkpoint anchors without a source block continue to include the full effect.

The all-fields fixture pins the framed key/value stream to a golden digest. A field or serializer change that alters that fixture requires a codec decision. The fixed fixture defines row encoding v1 together with the namespace and order registries.

The [FastPay storage test](../../crates/node/src/tests/fastpay_compact_fences.rs) prints uncompressed ledger, index, block and evidence bytes after 100 one-input payments and checks certificate retrieval on both restored nodes. Run it with `cargo test --locked -p postfiat-node --features keyed-ledger --lib fastpay_compact_fence_budget_and_two_node_restore -- --nocapture`. The ignored `_10000` variant uses the same workload.

## Change detection

The mirror retains one encoded copy of the parent. Each speculative clone records the old identities it touches and the slots where it can have new values. Sorting and removal relocate dirty slots. Projection checks final bytes, removes obsolete identities and rejects duplicates. The storage callback must succeed before a new epoch publishes. A durable commit rejects a detached candidate. Recovery rebuilds the authenticated parent and replays pending certificates on its armed collections. The test measures this recovery separately from the steady-state projection.

The [generated transaction inventory](transaction-fields.csv) follows the existing Rust dispatch arms and ledger-taking helpers. It lists candidate writes over branches, including fees. The runtime journal uses the actual mutable access. Bridge actions change the separate bridge domain. Shielded, governance and ordered-history state also have independent commitments.

A count of collection names does not bound the number of rows. For example, one bucket impairment changes the sender account, the bucket and all newly impaired eligible receipts in that bucket. With R such receipts its net delta is R + 2 when both the fee account and bucket change. Legacy NFT activation can migrate every existing NFT before applying a transparent batch. The isolated-transaction measurements report observed maxima only.

## Replay and timing

The measured public snapshot has SHA-256 `4b8ebb30853f5a7bac00665510cbf517235a25c9d98e4588a0d1249e39144430`. Point `POSTFIAT_LEDGER_ARCHIVE` at its imported, unpruned store. Put `TMPDIR` on a filesystem with room for both scratch databases. The original paired benchmark is available by setting `POSTFIAT_LEDGER_PAIRED_BASELINE=1`. The default run omits that full redb write and sync. Both measured binaries used Rust 1.95.0, the optimized test profile below, and ext4 on the same x86-64 AMD EPYC host. Other tests shared the host. From the repository root run

```sh
export CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_OPT_LEVEL=2 CARGO_PROFILE_DEV_OPT_LEVEL=2 RAYON_NUM_THREADS=4
cargo test --locked -p postfiat-types --features keyed-ledger,test-second-release --test keyed_ledger
cargo test --locked -p postfiat-node --lib --features keyed-ledger \
  keyed_ledger_replay::archived_ledger_rows -- --ignored --exact --nocapture > keyed.log
python3 benchmarks/ledger-engine/verify-reordered-replay.py keyed.log identity-blocks.csv
```

The test opens the archive read-only, checks historical execution and constructs a separate engine at genesis. Each submit consumes the locally executed delta through a test-only callback. The historical block ID identifies the evidence. The old certificates do not sign SBK1 roots. The callback and journal used here are for one uninterrupted measurement, not crash replay. At every height the test authenticates every engine row and compares its bytes and the row count against a fresh full mapping. Four sample heights additionally compare the independently folded bare root and decode the ledger.

The keyed timer runs from net-change calculation through durable submit. Journal marking during execution, transaction execution itself, the full-map oracle and historical root checking are outside it. The paired storage timer uses main's authenticated parent read and decode, pretty-size check, compact encode, prepared-value comparison and authenticated two-phase durable redb write for the ledger alone. The primary historical root timer includes the other state domains and excludes subsequent historical fallback attempts.

For the original paired comparison, generate `keyed.log` with `POSTFIAT_LEDGER_PAIRED_BASELINE=1`, then export the pinned main source and add the timing probes.

```sh
python3 benchmarks/ledger-engine/prepare-main.py "$MAIN_EXPORT"
(cd "$MAIN_EXPORT" && cargo test --locked -p postfiat-node --lib \
  block_replay_wallet::measure_main_ledger_work -- --ignored --exact --nocapture) > main.log
python3 benchmarks/ledger-engine/join-replay.py "$UNPACKED_SNAPSHOT" keyed.log main.log "$RESULTS"
```

Set `POSTFIAT_MAIN_LEDGER_SCRATCH` to a new directory path with an existing parent before the baseline run. Use the same Cargo profile, filesystem and CPU constraints for both binaries. These component timers exclude sidecar publication, other ledger reads for signing, network, and end-to-end validator latency.

Regenerate the source inventory with `python3 benchmarks/ledger-engine/transaction-fields.py > benchmarks/ledger-engine/transaction-fields.csv` in a Python environment with `tree-sitter` and `tree-sitter-rust`. The generator checks dispatch coverage against the Rust enums.

The execution fixture audit compares complete results and post-execution roots across the original parent, a reopened engine parent, and a parent with each of the 33 unordered collections in reverse key order. The list of collections is checked against the row schema. Run `cargo test --locked -p postfiat-execution --features engine-fixture-audit --lib`. Run the node batch fixtures with `POSTFIAT_TEST_LEDGER_DIFFERENTIAL=1 cargo test --locked -p postfiat-node --features keyed-ledger --lib`. The second archive pass also reconstructs its parent from authenticated engine rows at every height.

## Identity-keyed archive timings before route-order links

Both histories re-executed all 2,259 archived blocks and verified their historical commitments. The journal and full typed projection agreed at every height in the forward pass. All 2,259 experimental post-block roots also agreed between the two histories. The test reversed the candidate list for each multi-effect block and recorded the successful application sequence. Of 777 effects, 88 blocks contained multiple effects. The sequences differed at heights 269, 271, 273, 2,032, 2,033, 2,034 and 2,035. At height 254 both schedules had to apply lock `6ddcaec0` before `56434acf`. The [per-block table](identity-blocks.csv) gives the two roots, order-change flag and storage phases for every height.

Before the route-order fix both replay tips matched 4,292 rows and the bare SBK1 root `235e9099e476d551926f1a109f7345c39de44a62995b030e02987428abe934b7aafd44e0ce19f034e63f959cb559d25b`. An independent Python SHA3-384 fold over the producer's projected rows gave the same root.

The forward pass at `3c94a0389` measured projection through durable submit on ext4 with the paired redb baseline disabled. Across 2,259 blocks the median was 2.230 ms and the nearest-rank p95 was 6.375 ms. Height 1,786 was the maximum at 26.139 ms, including 25.774 ms in sync for two changed entries.

| Height | Changed entries | Projection (ms) | Append (ms) | Sync (ms) | Projection through durable commit (ms) |
|---:|---:|---:|---:|---:|---:|
| 100 | 0 | 0.005 | 0.021 | 1.502 | 1.585 |
| 254 | 8 | 0.111 | 0.094 | 1.600 | 4.406 |
| 1,000 | 3 | 0.229 | 0.048 | 1.779 | 3.210 |
| 1,786 | 2 | 0.062 | 0.018 | 25.774 | 26.139 |
| 1,908 | 3 | 0.116 | 0.035 | 1.676 | 2.330 |
| 1,941 | 100 | 1.362 | 1.064 | 4.011 | 19.227 |
| 1,999 | 2 | 0.084 | 0.036 | 4.407 | 4.875 |
| 2,000 | 2 | 0.017 | 0.019 | 6.377 | 6.655 |
| 2,259 | 2 | 0.014 | 0.032 | 1.533 | 1.722 |

The original paired harness wrote and synced an approximately 47 MB redb ledger between engine submissions on the same filesystem. Height 2,000 took 125.824 ms in that run. Isolating engine storage brought it to 6.655 ms, including 6.377 ms in the required journal sync. A separate forward run measured 6.032 ms at that height. With the same captured parent and two writes, 60 more forward commits had a median of 1.3065 ms and a p95 of 1.400 ms from submit to return (maximum 1.528 ms). This supports disk contention as the explanation for the old tail. The original timer had no per-phase trace to attribute its 125.824 ms exactly. All observations were made on a shared server.

## Original position-key benchmark

Both replays verified all 2,259 blocks. Every authenticated engine entry and count matched the full mapping after every block. The archive producer’s ledger.json contained 3,981 position-keyed rows. The digest below was computed from that file. The original run did not record the replayed engine tip digest. The producer digest was `e8177fe238fdc89bb54d0aefd7a0205186a3e8f84151b0ceb8878800cbc66430c103373cfc0523ba372fed1a79a3dc62`.

| Height | Changed rows | Diff + engine commit (ms) | Main ledger storage (ms) | Main primary state root (ms) | Main sum (ms) |
|---:|---:|---:|---:|---:|---:|
| 100 | 0 | 4.427 | 62.323 | 7.725 | 70.048 |
| 1,000 | 3 | 12.597 | 108.271 | 39.509 | 147.780 |
| 2,000 | 2 | 125.824 | 1,653.596 | 492.520 | 2,146.116 |
| 2,259 | 2 | 9.065 | 1,393.439 | 497.290 | 1,890.729 |

[All block measurements](blocks.csv) include the paired storage and root observations from the keyed binary. The [single-transaction measurements](isolated-transactions.csv) cover 2,090 blocks without pre-state effects. The largest isolated observation was 39 rows for `vault_bridge_bucket_impair` at height 792. Block 1,941 had the largest net block delta at 99 rows. The main sum adds ledger storage and primary multi-domain root time.

## Isolating height 2,000

Set `POSTFIAT_LEDGER_HEIGHT_2000_CAPTURE` to a fresh directory and run the ignored archive test above. This mode checks all historical blocks and retains the parent rows and the two executed writes at height 2,000. Leave the paired baseline disabled to isolate the engine. The test compares every row at every height and samples the full SBK1 fold at four heights. A second replay reverses the pending FastPay list before dependency selection and checks every post-block root against the first replay.

`LEDGER_PHASE_US` gives height, changed keys, projection, interpreter setup, authenticated path lookup, parent value checks, record encoding, tree staging, append, sync, and total microseconds. Capture-file writes are excluded. Phase durations include scheduling and work between the named engine events.

Keep the same capture directory and run:

```sh
cargo test --locked -p postfiat-node --lib --features keyed-ledger \
  keyed_ledger_replay::repeated_height_2000_storage -- --ignored --exact --nocapture
```

This second test alternates the captured delta with its inverse on a scratch engine. It times 60 forward commits, checks every wrapped root, and reports the seven engine phases and total microseconds. The first forward sample reads from a fresh pack. Subsequent samples update the same keys on a warm engine. It uses a local fixture identity and excludes transaction execution, signatures and transport.

## Six-validator profile before indexed collections

| Starting accounts | Local commit | Peer redb durability | Peer ML-DSA vote | Local execution | Network phases | Whole block |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 74.77 | 14.46 | 2.19 | 1.03 | 549.74 | 919.12 |
| 1,000,000 | 269.89 | 13.12 | 1.23 | 78.86 | 1,019.01 | 1,672.12 |
| 5,000,000 | 871.58 | 11.09 | 2.39 | 407.88 | 4,668.91 | 6,666.32 |

At `b96ac2388`, this experiment timed one warm transfer per size on six independent loopback validators. The proposer local commit included redb persistence, certified re-execution and engine submit. Peer durability and ML-DSA signing were medians over five peers. Network phases included remote work. The columns overlap. Height-zero initialization took 0.44 s, 22.10 s and 116.62 s. Account lookup and the first mutable account-vector access grew with the collection.

Before the changed-account conservation check, the same harness measured 942.57, 2,834.84 and 10,626.38 ms respectively. A full account supply scan took a median 215.63 ms at 1M and 1,210.13 ms at 5M. The historical archive replay with route-order links ended at 4,297 rows and bare root `02d8f845af31b8eb119308e976e6dccf5f7aca56a2ca7eda6becd415ab37598c9cfcd39ade941be16353c79e2b3e5f49`. The two schedules agreed on every full receipt.

## Indexed collections and repeated transfers

With the keyed-ledger feature, candidates share persistent row vectors, identity indexes and ordered maps with their parent. A native transfer copies the changed tree paths and journals the affected identities. Each native custody collection carries its parent total and adjusts it for changed rows. The offline `engine-audit-native-supply` command compares the result with a full scan. Legacy iteration order and persisted predecessor links still govern order-sensitive operations.

The original growth run certified 20 consecutive transfers, restarted the next proposer, and certified a 21st. It checks all six state roots and block hashes and records them in the individual round reports. It also records the largest framed WAL record, per-validator RSS, restart-to-ready time, and time to the restarted proposer's first vote file. Each validator keeps its own store and signer. The round timer includes proposal, voting and commit. Initialization, restart and client batch construction are timed separately or excluded. The account-count sweep uses native transfers; issued-custody validation and shielded-state hashing have separate component tests. Restart rebuilds in-memory indexes and authenticates the pack.

| Starting accounts | Median block (ms) | Worst block (ms) | Restart to first vote (s) | Peak sampled RSS per validator (MiB) |
|---:|---:|---:|---:|---:|
| 1 | 782.07 | 942.17 | 1.47 | 126–143 |
| 1,000,000 | 800.36 | 998.20 | 9.49 | 937–943 |
| 5,000,000 | 804.56 | 992.97 | 42.77 | 3,973–3,991 |

All 63 transfers certified in view zero. RSS is sampled after each block. Restart uses existing files on the same host after height 20. The first-vote timer includes listener readiness, client batch construction, proposal and the local vote.

The current root-key fixture appoints the faucet’s everyday key at height 1. Transfers begin at height 2. The restart timer ends when the proposer persists its consensus-v2 prepare vote digest. The table reports the original transfer-only run.

Build the profile generator and account CLI alongside the node. Both harnesses create disposable credentials in the scratch directory. The legacy `--fastpay-fixture` and `--cobalt-transition` options were removed from `six-validator-run.py` on purpose because they relied on legacy ML-DSA-65 committee/governance signing that is unsupported on registered root-key engine chains. `growth-network.py` records `signing_ms: null` on registered-profile runs because consensus-v2 profile vote signing is not broken out in `block_vote_breakdown.mldsa_signing_ms`.

```sh
cargo build --locked --release -p postfiat-node --features engine-growth-fixture --bin postfiat-node --example validator_profile_network
cargo build --locked --release -p postfiat-rpc-sdk --features new-devnet-accounts --bin postfiat-root-account
NODE="${CARGO_TARGET_DIR:-target}/release/postfiat-node"
python3 benchmarks/ledger-engine/six-validator-run.py --binary "$NODE" --blocks 2 --work-parent "$SCRATCH" --results "$RESULTS/network"
python3 benchmarks/ledger-engine/six-validator-run.py --binary "$NODE" --late-start --blocks 5 --work-parent "$SCRATCH" --results "$RESULTS/late-join"
python3 benchmarks/ledger-engine/growth-network.py --binary "$NODE" --work-parent "$SCRATCH" --results "$RESULTS/growth"
```
