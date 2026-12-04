# Ledger Growth And What Consensus Reads (proposal)

> **Status:** proposal, 4 December 2026. Not a specification: each step below gets its own specification once the direction is chosen. Code at main `b55e4f0a`. Measured on a replay of the whole live chain `postfiat-wan-devnet-2` (2,259 blocks, from the public snapshot at height 2,259, made on 3 December 2026; the snapshot of 4 December has the same tip). The measurement code is in `crates/node/src/replay_profile.rs`; its data and the commands to repeat it are in `benchmarks/ledger-growth-profile-20261204/`.

## Summary

The live chain gets slower because every block does work in proportion to the size of the whole ledger, and the ledger has grown ten times in one burst of FastPay payments.

- **The cause, measured.** Replaying every block of the live chain, the work that touches the whole ledger (decode, state root, encode, write) went from a median of 20 ms per block early in the chain to 584 ms per block at the tip, in a straight line with the ledger's size. Executing the block's own transactions grows far less: for blocks with the same content, from 1.0 to 14 ms.
- **What grew.** The ledger went from 4.4 MB at height 1,915 to 47.2 MB at height 2,059, and is 47.3 MB at the tip. 87.8 % of it is `fastpay_version_fences`: 777 records of decided FastPay payments, 53 KB each, because each keeps the whole payment certificate: five validator signatures (33 KB written in hex), the payer's signature and public key (10.5 KB) and the outputs with their public keys (7.9 KB), measured on one fence at the tip. Nothing ever removes one.
- **Why the size matters so much.** The whole ledger is stored as one value. On the validator's real path one block reads that value 3 to 4 times on a voter and 5 to 8 times on the proposer, hashes it for the state root 3 times, reads all 777 fence records from the store again 5 to 6 times, and writes it twice. Measured part by part at today's size, that is about 3.0 to 3.3 s of whole-ledger work per block for a voter and 3.4 to 4.2 s for the proposer, on one fast server core. Every transaction admitted to the mempool also reads the whole ledger once.
- **Where it ends.** The code has two limits of 256 MiB on the ledger: a proposal is refused when the ledger, written as pretty JSON, is larger (`validate_state_file_value_size`, `crates/storage/src/lib.rs:78`, `:122-129`, called at `crates/node/src/batch_snapshot.rs:44`), and the store refuses a larger value (`MAX_CURRENT_STATE_BYTES`, `crates/storage/src/transactional.rs:67`). The fences are what moves the ledger toward them.
- **What consensus needs.** Executing a block reads the entries its transactions name, governance, the FastPay policy and committees, two keyed indexes (whether a batch id or a FastPay effect was used before) and supply checks per issued asset and for the native token. The whole ledger is needed today because the state root is one flat hash over all of it, and because the supply checks add up whole collections instead of keeping running totals.

**The proposal, in three steps.** (1) On the live chain, without any consensus change: do the whole-ledger work once per block instead of several times over. (2) On the live chain, behind an activation height: keep each fence but drop its copy of the payment certificate, which is 98 % of its size and is already kept in the store's keyed anchor index. (3) On the new chain of milestone 11: store the state by key with a state root that is updated from the changed entries only, which is what a lightweight validator needs to check a block without holding the whole ledger.

**The decision:** should the new chain of milestone 11 start with state stored by key and a state root that updates from the changed entries only? The lean is yes.

## 1. The measurement

### 1.1 How it was measured

