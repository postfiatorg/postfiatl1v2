# Mempool and Ordering Specification v1

**Status:** Active on `postfiat-wan-devnet-2` using the `Strict` timeout rule. Live risk G-H1: a single faulty leader can stall a height under `Strict`, and no halted-chain recovery procedure is documented yet. The `MergeSameBlock` fix (PR `#367`) is merged on `main` but not deployed or activated. Legacy HotStuff proposal/QC/two-chain simulation and admission-receipt code in `crates/ordering_fast/src/lib.rs` have zero callers in `crates/node`, while legacy timeout-certificate helpers (`verify_timeout_certificate` / `certify_timeout`) remain called via `verify_hotstuff_timeout_certificate`.
**Baseline:** `superstructure/manifests` (`bf29d01d7`)
**Component:** `mempool-and-ordering` (`superstructure/mempool-and-ordering/component.toml`)
**Code:** `crates/mempool_dag`, `crates/ordering_fast`
**Lean model:** `formal/lean/consensus-v2` (hand-written model of `crates/ordering_fast/src/consensus_v2.rs`; 136 theorems, 229 definitions; not a verification of Rust code)

## 1. Problem, terms, and non-negotiable safety rules

`mempool-and-ordering` provides two pure, in-memory protocol libraries for Post Fiat Layer 1 (`PFTL`):

1. **`crates/mempool_dag` (`postfiat-mempool-dag`):** validates a transaction batch (or empty heartbeat block) against a chain domain and computes a canonical SHA3-384 `BatchReference` (`batch_id`, `payload_hash`, `transaction_count`). Despite the crate name, it does **not** run DAG gossip or a pending-transaction queue. Mempool queues, sender sequence tracking, disk storage, and network transport live in `crates/node` (`crates/node/src/mempool_proposals.rs`, `crates/node/src/validator_loop.rs`).
2. **`crates/ordering_fast` (`postfiat-ordering-fast`):** implements Consensus v2 (`crates/ordering_fast/src/consensus_v2.rs`), an explicit prepare/precommit Byzantine fault-tolerant ordering protocol (not chained HotStuff), plus shared BFT quorum, leader-rotation, and batch-reference ordering helpers (`crates/ordering_fast/src/lib.rs`). Legacy unsigned HotStuff proposal/QC/two-chain simulation (`HotstuffProposal`, `HotstuffVote`, `QuorumCertificate`, `two_chain_commit_candidate`, `simulate_adversarial_ordering`) and `AdmissionReceipt` / `OmissionEvidence` types remain compiled in `crates/ordering_fast/src/lib.rs` with zero callers in `crates/node`; the legacy timeout-certificate types and helpers (`ConsensusDomain`, `ValidatorSet`, `TimeoutVote`, `certify_timeout`, `verify_timeout_certificate`) remain called by `crates/node` via `verify_hotstuff_timeout_certificate` (`crates/node/src/consensus_artifacts.rs`, `crates/node/src/block_finality.rs`).

### Key terms

- **Height (`h >= 1`):** sequential block slot on the chain.
- **View (`v >= 0`):** retry attempt at a fixed height; a **round** is the ordered pair `(height, view)` compared lexicographically (`ConsensusV2Round`).
- **QC (Quorum Certificate):** `>= q` valid ML-DSA-65 votes from distinct committee validators for the same `(domain, round, phase, block)` (`ConsensusV2QuorumCertificate`).
- **TC (Timeout Certificate):** `>= q` valid ML-DSA-65 timeout votes at `(height, view, Precommit)` authorizing view `view + 1` (`ConsensusV2TimeoutCertificate`).
- **`high_qc`:** the highest-ranked verified `Prepare` QC a validator or TC carries for the current height.
- **`locked_qc`:** the `Prepare` QC on which a validator has signed a `Precommit` vote; it forbids preparing a conflicting block unless a strictly newer `Prepare` QC unlocks it.
- **Nil vote:** a `ConsensusV2Vote` with `block = None`. The wire struct retains `Option<ConsensusV2BlockRef>` for protocol completeness, but `authorize_consensus_v2_precommit_vote` and `consensus_v2_commit_from_precommit_qc` reject nil QCs (`block.is_none()`), and live validators never lock on or commit a nil vote.

- **SP1 egress guest:** a zero-knowledge RISC-V verifier program (`programs/pfusdc-egress`, `programs/pft-lane-export`, `programs/pftl-uniswap-receipt`) that proves a PFTL Consensus v2 commit to an external blockchain.
- **FastLane transaction (`FastLanePrimaryTransactionV1`):** a fast-path batch operation covering primary deposits, redemptions, checkpoints, controls, and FastPay recovery.
- **Snapshots v6/v7:** serialized node checkpoint files (`crates/node/src/batch_snapshot.rs`) used to export and import chain and consensus state.

### Non-negotiable safety rules

1. **Unique commit per height.** Under at most `f = floor((n - 1) / 3)` Byzantine validators in a committee of `n`, two different blocks MUST NOT both obtain a verified Consensus v2 commit certificate at the same height.
2. **Persist before sign.** Every caller of `authorize_consensus_v2_prepare_vote`, `authorize_consensus_v2_precommit_vote`, or `authorize_consensus_v2_timeout_vote` MUST fsync the returned `ConsensusV2SafetyState` under a per-height lock (`crates/node/src/consensus_v2_store.rs`) before emitting any ML-DSA-65 signature. `crates/ordering_fast` is pure in-memory Rust and cannot enforce disk durability itself.
3. **Precommit QC is the sole commit boundary.** After Consensus v2 activation, only a verified non-nil `Precommit` QC (`consensus_v2_commit_from_precommit_qc` inside `verify_consensus_v2_commit`) commits a block. A lone `Prepare` QC or legacy certificate MUST NOT commit a block.
4. **Height-consistent timeout-QC acceptance.** Every validator and block-accepting observer verifying height `h` MUST apply the `ConsensusV2TimeoutQcRule` selected by `consensus_v2_timeout_qc_merge_activation_height` (`Strict` below activation, `MergeSameBlock` at/above activation). SP1 egress guests built from `main` are the sole exception: they apply `MergeSameBlock` from height 1 (`CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS = Some(1)`), which preserves identical commit acceptance under at most `f` faults (see Section 4.5).

## 2. Fault model and trust assumptions

For an active committee of `n >= 1` validators (`bft_fault_tolerance`, `bft_quorum_threshold` in `crates/ordering_fast/src/lib.rs`):

```text
f = floor((n - 1) / 3)
q = floor(2n / 3) + 1
```

For `n = 4`, `f = 1` and `q = 3`; for `n = 6` (live `postfiat-wan-devnet-2`), `f = 1` and `q = 5`. Every pair of quorums intersects in at least `2q - n > f` validators, leaving at least one honest validator in every intersection (`model_consensus_v2_quorum_intersection` supports `n = 1..=20`, unit-tested for `n = 4` and `n = 6` in `exhaustive_quorum_model_covers_n4_and_n6`; proved for all `n >= 1` in `formal/lean/consensus-v2/ConsensusV2/Quorum.lean`).

Safety depends on five assumptions outside this component:

1. **Byzantine bound:** at most `f` committee members equivocate or sign invalid state roots.
2. **Cryptography:** ML-DSA-65 unforgeability (`third_party/fips204`) and SHA3-384 collision resistance (`postfiat-crypto-provider`).
3. **Caller durability and locking:** `crates/node` holds its per-height safety lock across read, authorization, fsync, and signing (`crates/node/src/consensus_v2_store.rs`, `crates/node/src/consensus_v2_finality.rs`).
4. **Caller transaction validation and deterministic execution:** `crates/mempool_dag` does not verify transaction signatures or balances, and `crates/ordering_fast` treats `payload_hash` and `state_root` as opaque 48-byte hashes. Honest validators MUST validate transactions and compute identical `state_root`s before voting.
5. **Committee rotation continuity:** `consensus_v2.rs` enforces safety within one fixed `(committee_epoch, committee_root)` domain. Safe epoch transitions depend on governance quorum and registry continuity in `crates/node` and `crates/execution`.

## 3. Canonical batch commitment (`crates/mempool_dag/src/lib.rs`)

`crates/mempool_dag` binds a `TransactionBatch` to a `MempoolBatchDomain { chain_id, genesis_hash, protocol_version }` (requiring non-empty trimmed `chain_id`, 48-byte `genesis_hash` encoded as 96 lowercase hex characters, and `protocol_version > 0`) and enforces two hard bounds:

- `MAX_BATCH_TRANSACTIONS = 1024` total transactions across all families;
- `MAX_BATCH_PAYLOAD_BYTES = 1_048_576` (1 MiB) serialized JSON payload bytes.

Every transaction MUST pass its structural `.validate()` check and match `(chain_id, genesis_hash, protocol_version)` of the batch domain. For `FastLanePrimaryTransactionV1`, `reference_for_batch_with_fastlane_primary` additionally checks `canonical_bytes()` and chain-domain equality across all seven `FastLanePrimaryOperationV1` variants (`Deposit`, `OwnedDeposit`, `Redeem`, `AnchorCheckpoint`, `Control`, `FastPayRecoveryReveal`, `FastPayRecoveryDecision`).

### Backward-compatible hash domains

Eight transaction-family builders plus one empty heartbeat builder map onto nine SHA3-384 payload/reference hash domain pairs. Whenever a newer family vector is empty, the builder delegates to the prior domain so historical batches retain byte-identical `payload_hash` and `batch_id`:

1. Legacy transfers only (`build_transaction_batch`): `postfiat.mempool.payload.v2` / `batch_reference.v1`.
2. `+ payments_v2` (`build_mixed_transaction_batch`): `payload.v3` / `batch_reference.v2`.
3. `+ asset_transactions` (`build_mixed_transaction_batch_with_assets`): `payload.v4` / `batch_reference.v3`.
4. `+ escrow_transactions` (`build_mixed_transaction_batch_with_escrows`): `payload.v5` / `batch_reference.v4`.
5. `+ nft_transactions` (`build_mixed_transaction_batch_with_nfts`): `payload.v6` / `batch_reference.v5`.
6. `+ offer_transactions` (`build_mixed_transaction_batch_with_offers`): `payload.v7` / `batch_reference.v6`.
7. `+ atomic_swap_transactions` (`build_mixed_transaction_batch_with_atomic_swaps`): `payload.v8` / `batch_reference.v7`.
8. `+ fastlane_primary_transactions` (`attach_fastlane_primary_transactions`): `payload.fastlane.v1` / `batch_reference.fastlane.v1`.
9. Empty heartbeat block (`build_heartbeat_batch(domain, height)`): requires `height > 0` and zero transactions; hashed under `postfiat.mempool.heartbeat.payload.v1` / `heartbeat.batch.v1` so every idle height has a unique `batch_id`.