- **What ran.** The node's own whole-chain replay, `postfiat-node verify-blocks`, the code that `snapshot-import-signed` and `scripts/release-replay-check` trust to decide whether a store is valid. It re-executes every block from height 1 and checks each state root and receipt list against the chain. Both runs matched all 2,259 blocks, ending at tip `37e32467…` with state root `14c5088a…`, the same as the archive's `latest.json` and the public read server on 4 December.
- **The profile.** An opt-in per-block profile in the replay loop, on only when `POSTFIAT_REPLAY_PROFILE_DIR` names a folder (`crates/node/src/replay_profile.rs`, hooks in `verify_replayed_blocks_with_exports`, `crates/node/src/block_replay_wallet.rs`). For each block it times the block's execution and its state root as the replay does them, and then, for each stored state record (ledger, governance, shielded, bridge), the store's own encode (`encode_json`, `crates/storage/src/transactional.rs`), its own decode (`decode_json`) and its own durable write with the HMAC envelope into a scratch redb file (`crates/storage/src/transactional/record_probe.rs`). Every 25 blocks it records the size and entry count of every ledger field. With the profile off nothing changes; with it on, the replay's report (verified, block count, tip and state root) is the same as without it, checked on both runs and by a test. The four records are written in four separate transactions, so the write column over-counts the fsyncs of one live commit. With the profile on, an error inside the profile fails the replay.
- **The tip probes.** At the end of the run the profile times, on the real store at the tip, the validator's real reads: one ledger read as the validator does it (`read_fastpay_ledger`: the store lease, the redb read, the HMAC check and the decode), the FastPay anchor scan (`fastpay_pre_state_effects_for_next_block`), the size check (`validate_state_file_value_size`), the FastPay sidecar write (`write_fastpay_ledger_snapshot_sidecar`, into the profile folder) and the state root, 5 times each, on the store `verify-blocks` opened.
- **The machine.** The work server: 16 vCPU AMD EPYC-Genoa, 31 GB of memory, runs pinned to one core (`taskset -c 15`). Other processes ran on the other cores (load average 4.3 to 17.5). A live validator has 2 vCPUs and 4 GB; its cores were not measured, so these are not live numbers.
- **Repeated.** The profiled replay ran twice. On the median of the last 50 blocks every step of run 2 is within 5 % of run 1 (−4.6 to +0.3 %), and the measured sum over the last 50 blocks is 580 ms against 584 ms. Sections 1.2 to 1.4 quote run 1 (`blocks-run1.tsv`); the tip probes in 1.5 and the files `blocks.tsv`, `fields.tsv` and `summary.md` are run 2's.

### 1.2 Cost per block against ledger size

Medians per 250-block range, one of each step per block (milliseconds):

| Heights | Ledger | Execute block | State root | Decode ledger | Encode ledger | Write ledger to redb |
|---|---:|---:|---:|---:|---:|---:|
| 1-250 | 1.5 MB | 2.4 | 2.9 | 0.8 | 1.3 | 8.5 |
| 751-1000 | 3.2 MB | 7.7 | 11.3 | 3.1 | 2.7 | 15.8 |
| 1751-2000 | 4.4 MB | 1.2 | 27.6 | 5.5 | 4.3 | 23.7 |
| 2001-2250 | 47.2 MB | 14.0 | 196.9 | 21.7 | 50.6 | 281.9 |

Least-squares fits over all 2,259 blocks, against the ledger's size:

| Step | Per MB of ledger | R² |
|---|---:|---:|
| State root | 4.3 ms | 0.96 |
| Write to redb, with its HMAC and fsync | 6.2 ms | 0.98 |
| Encode | 1.1 ms | 0.97 |
| Decode | 0.45 ms | 0.92 |
| Execute the block | no straight line (−3.3 ms) | 0.02 |

- The sum of one decode, one state root, one encode and one write of the four state records went from a median of 20 ms (blocks 100 to 150) to 584 ms (the last 50 blocks): 29 times more.
- Execution depends mostly on what a block contains: 526 blocks above 100 ms carry 303 of its 317 s in total, spread over the chain (for example 40 of the 41 blocks from height 486 to 526 at 1.0 to 2.9 s each, and the range 1,501 to 1,750). For blocks with the same content (one transaction, no FastPay effect) it still grew with the ledger: a median of 1.0 ms at heights 1,700 to 1,900 (4.3 MB) and 14 ms at 2,100 to 2,259 (47 MB), in both runs. Its cause was not traced; a candidate is the whole-ledger copy made for some transaction kinds (`crates/execution/src/entrypoints.rs:1198`, `:1494`, `:1952`, `:2199`, `:2460`).
- The state root is the largest single step that grows: about 200 ms at the tip. It grew before the fences too (2.9 to 27.6 ms over the first 2,000 blocks), because it also covers governance and, before ordered history v2, the full list of batches.
- The write to redb is the most expensive step: a median of 279 ms over the last 50 blocks for the 47 MB ledger, against 35 ms for an fsynced plain file of the same bytes. One SHA3-384 pass over the same 47,262,406 bytes takes 161 to 173 ms on the same core (5 runs), so most of the write is the HMAC envelope. Every read of the value checks the same HMAC, which the 22 ms decode above does not include; the tip probes measure the full read.

### 1.3 What grew

Sizes from the profile's field samples (JSON bytes of each field; the fields add up to the stored record at 91 of 91 samples):