`reference_for_batch(domain, batch)` recomputes the reference and requires exact `batch.batch_id` match; `verify_batch_payload(domain, batch, reference)` requires exact `BatchReference` equality.

### Link from batch to block reference

When `crates/node` proposes height `h`, it orders the verified `BatchReference` through `next_reference(vec![reference])` (in `crates/node/src/mempool_proposals.rs` and `crates/node/src/batch_snapshot.rs`, which delegates to `order_references`), executes the batch to obtain `state_root` and any active commitment roots, records `BatchReference.payload_hash` into `BlockProposalFile.payload_hash`, and builds `ConsensusV2BlockRef` via `consensus_v2_block_ref*` in `crates/node/src/consensus_v2_finality.rs`.

## 4. Consensus v2 protocol (`crates/ordering_fast/src/consensus_v2.rs`)

### 4.1 End-to-end walkthrough of one height

```text
  TransactionBatch ──(crates/mempool_dag)──> BatchReference.payload_hash
                                                     │ (crates/node executes -> state_root)
                                                     v
  Height h, View 0:  Proposer ──Proposal(v=0, valid_qc=None, tc=None)──> Validators
                     Validators (persisted safety state) ──Prepare votes──> Prepare QC (v=0)
                     Validators (lock on Prepare QC)    ──Precommit votes──> Precommit QC (v=0) ──> COMMIT

  Timeout at View v: Validators (persisted timeout mark) ──Timeout(h, v, Precommit, high_qc)──> TC(h, v)
                     Next leader ──Proposal(v+1, valid_qc=TC.high_qc, tc=TC)──> Validators (unlock if newer QC)
```

1. **Initial state at height `h >= 1`:** `initial_consensus_v2_safety_state(domain, h)` sets `current_height = h` and all round marks and QCs (`highest_prepare_round`, `highest_precommit_round`, `highest_timeout_round`, `locked_qc`, `high_qc`, `last_signed_vote_digest`, `last_signed_timeout_digest`) to `None`. When a round mark is `None`, any round at height `h` (starting at `(h, 0)`) satisfies the strict-increase check.
2. **Height transitions:** `crates/ordering_fast` tracks one height per `ConsensusV2SafetyState`. Across heights, `crates/node/src/consensus_v2_store.rs` stores one safety-state file per height (namespaced by committee domain), loading `initial_consensus_v2_safety_state(domain, h)` when starting a fresh height. Locks and round marks do not carry across heights.
3. **Timers and pacemaker:** not specified or implemented in `crates/ordering_fast`. View-change timers, message retries, and leader-failure detection live in `crates/node/src/validator_loop.rs`.

### 4.2 Domains, block references, and canonical signing bytes

- **Committee (`ConsensusV2ValidatorSet::try_new`):** rejects duplicate validator IDs (`"duplicate consensus v2 validator"`), sorts validator IDs lexicographically (non-empty trimmed, `<= 256` bytes, no control characters), requires 1952-byte ML-DSA-65 public keys encoded as 3904 lowercase hex characters, computes `quorum = floor(2n / 3) + 1`, and hashes `committee_root` under `postfiat.consensus.committee-root.v2`.
- **Leader selection (`leader_for_view`):** deterministic round-robin `sorted_validators[((height % n) + (view % n)) % n]`.
- **Block references (`ConsensusV2BlockRef`):** require `height > 0` and 48-byte hashes encoded as 96 lowercase hex characters for `parent_block_id`, `payload_hash`, and `state_root`. Five versioned `block_id` domains preserve historical hashes as optional commitment roots activate: `block-id.v2` (base), `bridge-exit-root.v1` (+ `bridge_exit_root`), `pftl-uniswap-receipt-root.v1` (+ `pftl_uniswap_receipt_root`), `external-lane-export-root.v1` (+ `external_lane_export_root`), and `block-clock.v1` (+ `time_and_late_votes_root`).
- **Canonical signing bytes:** every signed artifact is serialized with explicit `key=len:value\n` framing for strings (`append_str_field`) and `key=value\n` for integers (`append_u32_field`, `append_u64_field`) excluding its `signature` field, and verified with ML-DSA-65 (`ML_DSA_65_ALGORITHM`) under a distinct context string:
  - Proposal (`CONSENSUS_V2_PROPOSAL_CONTEXT` = `postfiat-l1-v2/consensus-proposal/v2`): `schema`, `domain`, `round (height, view)`, `block`, optional `valid_qc`, optional `timeout_certificate_id`, `proposer`.
  - Vote (`CONSENSUS_V2_VOTE_CONTEXT` = `postfiat-l1-v2/consensus-vote/v2`): `schema`, `domain`, `round`, `phase (prepare | precommit)`, optional `block`, `validator`.
  - Timeout vote (`CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT` = `postfiat-l1-v2/consensus-timeout-vote/v2`): `schema`, `domain`, `round`, `phase`, optional `high_qc`, `validator`.

### 4.3 State transitions and shared round floor

1. **Shared cross-phase round floor (`require_consensus_v2_monotone_round`):** every authorization (prepare, precommit, or timeout) MUST satisfy `round >= max(highest_prepare_round, highest_precommit_round, highest_timeout_round)` (treating `None` as no floor) and MUST strictly exceed its own phase's previous mark (`round > highest_<phase>_round` when `Some`). A validator therefore signs at most one prepare, one precommit, and one timeout per view and never regresses rounds across phases.
2. **Proposal verification (`verify_consensus_v2_proposal`):** verifies domain, committee root, recomputed `block_id`, deterministic leader, and proposer ML-DSA-65 signature. At `view == 0`, `timeout_certificate`, `timeout_certificate_id`, and `valid_qc` MUST all be `None`. At `view > 0`, a verified `Precommit`-phase TC MUST be present with `tc.round.height == proposal.round.height`, `tc.round.view.checked_add(1) == Some(proposal.round.view)` (preventing `u64::MAX` overflow), matching `timeout_certificate_id`, and `proposal.valid_qc == tc.high_qc`. If `valid_qc` is `Some`, it MUST resolve in `ConsensusV2QcGraph` to a verified prior `Prepare` QC for `proposal.block` at the same height and strictly lower view.
3. **Prepare authorization (`authorize_consensus_v2_prepare_vote`):** verifies the proposal, enforces the round floor, and checks `locked_qc`. If locked on a different block, prepare MUST fail unless `proposal.valid_qc` is a `Prepare` QC for `proposal.block` with `valid_qc.round > locked_qc.round`.
4. **Precommit authorization (`authorize_consensus_v2_precommit_vote`):** verifies a non-nil `Prepare` QC (`>= q` strictly ascending distinct committee votes), enforces the round floor, rejects any QC whose round regresses below `locked_qc.round` or conflicts at equal round, and updates `locked_qc` and `high_qc`.
5. **Timeout authorization (`authorize_consensus_v2_timeout_vote`):** enforces the round floor, resolves any reported `high_qc` against `ConsensusV2QcGraph` (must be a `Prepare` QC at `round.height` with `view <= round.view`), and updates `highest_timeout_round` and `high_qc`. `certify_consensus_v2_timeouts` and `verify_consensus_v2_timeout_certificate` require uniform `vote.phase == certificate.phase`, while `verify_consensus_v2_proposal` enforces `timeout_certificate.phase == ConsensusV2Phase::Precommit`.
6. **Commit verification (`verify_consensus_v2_commit`):** rejects `commit.prior_qcs.len() > validators.validators.len()` before signature checks, inserts unique prior `Prepare` QCs into a cloned `ConsensusV2QcGraph`, verifies the proposal (and optional TC), verifies `prepare_qc` and `precommit_qc` for the exact proposal round and block, and returns the committed block from `consensus_v2_commit_from_precommit_qc`.

### 4.4 Safety argument and cross-height linkage

Under at most `f = floor((n - 1) / 3)` Byzantine validators, the rules in Section 4.3 deliver unique commit per height (`Rule 1`):

1. **Same-view uniqueness:** In any fixed `(height, view)`, every honest validator enforces `round > highest_prepare_round` (and `round > highest_precommit_round`), so an honest validator signs at most one `Prepare` vote and at most one `Precommit` vote per view. Because any two quorums of size `q` intersect in at least `2q - n > f` validators, at least one honest validator belongs to both, so two distinct blocks cannot both obtain a `Prepare` QC (or `Precommit` QC) in the same view.
2. **Cross-view persistence of locks:** Suppose block `B` commits at view `v` via a `Precommit` QC. At least `q - f` honest validators signed `Precommit` for `B` at view `v` and durably set `locked_qc` to a `Prepare` QC for `B` at view `v` before emitting their signature (`Rule 2`). Because the shared round floor forbids signing `Precommit` at view `v` after preparing or timing out at any view `v' > v`, no honest validator can prepare a conflicting block at `v' > v` and later precommit `B` at `v`. Likewise, if a validator times out with `high_qc = None` at view `v` and then precommits `B` at the same view `v` (issue `#375`), `locked_qc` is still set at view `v` before any view `v' > v` prepare, so safety holds.
3. **No conflicting prepare at higher views:** Consider the smallest view `v' > v` in which any `Prepare` QC forms for a block `B' != B`. Any quorum of `Prepare` votes at `v'` intersects the `Precommit` quorum at `v` in at least one honest validator `u` holding `locked_qc` with `locked_qc.round >= (h, v)` for `B`. Because `u` obeys the shared round floor and lock rule (`apply_consensus_v2_prepare_vote_to_safety`), `u` refuses to prepare `B'` unless `proposal.valid_qc` is a verified `Prepare` QC for `B'` at some view `v''` with `v < v'' < v'`. By minimality of `v'`, no such `Prepare` QC exists.
4. **Conclusion:** No conflicting `Prepare` QC—and therefore no conflicting `Precommit` QC or commit (`Rule 3`)—can form at any view `v' >= v`.
5. **Cross-height parent linkage:** `crates/ordering_fast` certifies one height at a time and resets `ConsensusV2SafetyState` per height. Chain continuity across heights is enforced by `crates/node`: `consensus_v2_parent_block_id` (`crates/node/src/consensus_v2_finality.rs`) binds height 1 to `consensus_v2_genesis_parent_id(domain)` and height `h > 1` to `block.parent_hash`, and `crates/node` validates that every proposed block's `parent_hash` matches the locally committed block at height `h - 1` before authorizing any vote.