| Ledger field | Height 1,500 | Height 2,000 | Height 2,259 | Share at 2,259 |
|---|---:|---:|---:|---:|
| `fastpay_version_fences` | 43 entries, 2.2 MB | 536, 28.6 MB | 777, 41.5 MB | 87.8 % |
| `owned_objects` | 74, 0.3 MB | 623, 2.5 MB | 904, 3.7 MB | 7.7 % |
| `vault_bridge_receipts` | 104, 0.2 MB | 187, 0.4 MB | 187, 0.4 MB | 0.8 % |
| `accounts` | 75, 0.2 MB | 97, 0.2 MB | 103, 0.2 MB | 0.5 % |
| Whole ledger | 4.1 MB | 33.1 MB | 47.3 MB | |

- The growth came in one burst: 43 fences at height 1,925, 219 at 1,950, 536 at 2,000, 777 at 2,050, and none since (samples every 25 blocks). The ledger went from 4.43 MB at 1,925 to 47.15 MB at 2,050. So the ledger grows with the number of FastPay payments, not with the number of blocks. Each fence is 53.4 KB; with the owned objects that grew beside them, the ledger grew by 58.2 KB per fence (42.7 MB over 734 fences).
- At the tip the redb file is 1.08 GB. Its `current_state_v1` table holds six values: the ledger (47,262,455 bytes with its 49-byte envelope), governance (3.7 MB), shielded (0.5 MB), the validator registry, node state and bridge. History is stored by key: blocks (446 MB over 2,259 entries), the batch archive (42 MB), the FastPay anchors and order index (42 MB over 1,554 entries).

### 1.4 Today, at 10 times and at 100 times

| Ledger | One of each step (decode, root, encode, write; four records) | The validator's real path, voter | The validator's real path, proposer |
|---|---:|---:|---:|
| Today, 47.3 MB | 584 ms measured; 608 ms on the fit | about 3.0 to 3.3 s | about 3.4 to 4.2 s |
| 10 times, 473 MB | 5.9 s | about 30 to 33 s | about 34 to 42 s |
| 100 times, 4.7 GB | 59 s | about 300 to 330 s | about 340 to 420 s |

The real path's columns are added up in 1.5. The 10 and 100 times rows are arithmetic, not runs: the first column from the fitted lines, the other two by scaling every part with the ledger, as the measured steps scale. Neither size can be reached as the code stands: the two limits of 256 MiB in the summary stop the ledger first. FastPay's own cap of 65,536 fences (`MAX_FASTPAY_VERSION_FENCES`, `crates/types/src/fastpay_recovery_types.rs:51`) lies beyond them.

### 1.5 The validator's real path at today's size

Measured on the real store at the tip through the node's own functions, 5 times each (`tip.tsv`):

| Operation | Median | What it does |
|---|---:|---|
| One ledger read, `read_fastpay_ledger` | 272.6 ms | the store lease, the redb read, the HMAC check over 47 MB, the decode (the decode alone is 22 ms) |
| FastPay anchor scan, `fastpay_pre_state_effects_for_next_block` | 188.5 ms | one redb read, HMAC check and decode for each of the 777 fences (all 777 are consensusless and confirmed) |
| State root, `replicated_state_root_of_parts` | 206.0 ms | one SHA3-384 over the whole state |
| Size check, `validate_state_file_value_size` | 21.8 ms | the ledger encoded as pretty JSON into a byte counter |
| FastPay sidecar, `write_fastpay_ledger_snapshot_sidecar` | 90.7 ms | a full copy of the ledger encoded and written to a file |
| Commit of the ledger (the profile, last 50 blocks) | 51.6 + 277.2 ms | the encode, then the durable redb write with its HMAC |

The tip's FastPay committees give recovery commitment version 2 (`FastPayRecoveryCommitmentVersion::for_committees`, `crates/types/src/fastpay_recovery_types.rs:22`), so the state root hashes every fence with its whole certificate (`fastpay_recovery_types.rs:1620-1623`); the fences are 41.5 of the 47.3 MB of the stored ledger.

Multiplied by how often the code runs each operation for one block (section 2.2):

| Path | Reads | Anchor scans | Roots | Size checks | Commit and sidecar | Sum |
|---|---|---|---|---|---|---:|
| Voter | 3 to 4 × 272.6 | 6 × 188.5 | 3 × 206.0 | 2 × 21.8 | 328.8 + 90.7 | about 3.0 to 3.3 s |
| Proposer | 5 to 8 × 272.6 | 5 × 188.5 | 3 × 206.0 | 2 × 21.8 | 328.8 + 90.7 | about 3.4 to 4.2 s |