### 4.5 Timeout-QC selection rule (`ConsensusV2TimeoutQcRule`)

A TC selects the highest-ranked `Prepare` QC reported by its timeout votes. `qc_rank` compares `(height, view, phase_rank)` as a general total order, though TC verification restricts candidates to same-height `Prepare` QCs:

- **`Strict` (below `consensus_v2_timeout_qc_merge_activation_height`):** scans votes once in canonical validator-ID order, tracking the current highest-ranked QC; if another vote reports a QC of equal rank that differs in any field (including `certificate_id`), verification fails immediately. Because two `Prepare` QCs for the **same block** from different signer subsets have different `certificate_id`s, `Strict` refuses them (see Gap G-H1).
- **`MergeSameBlock` (at/above activation height, PR `#367`):** two-pass, order-independent selection. Finds `max_rank`; if all reported QCs at `max_rank` name the same block, selects the one with the lexicographically smallest `certificate_id`; if two name different blocks, refuses the TC. Wherever `Strict` accepts, `MergeSameBlock` returns the exact same QC.

**Why the SP1 egress guest exception in Rule 4 is safe:** SP1 egress guests built from `main` pass `CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS = Some(1)`, so they apply `MergeSameBlock` at every height `>= 1` even below the chain's activation height. Under at most `f` Byzantine validators, this cannot diverge from validator commit decisions:
1. *No false rejects:* on every timeout vote set that `Strict` accepts, `MergeSameBlock` returns the exact same `high_qc`, so the guest accepts every block committed by `Strict` validators.
2. *No false accepts:* `verify_consensus_v2_commit` requires a verified `Precommit` QC signed by `>= q` committee validators. Because vote signing bytes bind `(domain, round, phase, block)` and not the timeout certificate, a guest-accepted commit could in principle pair a merged TC with an already-committed block's `Precommit` QC, but it can never accept a conflicting block: under at most `f` Byzantine validators, Rule 1 guarantees that at most one block can ever obtain a valid `Precommit` QC at height `h`, regardless of which TC accompanies it.

### 4.6 Enforcement boundary with `crates/node`

| Step | Enforced in `mempool-and-ordering` | Enforced in `crates/node` / `crates/execution` |
| --- | --- | --- |
| Batch assembly | Structural `.validate()`, domain match, `<= 1024` txs, `<= 1 MiB` JSON, SHA3-384 `BatchReference` | Transaction signatures, sender sequence, balances/fees, mempool admission queue (`mempool_proposals.rs`) |
| Proposal | Leader rotation, recomputed `block_id`, ML-DSA-65 signature, TC and `valid_qc` binding | Deterministic execution (`state_root` and commitment roots), durable proposer proposal-hash lock (`block_finality.rs`) |
| Prepare / Precommit / Timeout | Shared round floor, per-phase strict monotonicity, lock/unlock rule, QC/TC quorum and canonical vote order | Per-height mutual exclusion and fsync of per-height `ConsensusV2SafetyState` files before signing (`consensus_v2_store.rs`, `consensus_v2_finality.rs`); timers and transport (`validator_loop.rs`) |
| Commit | `prior_qcs` count bound, full ancestry/proposal/prepare/precommit QC verification | Block persistence, ledger apply, snapshot v6/v7 export/import mirroring (`batch_snapshot.rs`), SP1 egress proof verification (`crates/pfusdc_proofs`) |

## 5. Failure, recovery, and liveness behaviour

- **Fail-closed pure transitions:** All validation, certification, and safety-state transition functions in `crates/mempool_dag` and `crates/ordering_fast` return `Result<_, AvailabilityError>` or `Result<_, OrderingError>` without mutating caller state on error.
- **Failed leader recovery:** When the view-`v` leader fails, `q` validators sign timeout votes for `(height, v, Precommit)` to form a TC that authorizes view `v + 1`'s leader (`leader_for_view`). If the TC carries a `high_qc`, view `v + 1` MUST repropose that block.
- **Two-QC faulty-leader stall under live `Strict` rule:** Under `Strict`, a single faulty leader (within `f = 1`) can distribute two same-block `Prepare` QCs from distinct signer subsets and go silent; any timeout quorum containing both QCs is refused, preventing that height from advancing automatically (see Gap G-H1 in Section 8 for status and closure steps).
- **Same-view timeout-then-precommit one-view cost (issue `#375`):** A validator may timeout with `high_qc = None` and then precommit in the same view. If `f + 1` validators do so, view `v + 1`'s fresh proposal cannot reach quorum under their locks, and view `v + 2` reproposes the locked block and commits (cost: one extra view, not a deadlock; tested for `n = 4` in `timeout_then_same_view_precommit_costs_one_view_then_commits_n4`).
- **Mixed-version upgrade safety:** During a `MergeSameBlock` rollout, an un-upgraded node refuses a merged TC and stalls at that height rather than forking. An un-rotated SP1 egress guest cannot prove a block carrying a merged TC until rotated (`docs/runbooks/consensus-v2-timeout-qc-merge.md`).
- **Durable safety state and crash recovery:** Per-height files written by `crates/node/src/consensus_v2_store.rs` are the live durable source of truth for `ConsensusV2SafetyState` (persisted before signing under a per-height guard). Snapshots v6/v7 (`crates/node/src/batch_snapshot.rs`) mirror `ConsensusV2SafetyState` and verified QCs for snapshot export/import recovery. Liveness requires partial synchrony, an honest proposer, and `>= q` responsive validators; `formal/lean/consensus-v2` (`ViewChangeLiveness.lean`) proves general timeout-QC formation under `MergeSameBlock`, but explicitly does **not** prove end-to-end network liveness.

## 6. How it is tested today

- **Crate unit suites (59 tests, CI `.github/workflows/rust-ci.yml`):** `cargo test -p postfiat-mempool-dag -p postfiat-ordering-fast` runs:
  - `crates/mempool_dag/src/lib.rs` (16 tests): 2 bound tests (`rejects_batches_above_transaction_limit`, `rejects_batches_above_payload_limit`) plus 14 tests covering deterministic hashing, transfers, assets, atomic swaps, escrows, NFTs, offers, legacy delegation, heartbeat uniqueness, domain binding, and tamper rejection. *Not directly unit-tested inside `crates/mempool_dag`:* `payments_v2` and `fastlane_primary_transactions` (exercised in `crates/node`).
  - `crates/ordering_fast/src/lib.rs` (22 tests): `order_references`, quorum thresholds, leader rotation, inactive HotStuff simulation/equivocation, and inactive `AdmissionReceipt` / `OmissionEvidence`.
  - `crates/ordering_fast/src/consensus_v2/tests.rs` (10 tests): exhaustive quorum model (`n=4`, `n=6`), canonical domain/signature binding, `bridge_exit_root` and `pftl_uniswap_receipt_root` binding, typed timeout ranking, durable lock/commit boundary, `u64::MAX` timeout-view overflow rejection, failed-proposer recovery, and adversarial delay/loss/partition/restart safety. *Not directly unit-tested inside `crates/ordering_fast`:* `external_lane_export_root`, `time_and_late_votes_root`, and an isolated `commit.prior_qcs.len() > validators.validators.len()` bound test (exercised in `crates/node`).
  - `crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs` (5 tests): cross-phase round floor, same-view progression, merge of distinct signer-subset QCs, order independence, and 332 delayed-certificate schedules for `n=4` and `n=6`.
  - `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs` (6 tests): exact activation height switch, backward compatibility, `n=4` and `n=6` faulty-leader stall/recovery, 200,000 random vote sets comparing `Strict` vs. `MergeSameBlock`, and same-view timeout-then-precommit recovery.
- **Seeded fuzzing (CI job `seeded-fuzz-harness` in `.github/workflows/rust-ci.yml`, 256 iterations):** `crates/fuzz_harness/src/main.rs` runs `consensus-round-monotonicity` (fuzzing `authorize_consensus_v2_timeout_vote` with `high_qc = None` only), `mempool-sequence-invariants` (node mempool queue), and `ordering-reference-invariants` (`order_references` / `next_reference`). Active `verify_consensus_v2_proposal`, `verify_consensus_v2_qc`, `verify_consensus_v2_timeout_certificate`, `verify_consensus_v2_commit`, and `crates/mempool_dag` batch verification are **not** fuzzed (Gap G-M2).
- **Benchmarks (not in CI):** `crates/bench_harness/src/main.rs` (`bench_ordering`) times `build_transaction_batch` (`crates/mempool_dag`) together with `order_references` (`crates/ordering_fast`); `crates/node` currently calls `next_reference` with 1-element `Vec`s (`vec![reference]`), and Consensus v2 verification is not benchmarked.
- **Downstream node and proof tests (CI `.github/workflows/rust-ci.yml`):** `crates/node/src/consensus_v2_delayed_certificate_tests.rs`, `crates/node/src/consensus_v2_store.rs`, `crates/node/src/main_parts/tests/transport_batch_payload_tests.rs`, `crates/node/src/main_parts/tests/block_clock_late_vote_tests.rs`, `crates/node/src/validator_loop_tests.rs`, `crates/node/src/tests/external_lane_export_tests.rs`, and `crates/pfusdc_proofs/src/tests.rs`.
- **Lean formal checker (CI `.github/workflows/lean-formal-verification.yml`):** `python3 scripts/check-lean-formal-proofs` builds `formal/lean/consensus-v2`, audits axioms, replays all modules through `lean4checker`, verifies all 136 theorem and 229 definition SHA-256 fingerprints in `lean-check.toml`, and runs `consensus_v2_check`.
- **Release replay gate:** `scripts/release-replay-check` replays archived `postfiat-wan-devnet-2` blocks from genesis.

## 7. Deployment status (as of 2026-12-01)

Recorded in `docs/status/master-state.md`:

- **`crates/mempool_dag` and Consensus v2 (`Strict` rule + shared round floor):** compiled-in and **activated** on all six `postfiat-wan-devnet-2` validators running `v0.5.0-devnet2` (`9f04bf2a`, at chain height 2059 on 2026-11-30). The shared round floor (`require_consensus_v2_monotone_round`) has shipped in every fleet release since 2026-11-21 (`674dbb18a` through `9f04bf2a`).
- **`ConsensusV2TimeoutQcRule::MergeSameBlock` (PR `#367`):** merged on `main` at `0bbd1d07f` (after `v0.5.0-devnet2`), **not yet deployed or activated** on `postfiat-wan-devnet-2`. No target release date is recorded in the repository.
- **Legacy HotStuff simulation and `AdmissionReceipt` / `OmissionEvidence` (`crates/ordering_fast/src/lib.rs`):** compiled-in with zero callers in `crates/node` (`HotstuffProposal`, `HotstuffVote`, `QuorumCertificate`, `two_chain_commit_candidate`, `simulate_adversarial_ordering`, `AdmissionReceipt`, `OmissionEvidence`). Legacy timeout-certificate helpers (`ConsensusDomain`, `ValidatorSet`, `TimeoutVote`, `certify_timeout`, `verify_timeout_certificate`) remain active in `crates/node` via `verify_hotstuff_timeout_certificate`.