The lower counts are for an empty mempool. That is 5 to 7 times the single pass of 1.2, before the block's own execution, its signature checks and the network rounds. It is arithmetic on measured parts: no validator was timed block by block.

## 2. What consensus reads and writes for one block, against what it needs

All lines are at main `b55e4f0a`. The path is a normal transparent block with the transactional (redb) store active, as on the live chain since height 930. Governance, shielded and bridge batches have their own builders and are not traced here.

### 2.1 How the state is stored

The redb file keeps history by key: blocks by height (`crates/storage/src/transactional.rs:1695-1728`), receipts by id (`:1557-1605`), the batch archive (`:1606-1655`), the ordering (`:1656-1694`) and the FastPay anchors (`:1513-1544`). The current state is not keyed. Table `current_state_v1` holds a few fixed keys (`ledger`, `governance`, `shielded`, `bridge`, `node_state`; `:102-106`), and the whole `LedgerState` is one JSON value under `ledger` (`:1244-1246`, written at `:3957-3959` through `insert_state_json`, `:4028-4045`). `LedgerState` has 53 fields, most of them lists searched by linear scan (`crates/types/src/market_nav_asset_types.rs:3765-3887`; for example `account()` at `:4371-4381`). Every stored value carries an HMAC-SHA3-384 over the whole payload, checked on every read (`transactional.rs:4303-4353`).

The store refuses a current-state value above 256 MiB (`MAX_CURRENT_STATE_BYTES`, `transactional.rs:67`; `encode_json`, `:4394-4402`). The proposal build meets a limit first: it refuses a ledger whose pretty JSON, with the file trailer, passes 256 MiB (`batch_snapshot.rs:44` → `validate_state_file_value_size`, `crates/storage/src/lib.rs:78`, `:122-129`), and pretty JSON is larger than the stored compact form.

### 2.2 The work per block today

The per-block counts below come from reading the code; section 1 measures the cost of one of each.

| Path | Whole-ledger decodes | Whole-ledger encodes | Whole-ledger writes | Whole-state hashes | FastPay anchor scans |
|---|---|---|---|---|---|
| Apply and commit a finalized block | 1 | 3 | 2 | 2 state roots, 2 HMACs | 4 |
| A voter, from vote to commit | 3 to 4 | 4 | 2 | 3 state roots, 4 to 5 HMACs | 6 |
| The proposer, from batch to commit | 5 to 8 | 4 | 2 | 3 state roots, 6 to 9 HMACs | 5 |

Where each one is:

- **Decodes.** `read_fastpay_ledger` (`crates/node/src/fastpay_recovery_node.rs:1290-1384`) decodes the whole value through `NodeStore::read_ledger` (`crates/storage/src/lib.rs:478-486`, `transactional.rs:1219-1246`). The apply reads it at `crates/node/src/batch_snapshot.rs:651`. A voter rebuilds the proposal from its own store before it votes (`crates/node/src/block_finality.rs:4504-4523` → `crates/node/src/mempool_proposals.rs:4299-4377`, decode at `:4306`) and decodes again for the `status` answer after the apply (`crates/node/src/transport_runtime.rs:391`); with a non-empty mempool every validator also decodes it to prune the mempool at each new height (`crates/node/src/validator_loop.rs:1763` → `mempool_proposals.rs:3106-3126`). The proposer also decodes for `status` at the round start (`transport_runtime.rs:4525` → `crates/node/src/lifecycle_queries.rs:1358-1366`), for the parent check (`mempool_proposals.rs:4015-4036`), to build the proposal (`:4306`) and after the apply (`transport_runtime.rs:5321`), and, with a non-empty mempool, to build the batch (`mempool_proposals.rs:3352`) and to prune the mempool (`validator_loop.rs:1763`, `:2474`). Every transaction admitted to the mempool decodes it once more (`admission_base_ledger`, called at `mempool_proposals.rs:49`, `:224`, `:386`, `:563`, `:733`, `:810`, `:914`, `:1095`, `:1166` and `crates/node/src/atomic_swap_rpc.rs:157`).
- **Encodes and writes.** `build_block_proposal_from_state` measures the size of the ledger by encoding it whole into a byte counter (`batch_snapshot.rs:44-50` → `crates/storage/src/lib.rs:122-129`). The commit encodes it again and writes it as one value (`transactional.rs:3958`, `:4035`, `:4271-4273`). After the commit, a full copy of the ledger is encoded and written to a FastPay sidecar file on every block (`crates/node/src/storage_commit.rs:2788-2833` → `fastpay_recovery_node.rs:249-263`).
- **State roots.** The root is built once for the proposal used for comparison (`batch_snapshot.rs:52-53`) and again, from the same inputs, when the commit is prepared (`storage_commit.rs:2114-2131`); a voter builds it a third time when it rebuilds the proposal.
- **FastPay anchor scans.** `fastpay_pre_state_effects_for_next_block` (`crates/node/src/block_replay_wallet.rs:2866-2906`) does one redb read for every confirmed FastPay fence ever written (`:2873-2893`). It runs 4 times on the apply path when the block carries an external certificate, as both live apply paths do (`block_replay_wallet.rs:2988`, `:3004`, `:3021`; `storage_commit.rs:2813`; `batch_snapshot.rs:722-729`).
- **Reads between blocks.** `status` (`lifecycle_queries.rs:1358-1366`), `account` (`crates/node/src/rpc_read_cache.rs:642-651`), `owned_objects` (`lifecycle_queries.rs:4106-4147`) and `owned_fence_status` (`fastpay_recovery_node.rs:3247-3286`) each decode the whole ledger, mostly under the store lease that the validator also needs (`crates/storage/src/transactional/generation.rs:265-273`). `status` uses only the NAV assets and the FastPay committee health from it (`lifecycle_queries.rs:1393-1432`, `:1605-1610`). Outside its tests the wallet proxy calls `status` from 4 places (`wallet-proxy/rpc-routing.js:741`, `:2277`; `wallet-proxy/navswap-shielded.js:1090`, `:1266`). An in-memory FastPay ledger cache already exists for the FastPay read path; `rpc-serve` fills it from the FastPay sidecar once per new tip (`fastpay_recovery_node.rs:403-430`, `:832-850`).