## 8. Known gaps and risk triage

**Severity rubric:** **High** = can cause consensus fork, stall requiring operator upgrade/intervention, or silent safety loss on an active network; **Medium** = bounded extra-view cost, missing fuzz/unit/crash coverage on active consensus code, or formal-assurance scope limit; **Low** = inactive code or crate-naming drift. All owners are currently `unassigned` (`owner = ""` in `superstructure/mempool-and-ordering/component.toml`; no target dates are recorded in the repository).

### High severity

- **G-H1 — Two-QC faulty-leader stall remains live under `Strict` until PR `#367` is deployed and activated.** Under `v0.5.0-devnet2` (`Strict`), a single faulty leader (within `f = 1`) distributing two same-block `Prepare` QCs from distinct signer subsets prevents any TC containing both from forming, halting that height. Because on-chain ratification (`ratify-consensus-v2-timeout-qc-merge-activation-height`) requires an activation height strictly greater than the ratification block (`invalid_consensus_v2_timeout_qc_merge_activation_height`), an already-halted chain cannot ratify its own fix, and `docs/runbooks/consensus-v2-timeout-qc-merge.md` does not yet document an out-of-band halted-chain recovery procedure. *Fix readiness (no mitigation active on `postfiat-wan-devnet-2` today):* `MergeSameBlock` is merged on `main` (`0bbd1d07f`) with 200,000-case equivalence tests and Lean proofs (`TimeoutQc.lean`), but is neither deployed nor activated, and no owner or release date is recorded in the repository. *Closure:* (1) first document and rehearse an out-of-band halted-chain recovery procedure in `docs/runbooks/consensus-v2-timeout-qc-merge.md`; (2) assign an owner and deploy a release containing `#367` to all validators and observers; (3) rotate the three SP1 egress guest verifying keys (`programs/pfusdc-egress`, `programs/pft-lane-export`, `programs/pftl-uniswap-receipt`); (4) ratify `consensus_v2_timeout_qc_merge_activation_height`.

### Medium severity

- **G-M1 — Same-view timeout-then-precommit can waste one extra view (issue `#375`).** If `f + 1` validators timeout with `high_qc = None` and later precommit in the same view, view `v + 1` fails to reach quorum and view `v + 2` reproposes the locked block (tested for `n = 4` in `timeout_then_same_view_precommit_costs_one_view_then_commits_n4`). *Closure:* resolve issue `#375` by either forbidding same-view precommit after timeout or closing it as an accepted one-view liveness cost with an `n = 6` regression test.
- **G-M2 — Fuzzing and benchmarks omit active Consensus v2 verifiers and `crates/mempool_dag` batch verification.** CI `seeded-fuzz-harness` runs only 256 iterations and exercises `authorize_consensus_v2_timeout_vote` (`high_qc = None` only), node mempool sequences, and `order_references`; active `verify_consensus_v2_proposal`, `verify_consensus_v2_qc`, `verify_consensus_v2_timeout_certificate`, `verify_consensus_v2_commit`, and `reference_for_batch` are unfuzzed. *Closure:* add seeded fuzz targets for Consensus v2 QC/TC/commit verification (including non-`None` `high_qc`) and `crates/mempool_dag::reference_for_batch` in `crates/fuzz_harness`.
- **G-M3 — Missing local crate unit tests for newer batch families, block roots, and `prior_qcs` bound.** Inside `crates/mempool_dag`, `payments_v2` and `fastlane_primary_transactions` lack direct unit tests; inside `crates/ordering_fast`, `external_lane_export_root`, `time_and_late_votes_root`, and `commit.prior_qcs.len() > validators.validators.len()` lack isolated unit tests (covered only indirectly through `crates/node`). *Closure:* add direct unit tests for each in `crates/mempool_dag/src/lib.rs` and `crates/ordering_fast/src/consensus_v2/tests.rs`.
- **G-M4 — `crates/mempool_dag` payload hashing relies on `serde_json::to_vec` without per-family golden vectors.** Only legacy transfers have a golden-vector hash test (`builds_deterministic_references`); `scripts/release-replay-check` partially mitigates drift for families present in archived blocks, but a struct change in unarchived families would silently alter `payload_hash`. *Closure:* add deterministic golden-vector hash tests for all nine batch hash domains in `crates/mempool_dag/src/lib.rs`.
- **G-M5 — `formal/lean/consensus-v2` omits end-to-end network liveness and is not mechanically linked to Rust.** Rust edits to `consensus_v2.rs` do not break the Lean proofs, and while `ViewChangeLiveness.lean` proves general timeout-QC formation under `MergeSameBlock`, end-to-end multi-validator network liveness remains unproven formally. *Closure:* add a CI review checklist or extraction check tying `consensus_v2.rs` changes to `formal/lean/consensus-v2`, and decide whether to formalize end-to-end partial-synchrony liveness.
- **G-M6 — No crash-injection test verifies persist-before-sign ordering in `crates/node`.** Safety rule 2 requires fsyncing `ConsensusV2SafetyState` before signing (`crates/node/src/consensus_v2_store.rs`), but the listed suites do not inject a crash between persistence and signature emission. *Closure:* add a fault-injection test in `crates/node` verifying that an aborted persistence step prevents signature emission and preserves the round floor on restart.

### Low severity

- **G-L1 — Unused unsigned HotStuff proposal/QC/simulation and `AdmissionReceipt` / `OmissionEvidence` code remain in `crates/ordering_fast/src/lib.rs`.** *Closure:* move unused simulation and admission-receipt code behind a feature flag or separate crate (keeping `verify_timeout_certificate` / `certify_timeout` available while `crates/node` still calls `verify_hotstuff_timeout_certificate`) so it cannot be confused with Consensus v2.
- **G-L2 — `crates/mempool_dag` crate name implies a DAG gossip/mempool queue that lives in `crates/node`.** *Closure:* add a crate-level README/doc comment pointing contributors to `crates/node/src/mempool_proposals.rs` for mempool admission.

## Appendix A: Test catalog (`cargo test -p postfiat-mempool-dag -p postfiat-ordering-fast`)

- **`crates/mempool_dag/src/lib.rs` (16):** `builds_deterministic_references`, `asset_transactions_are_committed_to_batch_reference`, `atomic_swap_transactions_use_new_reference_domain_and_cover_signed_bytes`, `atomic_swap_batch_keeps_fixed_family_order`, `empty_atomic_swap_family_delegates_to_legacy_reference_path`, `escrow_transactions_are_committed_to_batch_reference`, `nft_transactions_are_committed_to_batch_reference`, `offer_transactions_are_committed_to_batch_reference`, `reference_commits_to_chain_domain`, `rejects_tampered_batch_id`, `rejects_malformed_batch_domain`, `rejects_batches_above_transaction_limit`, `rejects_malformed_batch_transactions`, `rejects_cross_domain_batch_transactions`, `rejects_batches_above_payload_limit`, `heartbeat_batches_have_one_id_per_height_and_carry_nothing`.
- **`crates/ordering_fast/src/lib.rs` (22):** `orders_references_deterministically`, `deduplicates_exact_references_before_assigning_heights`, `keeps_same_batch_id_with_distinct_payload_evidence`, `computes_supermajority_quorum_thresholds`, `canonicalizes_validator_set_and_rotates_leaders`, `proposal_id_has_canonical_golden_vector`, `quorum_certificate_accepts_supermajority_subset`, `quorum_certificate_rejects_wrong_leader`, `quorum_certificate_rejects_under_quorum_duplicate_and_wrong_target_votes`, `timeout_certificate_accepts_quorum_with_one_shared_high_qc`, `timeout_certificate_rejects_lexicographic_selection_of_opaque_high_qc_ids`, `legacy_certificates_reject_deserialized_false_quorum`, `certificate_verifiers_reject_tampered_evidence`, `detects_proposal_and_vote_equivocation`, `two_chain_commit_candidate_commits_parent_when_child_is_certified`, `adversarial_simulation_preserves_safety_under_network_faults`, `adversarial_simulation_rejects_non_stale_vote_faults`, `conflicting_simulated_commits_are_rejected`, `admission_receipts_form_quorum_aggregate_with_conservative_bucket`, `admission_receipts_reject_conflicting_duplicate_validator`, `admission_receipts_reject_missing_quorum_stale_and_forged_inputs`, `omission_evidence_requires_valid_threshold_aggregates`.
- **`crates/ordering_fast/src/consensus_v2/tests.rs` (10):** `exhaustive_quorum_model_covers_n4_and_n6`, `canonical_v2_artifacts_bind_domain_committee_round_block_phase_and_signer`, `consensus_v2_commit_must_bind_the_exact_bridge_exit_root`, `consensus_v2_signatures_bind_the_exact_pftl_uniswap_receipt_root`, `typed_timeout_qc_ranking_uses_numeric_round_and_resolves_every_reference`, `durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary`, `consensus_v2_proposal_rejects_exhausted_timeout_view_without_overflow`, `consensus_v2_max_view_timeout_property_rejects_all_successor_proposals`, `failed_proposer_advances_and_commits_for_n4_and_n6_with_restart_safe_locks`, `adversarial_delay_loss_duplication_reorder_partition_byzantine_and_restart_are_safe_n4_n6`.
- **`crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs` (5):** `every_phase_rejects_a_round_below_any_persisted_phase`, `same_view_phase_progression_and_historical_verification_remain_valid`, `timeout_certificate_merges_distinct_signer_subset_prepare_qcs_for_same_block`, `highest_timeout_qc_is_order_independent_and_rejects_max_rank_block_conflict`, `delayed_certificate_quorum_schedules_preserve_unique_commit_for_n4_and_n6`.
- **`crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs` (6):** `rule_switches_exactly_at_the_activation_height`, `certificates_the_release_accepts_are_unchanged_by_activation`, `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4`, `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n6`, `strict_rule_equals_release_and_merge_rule_extends_it_on_random_vote_sets`, `timeout_then_same_view_precommit_costs_one_view_then_commits_n4`.