### 2.3 What agreement on a block needs

Agreement today means: every voter rebuilds the proposal from its own state and it must be byte-equal (`block_finality.rs:4504-4523`); the proposal carries the state root (`batch_snapshot.rs:116`). Executing a transparent block reads:

- the accounts, trustlines, assets, offers, escrows, NFTs and owned objects its transactions name;
- governance and the validator registry (`batch_snapshot.rs:652`, `:696-705`);
- for FastPay: the recovery policy and committees (`block_replay_wallet.rs:2704-2723`), the fences of the block's lock ids and inputs (`crates/execution/src/owned_transfer_recovery.rs:726-741`), the reveals of the locks it decides;
- two uniqueness checks against keyed indexes: the batch id must not be in the ordered history yet (`mempool_proposals.rs:4174-4186` → `next_ordered_history_commitment`, `transactional.rs:1010-1040`, a read of `ordered_by_id_v1`), and a FastPay effect must not be anchored by an earlier block (`block_replay_wallet.rs:2236-2245`, `:2873-2893`, the anchors in `history_indexes_v1`);
- supply checks over whole collections: the issued-asset supply cap per issued asset and asset family, across the ledger and the shielded state's reserves, inside every state root (`crates/node/src/state_commitment.rs:44`, `:594-650`, `issued_shielded_reserves` at `:679`), and the native supply total, summed over the ledger's balance-holding collections and the shielded state, around each replayed FastPay effect (`block_replay_wallet.rs:3103-3165`).

The state root commits to everything: the chain identity, governance, every ledger field, the ordered-history accumulator, and the shielded and bridge state (`state_commitment.rs:35-107`). It is one SHA3-384 over one byte string built from all of it, with every list sorted again on each call (`:68-106`, `:2112-2124`). There is no tree and no per-map root, so a changed entry cannot update it: each computation walks the whole state. **Execution needs the touched entries, two keyed indexes, the small policy data and per-asset totals; the whole state is needed today because the root is a flat hash of all of it and the totals are summed from whole collections.**

| Ledger part | Needed to agree on a block | Read today | Written today | In the root today |
|---|---|---|---|---|
| Accounts, assets, trustlines, offers, escrows, NFTs, owned objects | the entries the block names | whole | whole | whole |
| NAV, vault bridge, PFTL-Uniswap, fast-lane, finality and route fields | the entries the block names | whole | whole | whole |
| FastPay fences | the fences of the block's locks and inputs | whole, and one redb read per confirmed fence, 4 times | whole | whole (`state_commitment.rs:1834-1841`) |
| FastPay recovery reveals | the reveals of the locks decided | whole | whole | whole |
| FastPay policy and committees (at most 64) | whole, it is small | whole | whole | whole |
| Governance | whole | whole, about 5 times per apply | only when it changes (`batch_snapshot.rs:845`) | whole |
| Shielded, bridge (transparent block) | the Orchard balances an asset transaction names | whole, once | not written (`batch_snapshot.rs:846-847`) | whole |
| Ordered history | the accumulator, and whether the batch id is already in `ordered_by_id_v1` | by key | by key | the accumulator only |
| FastPay anchors (`history_indexes_v1`) | whether an effect of the block was already anchored | by key, one read per confirmed fence per scan | by key | not in the root |

### 2.4 What only grows

A search of the non-test code for every way a `LedgerState` field gains or loses entries finds that 38 of the 53 fields have places that add entries and none that remove one (11 of them are also reassigned or changed in place, for example a cancelled offer that stays), and two more (`accounts` and `fastpay_version_fences`) lose entries only when a node undoes its own speculative step. The ones that matter for size:

- `fastpay_version_fences`: one entry for every FastPay payment or unwrap that is applied and every recovery decision (`owned_transfer_recovery.rs:592`, `:665`, `:1022`, `:1548`). Each fence keeps the full payment certificate with its validator signatures (`crates/types/src/fastpay_recovery_types.rs:1500-1514`). Nothing removes a decided fence; the one removal undoes a node's own speculative effect (`fastpay_recovery_node.rs:2714`). At 65,536 fences every later FastPay payment, unwrap and recovery decision fails (`MAX_FASTPAY_VERSION_FENCES`, `fastpay_recovery_types.rs:51`; `owned_transfer_recovery.rs:719-724`). From the moment the newest FastPay committee uses commitment version 2, the root hashes each fence's whole certificate, not only its digest (`fastpay_recovery_types.rs:1620-1623`, `:1634-1661`).
- `fastpay_recovery_reveals`: capped at 4,096 and never pruned (issue #376; the open pull request #502 proposes to prune them behind its own activation height).
- `accounts`, `escrows` (finished escrows stay), `offers` (cancelled offers stay), `used_nft_serials` (kept on purpose), the NAV, vault bridge, PFTL-Uniswap and fast-lane receipt lists.

## 3. The proposal

### 3.1 The options

| Option | What it changes | State root | Where | Size |
|---|---|---|---|---|
| A. Do the whole-ledger work once per block | Keep the committed ledger decoded in memory between blocks, starting from the FastPay ledger cache that already exists, and answer `status`, the read calls, admission, the proposal build and the apply from it; build the state root once per apply and reuse it for the commit; run the pretty-JSON size check once per block instead of twice, with the same rule; scan only the fences that are not anchored yet, and move the check that each anchored fence equals its stored anchor (`block_replay_wallet.rs:2880-2890`) to the startup integrity scan; give `rpc-serve` the committed ledger another way than a full sidecar copy per block, or keep the sidecar | unchanged: the root is computed from the in-memory ledger, not from stored bytes, and the size rule stays as it is | live chain, through a normal release; no activation height | days |
| B. Shrink what is never emptied | Fences first: keep each fence (lock, inputs, next versions, decision, height) but drop its copy of the certificate, which the keyed anchor index already keeps; then the recovery reveals (the open #502); then other lists that only grow. Removing whole fences is not proposed: see step 2 | changes, because commitment version 2 hashes the certificate: a specification and an activation height | live chain | about a week, plus the activation |
| C. Store the ledger by key | Split the one `ledger` value into keyed rows (account, object, fence ...) so a block reads and writes only its rows; execution moves from in-memory lists to lookups | unchanged if the flat root stays; then every block still walks the whole state to hash it | possible on the live chain as a migration of every validator's store, with a new snapshot format | weeks: execution works on the in-memory lists throughout |
| D. A root that updates from the changed entries | A keyed tree over canonical keys and values (a sparse Merkle tree), so a block hashes only what it changed; gives a proof for any single entry | new commitment version: spec, activation height, legacy root kept for replay | the new chain of milestone 11, as a first-block format | weeks; needs C |
| E. A small state for consensus beside the full ledger | Voters keep the chain identity and tip, the validator set, governance, the FastPay recovery policy and committees, the ordered-history accumulator and one root of the execution state. Everything else a block needs comes from the proposer with proofs (the "state witness" of Near's stateless validation): the touched entries; proof that the batch id is not in the ordered history yet and that no FastPay effect of the block was anchored before, so both indexes must be in the keyed tree of option D or be replaced by a rule that needs no lookup; and the supply totals per asset, kept as entries instead of being summed from whole collections | splits the root into a consensus part and an execution part | the new chain of milestone 11 | after D |

How other chains do it, from their own documents (read 4 December 2026):

- **Solana** stores state per account and loads only the accounts a transaction lists ([accounts](https://solana.com/docs/core/accounts), [transaction structure](https://solana.com/docs/core/transactions/transaction-structure)). Its state commitment, the accounts lattice hash ([SIMD-0215](https://github.com/solana-foundation/solana-improvement-documents/blob/main/proposals/0215-accounts-lattice-hash.md), status "Activated"), is updated per block from the changed accounts only, but gives no proof for a single account. Every validator still holds the whole state.
- **Near** stores state by key in a Merkle trie ([trie storage](https://near.github.io/nearcore/architecture/storage/trie_storage.html)). Since protocol version 69 ([nearcore 2.0.0](https://github.com/near/nearcore/releases/tag/2.0.0), August 2024; [NEP-509](https://github.com/near/NEPs/blob/master/neps/nep-0509.md)) the validators that check a chunk hold no state: they receive the part of the state the chunk touches with its Merkle proof.

So option A and B are what this chain can do now; C plus the lattice form of D is Solana's model; C plus the Merkle form of D plus E is Near's, and only that lets a validator check a block without holding the whole ledger. The August storage specifications (`docs/architecture/storage-scaling-research-spec.md`, `storage-scaling-fix-spec.md`) solved the growth of history and kept the current state as one value by design (`storage-scaling-fix-spec.md:142-152`); they did not plan C, D or E.

### 3.2 The steps

| Step | What | State root | Where | Size | Gain at today's size |
|---|---|---|---|---|---|
| 1 | Option A: the whole-ledger work once per block | unchanged | live chain, normal release | days, with a short specification | a voter from about 3.0 to 3.3 s to about 0.65 s (one root, one size check, the commit and the sidecar remain: 206 + 22 + 329 + 91 ms), or 0.85 s if the vote's rebuild and the apply cannot share one root; the proposer from 3.4 to 4.2 s to the same |
| 2 | Option B for fences: drop the certificate copy from each fence, then the recovery reveals (#502) | changes: specification and activation height | live chain | about a week, plus the activation on the validators | the ledger from 47.3 MB to about 6.4 MB: the ledger's encode, decode and write about 7 times cheaper, the state root's input (with governance and shielded) about 5 times smaller |
| 3 | Options C and D: state stored by key, root updated from the changed entries (a sparse Merkle tree over canonical keys) | new commitment, a first-block format | the new chain of milestone 11 | weeks | per-block work follows what the block touches, not the ledger's size |
| 4 | Option E: lightweight validators that check a block from the touched entries and their proofs | none beyond step 3 | the new chain, after step 3 | weeks | a validator no longer needs the whole ledger |

Why this order:

- **Step 1 first** because it is the largest gain that changes no consensus rule. The state root is computed from the in-memory ledger, not from the stored bytes (`state_commitment.rs:35-107`), so holding the ledger in memory and building the root once per apply change no root, no receipt and no stored byte. The size check keeps its exact rule (pretty JSON against 256 MiB), run once per block instead of twice; taking it from the commit's compact encode would move the point at which a block is refused, which is a rule change. The FastPay sidecar has a reader: `rpc-serve` fills its FastPay cache from it at each new tip (`fastpay_recovery_node.rs:403-430`), so it is replaced only together with that reader. The replay check (`scripts/release-replay-check`) proves for each release that nothing consensus-visible changed. Step 1 does not stop the growth: what remains (one root, one size check, one encode, one write) still grows with the ledger.
- **Step 2 next** because the fences are 88 % of the ledger and they are what moves it toward the two limits of 256 MiB. Of a fence's 53.4 KB the certificate is 52.6 KB on average (40.8 of the 41.5 MB of all 777 fences at the tip, `fence-certificate-sizes.txt` in the data folder; every fence carries a certificate with 5 votes), so dropping it gives almost the whole gain while the fence itself stays. Removing whole fences is not proposed, because a fence is still read after its recovery window: a recovery decision is accepted from `recovery_closes_at` on with no end height, and returns the existing fence unchanged (`owned_transfer_recovery.rs:898-908`); without it the same request would be checked again against the current inputs. And an owned object's id depends on its creator, nonce, index and output, not on the inputs it came from (`owned_transfer.rs:806-816`), so a spent (id, version) could exist again; today the fence keeps it from being spent through FastPay (`owned_transfer_recovery.rs:726-741`). Both questions are open. Dropping only the certificate keeps the fence as the guard. The certificate of a consensusless fence stays in the keyed anchor index (`history_indexes_v1`, `transactional.rs:1513-1528`); all 777 live fences are consensusless and confirmed. What has to change with it, beyond #502's pattern (its own activation kind and gate, change only the ordered-execution copy of the ledger, never speculative state, lazy cleanup): the two places that compare a ledger fence with its stored anchor as a whole (`block_replay_wallet.rs:2880-2890` and the file-store branch at `:2954-2965`) compare without the certificate; `owned_fence_status` (`fastpay_recovery_node.rs:3247-3286`) takes the certificate from the anchor index; the committee rotation that re-encodes every fence (`owned_transfer_recovery.rs:1760-1764`), the integrity scan and the checkpoint import (`transactional.rs:2533-2591`, `transactional/fastpay_index.rs:180-230`) are checked; the type rule that a confirmed fence keeps its complete certificate (`fastpay_recovery_types.rs:1550-1553`), which the integrity scan and the checkpoint import run on every fence (`transactional.rs:2540`, `transactional/fastpay_index.rs:187`), becomes versioned behind the same activation; and the certificate is committed by digest, which the fence already holds (`certificate_digest`). The newest unanchored fences keep their certificate until anchored, because the speculative rollback relies on them (`fastpay_recovery_node.rs:2586-2590`).
- **Step 3 on the new chain** because a new root is a new consensus rule. On the live chain it would need a second root function kept for replay of every earlier height, and a migration of the stored state on every validator. On a new chain it is simply the first block's format, decided once.
- **Step 4 after step 3** because a validator can check a block without the whole ledger only if it receives the entries the block touches with proofs that they belong to the last root, which step 3's tree provides and today's flat hash cannot. Near's chunk validators work this way. Without proofs, a lightweight validator would have to trust the proposer's execution result, which changes the safety model.

What this does not solve: each block also stores its certificates, about half a megabyte per block at six validators, and history is kept by key and grows by that amount ([milestone 11](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/11-network-scaling-and-expanded-testing.md), item 7.5). That is disk use, not per-block work, and the compact vote format reduces it. The validator's other per-block costs (signature checks, network rounds) are not part of this measurement.

### 3.3 The lean

All three steps, in this order. Step 1 now, on the live chain, because it costs days and changes no rule. Step 2 next, on the live chain, because the size limit is near and the fences are almost all of the ledger. Step 3 decided now and built for the new chain, because it is a first-block format and the lightweight validator of milestone 11 depends on it.

### 3.4 The decision

Should the new chain of milestone 11 start with state stored by key and a state root that updates from the changed entries only? The lean is yes. The cost is weeks of work before the first block, because every part of execution that works on the in-memory lists today moves to keyed reads.

Steps 1 and 2 need no decision beyond the usual review. Step 2's activation height is set on the live validators, which only the client can do.

## 4. What was not measured or checked

- The live path was not timed on a live validator. Its cost per block (1.4) is the sum of parts measured on the tip store, multiplied by the number of times the code runs each part, counted by reading the code; a running validator may overlap some of them.
- One server core is not a live 2-vCPU machine: these are per-part costs on a faster core, and the live sum was not measured.
- The live round time (a median of 9.3 s on validator-0 on 28 November, [milestone 11](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/11-network-scaling-and-expanded-testing.md), item 7.4) was not measured again, so how much of it the ledger explains is not shown here.
- Step 2's change was not written or tested; whether whole fences can ever be removed safely is open (step 2).
- Governance, shielded and bridge batches, and the wallet proxy's call rate per block, were not traced.
- 10 and 100 times are arithmetic from the fitted lines and from scaling the measured parts.
- The size of the ledger as pretty JSON, the form the proposal's size check counts, was not measured.
- The tip probes ran on a warm page cache right after the replay; a cold read was not timed. The redb read, the copies and the HMAC check inside one ledger read were not separated; a plain SHA3-384 pass over the same 47 MB takes 161 to 173 ms, so the hash is most of it.
- The call counts per path in 2.2 come from reading the code at `b55e4f0a`, not from a timed validator.

## 5. How to repeat the measurement

The commands, the machine and the data are in `benchmarks/ledger-growth-profile-20261204/README.md`. In short: build `postfiat-node` from this branch, import the public snapshot with `scripts/release-replay-check`, then run `verify-blocks` on the imported store with `POSTFIAT_REPLAY_PROFILE_DIR` set, pinned to one core, and summarise with `summarise.py`. A replay of the whole chain takes about 11 minutes with the profile on and 7 without, on top of the import.
