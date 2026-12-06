# Consensus and Governance v1

## Plain-English summary

1. Block ordering and finality run on Consensus v2, a two-stage BFT protocol where a supermajority of validators (`floor(2n/3) + 1`) prepares and then precommits each block.
2. Once a block gathers a Precommit quorum certificate, no conflicting block can become final at that height while fewer than a third of validators are faulty.
3. Cobalt does not order or finalize blocks; on this codebase it is a separate, narrowly scoped governance process that only approves validator registry changes when switched on.
4. Even when Cobalt is active, every other governance rule (activation heights, pauses, bridge routes, FastPay, and FastSwap) still goes through Foundation-mode signed approvals.
5. On the controlled devnet (`postfiat-wan-devnet-2`), six Foundation-administered validators run Consensus v2 on `v0.5.0-devnet2`; Cobalt was last verified active for validator changes at height 924, and no independent outside validator has been admitted.
6. The running devnet binary (`v0.5.0-devnet2`) predates four changes already merged on `main`: merged timeout certificates (`MergeSameBlock`), supermajority quorum enforcement on all governance actions (`governance_bft_quorum_v1`), the autonomous validator block loop (`validator_loop`), and the block clock with late attendance votes.
7. Before `governance_bft_quorum_v1` activates, a single validator can satisfy the self-declared quorum on plain amendments and Foundation-mode validator key rotations; on `v0.5.0-devnet2` that fix is not deployed.
8. Live Cobalt verification checks 41 ML-DSA-65 signatures inside a compressed protocol certificate plus 5 separate authorization signatures (46 total at 6 validators) for one key rotation, but never runs the trust-graph safety witness, cover extractor, or quorum-overlap check on the new trust graph.
9. Several Cobalt pieces exist only as libraries, drills, or advisory sidecars and are not wired into live consensus: the `CobaltShadowService` sidecar, the ABBA live common coin (which returns an error in live mode), independent operator admission policy, and the decision oracle.
10. Compact votes (`CompactVoteSet`), multi-scheme validator and governance signatures (ML-DSA-87 and SLH-DSA), and proof of possession on new validator keys are not yet wired into consensus or governance on `main`.

| Field | Value |
|---|---|
| Document scope | **As-built specification** of `public/main` at `ed1ec35fbd22f1d500da93768d41eaa0656779ca` (Sections 1–4, 6–9), plus a **standalone founder brief** on how this subsystem interfaces with the planned replacement devnet (Section 5, clearly marked as proposed / open choices) |
| Live fleet baseline | `v0.5.0-devnet2` (`9f04bf2a22c7b0e74ce927d20c91e9d18def6c16`), observed on `postfiat-wan-devnet-2` at height `2059` on 2026-11-30 |
| SuperStructure box | `consensus` ([component.toml](../../superstructure/consensus/component.toml)) |
| Code covered | `crates/ordering_fast`, `crates/consensus_cobalt`, `crates/cobalt_decision_oracle`, `crates/types/src/{block_clock_types.rs, compact_vote.rs, core_chain.rs, shielded_bridge_governance.rs}`, `crates/node/src/{block_clock.rs, block_replay_wallet.rs, cobalt_*.rs, consensus_artifacts.rs, consensus_v2_*.rs, execution_actions.rs, governance.rs, storage_commit.rs, storage_vote_guard.rs, validator_loop.rs, validator_signer*.rs, vote_locks.rs}` |
| Formal proofs | `formal/lean/consensus-v2` (136 pinned theorems and 229 definitions in `lean-check.toml`; covers Consensus v2 safety only, not Cobalt) |

---

## 1. Scope and limits (read first)

Sections 1–4 and 6–9 describe the code on `public/main` (`ed1ec35fb`) strictly as implemented today. Section 5 is a separate, standalone brief explaining how governance and Cobalt interact with the three planned new-chain changes and listing the open founder decisions; nothing in Section 5 is built unless explicitly cited as live on `main`.

The `consensus` component covers two distinct subsystems that do not share a consensus loop:

1. **Part 1 — Block ordering and finality (Section 2):** Consensus v2 (`crates/ordering_fast/src/consensus_v2.rs`, `crates/node/src/consensus_v2_*.rs`, `vote_locks.rs`, `storage_vote_guard.rs`, `validator_loop.rs`, `block_clock.rs`, `validator_signer*.rs`). This subsystem proposes blocks, exchanges Prepare, Precommit, and Timeout votes, commits blocks, tracks block timestamps and late attendance votes, and enforces validator double-sign locks.
2. **Part 2 — Cobalt and on-chain governance (Section 3):** `crates/consensus_cobalt`, `crates/cobalt_decision_oracle`, and `crates/node/src/{cobalt_*.rs, governance.rs, consensus_artifacts.rs, execution_actions.rs, block_replay_wallet.rs, storage_commit.rs}`. This subsystem authorizes validator-registry changes and protocol amendments off-chain, verifies them inside `batch_kind = "governance"` Consensus v2 blocks, and activates them at scheduled heights.

### Limits and what is NOT guaranteed or NOT built

Five structural limits apply across this specification (see Section 7 for the complete itemized findings `F1–F13` and exact code locations):

- **Proof boundary:** `formal/lean/consensus-v2` proves Consensus v2 safety only (hand-written model, not mechanically extracted from Rust); it does not prove liveness and does not model Cobalt, cryptography, networking, timers, or committee changes.
- **Deployment lag:** The recorded `postfiat-wan-devnet-2` binary (`v0.5.0-devnet2`, height `2059`) predates `MergeSameBlock` (F2), `governance_bft_quorum_v1` (F1), `validator_loop`, and `block_clock`, and still runs software key files rather than `validator-signer` (no HSM custody exists).
- **Cobalt live verification gaps:** Live Cobalt admission governs only validator registry updates (F8), never checks the new trust graph's safety witness or overlap (F3), uses a single-shot synchronous transcript with no live ABBA common coin (F4), and leaves the shadow sidecar, admission policy, entry profile, and decision oracle unwired (F13).
- **Key and format gaps:** Consensus v2, Cobalt, and governance hardcode `ML-DSA-65`, triple-carry hex-JSON votes (`CompactVoteSet` is unwired; F11), lack proof of possession on new validator keys (F5), and cannot sign governance or Cobalt messages through `validator-signer` (F7).
- **Operational centralization:** All six recorded devnet-2 validators are Foundation-administered; independent outside validator admission has never run on a chain.

---

## 2. Part 1 — Block ordering and finality (Consensus v2, block clock, and pacemaker)

Consensus v2 orders one block per height `h >= 1` using an explicit two-phase BFT loop over a fixed sorted validator committee:

```mermaid
flowchart LR
    P["Leader(h, v)<br/>ConsensusV2Proposal"] --> PV["Prepare Votes<br/>(>= q = floor(2n/3)+1)"]
    PV --> PQC["Prepare QC<br/>(updates durable lock & high_qc)"]
    PQC --> PCV["Precommit Votes<br/>(>= q)"]
    PCV --> PCQC["Precommit QC<br/>(sole commit boundary)"]
    P -. "view timeout" .-> TV["Timeout Votes<br/>(carry highest Prepare QC)"]
    TV --> TC["Timeout Certificate<br/>(>= q, Strict or MergeSameBlock)"]
    TC --> Next["Leader(h, v+1)<br/>reproposes high_qc block or fresh block"]
```

### Network, fault, and synchrony assumptions

- **Safety (agreement):** Holds under an asynchronous network (arbitrary message delay, loss, duplication, and reordering) whenever at most `f = floor((n - 1) / 3)` validators are Byzantine, honest validators keep durable safety state across restarts without rollback, and honest ML-DSA-65 signatures are unforgeable.
- **Liveness (progress):** Requires partial synchrony — authenticated point-to-point links with an unknown bounded delivery delay after Global Stabilization Time (GST) — at most `f` faulty validators, exponentially growing view timeouts (`validator_loop`), and **`MergeSameBlock`** active (`C6`). Under the released `Strict` timeout-QC rule (`v0.5.0-devnet2`), a single faulty leader can deadlock a height permanently even after GST.

### Numbered rules (Part 1)

#### C1. Active committee, fault bound, quorum, and deterministic leader rotation
- **Rule:** A committee must contain `n >= 1` unique non-empty validator IDs sorted strictly lexicographically by UTF-8 `validator_id`, each carrying a `1,952`-byte ML-DSA-65 public key. Fault tolerance is `f = (n - 1) / 3` (integer floor) and supermajority quorum is `q = (2 * n) / 3 + 1`. For any height `h` and view `v`, the sole permitted proposer is `sorted_validators[((h % n) + (v % n)) % n]`. Because sorting is lexicographic UTF-8 (not numeric), `"validator-10"` sorts before `"validator-2"` whenever unpadded IDs are used.
- **Enforced by:** `bft_fault_tolerance` (`crates/ordering_fast/src/lib.rs:338`), `bft_quorum_threshold` (`crates/ordering_fast/src/lib.rs:345`), `leader_for_view` (`crates/ordering_fast/src/lib.rs:355`), `ConsensusV2ValidatorSet::try_new` (`crates/ordering_fast/src/consensus_v2.rs:64`).
- **Verified by:** Rust tests `computes_supermajority_quorum_thresholds` and `canonicalizes_validator_set_and_rotates_leaders` (`crates/ordering_fast/src/lib.rs:2286, 2302`), `exhaustive_quorum_model_covers_n4_and_n6` (`crates/ordering_fast/src/consensus_v2/tests.rs:607`); Lean theorems `ConsensusV2.bft_quorum_intersection_honest` and `ConsensusV2.bft_quorum_eq_n_sub_f`.

#### C2. Domain separation and hardcoded ML-DSA-65 signatures
- **Rule:** Every Consensus v2 artifact binds a `ConsensusV2Domain` containing `(chain_id, genesis_hash, protocol_version, committee_epoch, committee_root)`. Signatures must declare `ML-DSA-65` with exact `1,952`-byte public keys and `3,309`-byte signatures under distinct FIPS 204 contexts:
  - Proposal: `postfiat-l1-v2/consensus-proposal/v2`
  - Prepare / Precommit vote: `postfiat-l1-v2/consensus-vote/v2`
  - Timeout vote: `postfiat-l1-v2/consensus-timeout-vote/v2`
  - Late attendance vote: `postfiat-l1-v2/block-attendance/v1`
  Foreign algorithm identifiers are refused. Block references bind `height`, `parent_block_id`, `batch_kind`, `batch_id`, `payload_hash`, `state_root`, optional `bridge_exit_root`, optional `pftl_uniswap_receipt_root`, optional `external_lane_export_root`, and optional `time_and_late_votes_root` across five versioned hash-domain tags.
- **Enforced by:** `CONSENSUS_V2_PROPOSAL_CONTEXT`..`CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT` (`crates/ordering_fast/src/consensus_v2.rs:19-21`), `consensus_v2_domain` (`:169`), `consensus_v2_block_ref_with_time_and_late_votes_root` (`:276`), `validate_signature_shape` (`:1280`), `verify_signature` (`:1304`); `BLOCK_ATTENDANCE_SIGNATURE_CONTEXT` (`crates/types/src/block_clock_types.rs:46`).
- **Verified by:** Rust tests `r7_legacy_signature_shape_refuses_a_foreign_algorithm_identifier`, `canonical_v2_artifacts_bind_domain_committee_round_block_phase_and_signer`, `consensus_v2_commit_must_bind_the_exact_bridge_exit_root`, `consensus_v2_signatures_bind_the_exact_pftl_uniswap_receipt_root` (`crates/ordering_fast/src/consensus_v2/tests.rs:39, 148, 182, 352`).

#### C3. Proposal validation and locked-block reproposal across view changes
- **Rule:** A proposal at `(h, v)` must be signed by `leader_for_view(committee, h, v)` and match `domain`. At `v == 0`, both `valid_qc` and `timeout_certificate_id` must be `None` and no Timeout Certificate may be supplied. At `v >= 1`, a verified `Precommit`-phase Timeout Certificate for `(h, v - 1)` is mandatory (rejecting `view == u64::MAX` overflow), `timeout_certificate_id` must match that certificate's ID, `proposal.valid_qc` must equal `tc.high_qc`, and whenever `valid_qc` is `Some(qc_ref)`, `qc_ref.phase` must be `Prepare`, `qc_ref` must resolve in the verified QC graph, and `proposal.block` must equal `qc_ref.block`.
- **Enforced by:** `verify_consensus_v2_proposal` (`crates/ordering_fast/src/consensus_v2.rs:486`), `consensus_v2_required_reproposal` (`crates/node/src/consensus_v2_finality.rs:106`).
- **Verified by:** Rust tests `consensus_v2_proposal_rejects_exhausted_timeout_view_without_overflow`, `consensus_v2_max_view_timeout_property_rejects_all_successor_proposals`, `failed_proposer_advances_and_commits_for_n4_and_n6_with_restart_safe_locks` (`crates/ordering_fast/src/consensus_v2/tests.rs:53, 100, 622`); Lean theorem `ConsensusV2.verifyProposal_validQc_spec`.

#### C4. Two-phase QCs and Precommit as the sole commit boundary
- **Rule:** Both `Prepare` and `Precommit` Quorum Certificates require at least `q` valid signatures from strictly sorted unique active committee members for the exact `(domain, round, phase, block)`. A `Prepare` QC locks the block and updates `high_qc` but never commits a block. Only a verified non-nil `Precommit` QC commits a block (`consensus_v2_commit_from_precommit_qc`). Full commit verification checks the proposal, matching non-nil `prepare_qc` and `precommit_qc` at the exact same `(height, view, block)`, optional `timeout_certificate` at `view >= 1`, and at most `n` `prior_qcs` (`commit.prior_qcs.len() <= n`), all of which must be `Prepare` QCs from earlier views at the same height.
- **Enforced by:** `certify_consensus_v2_votes` (`crates/ordering_fast/src/consensus_v2.rs:610`), `verify_consensus_v2_qc` (`:653`), `consensus_v2_commit_from_precommit_qc` (`:1051`), `verify_consensus_v2_commit` (`:1068`).
- **Verified by:** Rust tests `durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary`, `adversarial_delay_loss_duplication_reorder_partition_byzantine_and_restart_are_safe_n4_n6` (`crates/ordering_fast/src/consensus_v2/tests.rs:495, 731`), `four_nodes_require_prepare_and_precommit_qcs_for_exact_block` (`crates/node/src/consensus_v2_finality.rs:586`); Lean theorems `ConsensusV2.bft_commit_agreement`, `ConsensusV2.bft_verifyCommit_agreement`, `ConsensusV2.cross_view_no_conflicting_prepare_qc`.

#### C5. Durable safety state, cross-phase monotone round floor, and proposal locks
- **Rule:** Before releasing any Prepare, Precommit, or Timeout signature, a validator acquires an exclusive per-height file guard (`with_safety_guard`), checks its durable `ConsensusV2SafetyState`, and atomically writes and syncs the updated state first. Every phase enforces both a strict per-phase advance (`round > highest_<phase>_round`) and a shared cross-phase floor (`round >= max(highest_prepare_round, highest_precommit_round, highest_timeout_round)`). A validator locked on a Prepare QC refuses to Prepare a conflicting block unless the new proposal carries a strictly higher-ranked `valid_qc` (`qc_rank(valid_qc) > qc_rank(locked_qc)`). Legacy and v2 proposal voting also takes a durable slot lock (`reserve_block_proposal_vote_lock`) that rejects same-view equivocation while allowing a higher view after timeout once Consensus v2 is active.
- **Enforced by:** `authorize_consensus_v2_timeout_vote` (`crates/ordering_fast/src/consensus_v2.rs:881`), `authorize_consensus_v2_prepare_vote` (`:928`), `authorize_consensus_v2_precommit_vote` (`:995`), `require_consensus_v2_monotone_round` (`:1245`); `persist_consensus_v2_prepare_authorization_with` (`crates/node/src/consensus_v2_store.rs:218`), `persist_consensus_v2_precommit_authorization_with` (`:266`), `consensus_v2_timeout_vote_once` (`:723`), `with_safety_guard` (`:902`); `reserve_block_proposal_vote_lock` (`crates/node/src/vote_locks.rs:84`).
- **Verified by:** Rust tests `every_phase_rejects_a_round_below_any_persisted_phase`, `same_view_phase_progression_and_historical_verification_remain_valid`, `delayed_certificate_quorum_schedules_preserve_unique_commit_for_n4_and_n6` (`crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs:31, 116, 193`), `prepare_authorization_is_persisted_before_duplicate_or_conflicting_vote` (`crates/node/src/consensus_v2_store.rs:1003`), `delayed_precommit_is_rejected_after_preparing_a_newer_view` and `snapshot_restore_preserves_the_cross_phase_signing_floor` (`crates/node/src/consensus_v2_delayed_certificate_tests.rs:179, 241`), `activated_consensus_v2_lock_rejects_same_view_equivocation_but_allows_timeout_view` and `burn5_directory_sync_failure_blocks_new_and_retried_reservations` (`crates/node/src/vote_locks.rs:866, 1000`); Lean theorems `ConsensusV2.HonestStep.preserves`, `ConsensusV2.honest_prepare_unique`, `ConsensusV2.honest_precommit_unique`, `ConsensusV2.honest_timeout_unique`, `ConsensusV2.trace_monotone_le`.

#### C6. Timeout-QC selection: `Strict` (released devnet-2) vs `MergeSameBlock` (activation-gated)
- **Rule:** Every vote in a Timeout Certificate reports its signer's highest verified `Prepare` QC (or `None`). Every cited `qc_ref` must resolve in the QC graph and have `height == tc.round.height`, `view <= tc.round.view`, and `phase == Prepare`. Selecting `tc.high_qc` switches at `consensus_v2_timeout_qc_merge_activation_height` (`ConsensusV2TimeoutQcRule::at_height`):
  - **`Strict` (below activation height, live on `v0.5.0-devnet2`):** Pick the highest `(height, view, phase)` rank. If two votes cite distinct `certificate_id`s at that same highest rank — **even for the exact same block** — reject the Timeout Certificate. A faulty leader can trigger this by distributing two different signer-subset Prepare QCs for one block and going silent, deadlocking every timeout quorum at that height.
  - **`MergeSameBlock` (at or above activation height; PR #367, not deployed on devnet-2):** Pick the highest rank across all votes; if multiple distinct QCs tie at the highest rank and all certify the exact same `block`, select the lexicographically smallest `certificate_id` (order-independent); if two QCs at the highest rank certify **different** blocks, reject.
- **Enforced by:** `ConsensusV2TimeoutQcRule::at_height` (`crates/ordering_fast/src/consensus_v2.rs:1547`), `highest_timeout_qc` (`:1560`), `highest_timeout_qc_strict` (`:1572`), `highest_timeout_qc_merge_same_block` (`:1596`), `certify_consensus_v2_timeouts` (`:710`), `verify_consensus_v2_timeout_certificate` (`:804`); `live_consensus_v2_timeout_qc_merge_activation_height` (`crates/node/src/consensus_v2_store.rs:96`).
- **Verified by:** Rust tests `rule_switches_exactly_at_the_activation_height`, `strict_rule_equals_release_and_merge_rule_extends_it_on_random_vote_sets`, `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4`, `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n6`, `certificates_the_release_accepts_are_unchanged_by_activation` (`crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:163, 195, 296, 345, 478`), `timeout_certificate_merges_distinct_signer_subset_prepare_qcs_for_same_block` (`crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs:279`); Lean theorems `ConsensusV2.bug1_both_prepare_qcs_valid`, `ConsensusV2.bug1_every_quorum_deadlocks_highestTimeoutQc`, `ConsensusV2.bug1_fixed_succeeds_every_quorum`, `ConsensusV2.highestTimeoutQcFixed_perm`.

#### C7. Same-view timeout-then-precommit permission (issue #375)
- **Rule:** Because `require_consensus_v2_monotone_round` checks `round >= highest_timeout_round` (non-strict) and `authorize_consensus_v2_precommit_vote` requires only `round > highest_precommit_round`, a validator that timed out at `(h, v)` holding no QC is still allowed to cast a `Precommit` vote and lock on block `A` in that same `(h, v)`. If view `v` times out and view `v + 1` proposes a valid fresh block `B`, that validator refuses `B` because it is locked on `A`, costing one extra view before `A` reproposes and commits in `v + 2`. Safety is preserved.
- **Enforced by:** `authorize_consensus_v2_precommit_vote` (`crates/ordering_fast/src/consensus_v2.rs:995`), `require_consensus_v2_monotone_round` (`:1245`).
- **Verified by:** Rust test `timeout_then_same_view_precommit_costs_one_view_then_commits_n4` (`crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:533`); Lean theorems `ConsensusV2.bug2_timeout_then_precommit_same_view_allowed`, `ConsensusV2.bug2_timeout_then_precommit_stalls_next_view`.

#### C8. Pre-vote storage ambiguity guard and separate `validator-signer` process
- **Rule:** Before signing any proposal or consensus vote, the node runs `require_unambiguous_storage_for_vote` (`crates/node/src/storage_vote_guard.rs:15`) to block voting if transactional `redb` and legacy JSON storage disagree once `storage_commitment_activation_height` is active. Separately, the optional `validator-signer` daemon (`crates/node/src/validator_signer.rs`, `validator_signer_guard.rs`) enforces an independent durable double-sign guard over a Unix socket (`0o700` state directory, chain/genesis domain binding, cross-phase regression check, refillable round-advance rate allowance, poison-on-write-failure). `SignerGuard::reserve` records round marks for consensus votes/proposals/timeouts and lane locks for FastPay/FastSwap; transport auth, Task Node binding, and block-attendance messages take no consensus round slot (attendance messages are still checked for exact chain/genesis/validator format).
- **Enforced by:** `require_unambiguous_storage_for_vote` (`crates/node/src/storage_vote_guard.rs:15`, called in `crates/node/src/consensus_v2_finality.rs:46, 205, 257, 287`); `validator_signer_key_for_context` (`crates/node/src/validator_signer.rs:121`), `SignerGuard::reserve` (`crates/node/src/validator_signer_guard.rs:700`).
- **Verified by:** Rust tests `guard_persists_before_signing_and_refuses_conflict_after_restart`, `guard_refuses_a_vote_below_a_round_another_phase_signed`, `guard_poisoned_after_a_failed_durable_write_never_authorizes_a_signature`, `one_far_future_request_is_refused_and_the_allowance_refills`, `a_failed_disk_sync_refuses_and_signs_nothing` (`crates/node/src/validator_signer_guard/tests.rs:75, 206, 592, 716, 791`). Note: `require_unambiguous_storage_for_vote` is exercised inside block-work integration helpers (`crates/node/src/tests/block_ledger_work.rs:398, 429`), with no dedicated fault-injection unit test inside `storage_vote_guard.rs` itself.

#### C9. Validator loop pacemaker and heartbeat blocks (not deployed on devnet-2)
- **Rule:** On `main` since PR #374, `transport-validator-node` runs an autonomous `validator_loop` that shares mempool transactions, drives proposals, and changes view on its own exponential timer: `min(base * 2^min(view, 16), max)` with defaults `DEFAULT_VIEW_TIMEOUT_MS = 30_000` ms and `DEFAULT_MAX_VIEW_TIMEOUT_MS = 300_000` ms. Pending timeout-vote memory is bounded by `MAX_TIMEOUT_VIEWS_HELD = 64` views and `MAX_TIMEOUT_VIEW_LOOKAHEAD = 64` views above the current view. An idle chain never advances view unless genesis sets `heartbeat_block_activation_height`, in which case validators accept an empty transparent heartbeat block after `DEFAULT_HEARTBEAT_INTERVAL_MS = 300_000` ms (5 minutes) without a block and reject too-early heartbeats. Governance batches are **not** proposed by `validator_loop`.
- **Enforced by:** `DEFAULT_HEARTBEAT_INTERVAL_MS` (`crates/node/src/validator_loop.rs:43`), `DEFAULT_VIEW_TIMEOUT_MS` (`:46`), `DEFAULT_MAX_VIEW_TIMEOUT_MS` (`:47`), `MAX_TIMEOUT_VIEWS_HELD` (`:85`), `MAX_TIMEOUT_VIEW_LOOKAHEAD` (`:87`), `validator_loop_view_timeout_ms` (`:176`).
- **Verified by:** Rust tests `validator_loop_skips_a_dead_proposer_on_its_own_timers`, `idle_chain_without_heartbeat_activation_never_changes_round`, `round_deadlines_scale_with_view_and_batch_limits_shrink_with_failures`, `voter_rejects_too_early_heartbeat_prepare_vote_and_allows_after_interval`, `dos_hardening_unverified_cert_fair_queue_vote_eviction_and_artifact_pruning` (`crates/node/src/validator_loop_tests.rs:869, 1177, 1762, 1930, 2241`).

#### C10. Block clock and late attendance votes (genesis-only, not active on devnet-2)
- **Rule:** Activated only by genesis field `block_clock_activation_height` (must be `>= consensus_v2_activation_height`; unset on `postfiat-wan-devnet-2`). When active:
  - Every block carries `block_time_ms` (`1 <= block_time_ms < u64::MAX`, strictly greater than parent's `block_time_ms`). Voters reject proposals with `block_time_ms > local_now + 10_000` ms (`BLOCK_TIME_MAX_FUTURE_DRIFT_MS`); replay ignores current wall clock. Operators see a warning when local time lags the chain tip by `>= 5_000` ms (`CLOCK_BEHIND_WARNING_MS`).
  - A validator whose finality vote did not land in a block at `voted_height` may submit a `LateBlockVote` signed under `postfiat-l1-v2/block-attendance/v1` against that historical block's committee key. A carrier block at height `h > voted_height` may include it if `1 <= h - voted_height <= 64` (`LATE_VOTE_MAX_SPAN_BLOCKS`), it was not already carried in an earlier block, and **either** `h - voted_height <= f + 1` (`late_vote_carrier_blocks`) **or** `carrier_time_ms - voted_time_ms <= late_vote_window_ms` (default `30_000` ms, max `600_000` ms). Each block carries at most `max(n - q, 1) * 64` late votes (`max_late_votes_per_block`), sorted strictly by `(voted_height, validator_id)`.
  - `block_time_ms` and `late_votes` are committed in `time_and_late_votes_root`. Late votes record attendance evidence only and **never** alter block finality or quorum rules.
- **Enforced by:** `BLOCK_TIME_MAX_FUTURE_DRIFT_MS`..`BLOCK_ATTENDANCE_SIGNATURE_CONTEXT` (`crates/types/src/block_clock_types.rs:31-46`), `late_vote_carrier_blocks` (`:91`), `max_late_votes_per_block` (`:128`), `block_time_and_late_votes_root` (`:136`); `CLOCK_BEHIND_WARNING_MS` (`crates/node/src/block_clock.rs:49`), `validate_block_clock_rules` (`:348`), `validate_proposal_block_clock` (`:482`), `validate_certified_block_clock` (`:551`), `validate_replayed_block_clock` (`:594`).
- **Verified by:** Rust tests `a_block_time_must_follow_its_parent_and_not_run_ahead_of_the_voter`, `the_block_clock_needs_consensus_v2_and_follows_its_activation_height`, `a_late_vote_counts_in_the_f_plus_one_next_blocks_or_within_the_time_window`, `no_late_vote_is_carried_more_than_64_blocks_after_its_block`, `a_late_vote_is_carried_once_and_only_when_it_is_real`, `the_cap_scales_with_the_validators_outside_a_quorum`, `a_rotation_or_removal_after_a_block_costs_nobody_its_late_vote`, `the_vote_root_binds_the_time_and_every_late_vote`, `the_clock_warning_starts_five_seconds_behind_the_chain` (`crates/node/src/block_clock_tests.rs:178, 211, 246, 287, 325, 415, 488, 570, 611`), `heartbeat_blocks_compose_with_block_clock_pre_and_post_activation_and_reject_tampered_clock` (`crates/node/src/validator_loop_tests.rs:2519`).

#### C11. Committee epoch and validator-update activation boundary
- **Rule:** A validator registry update recorded with `activation_height = H` is committed inside block `H` by the **old** committee. During block `H`'s commit, `live_validator_registry_after_due_updates` writes the updated `validator_registry.json`, while `governance.active_validators` updates on block `H + 1` via `activate_due_validator_registry_updates_from` (`update.activation_height < block_height`). The **replacement** committee certifies blocks starting at `H + 1`. In Consensus v2, `committee_epoch` is **1-based**: `1 + count(update.activation_height < block_height)`. (Governance authorizations use a **0-based** epoch for the same count; see Finding F9.)
- **Enforced by:** `live_consensus_v2_context` (`crates/node/src/consensus_v2_store.rs:28`, epoch at `:58-65`), `validator_set_state_for_block` (`crates/node/src/block_replay_wallet.rs:1737`), `live_validator_registry_after_due_updates` (`:1675`), `activate_due_validator_registry_updates_from` (`:1870`), `activate_validator_registry_updates_for_height` (`:1484`).
- **Verified by:** Rust tests `consensus_v2_genesis_and_topology_share_exact_activation_domain` (`crates/node/src/consensus_v2_store.rs:966`), `validator_registry_for_committed_block_skips_unreflected_future_and_checkpoint_updates` (`crates/node/src/tests/governance_bft_quorum.rs:1342`), `superseded_registry_rotation_history_continues_to_next_certified_height` (`crates/node/src/tests/validator_registry_continuation_tests.rs:141`).

#### C12. Local QC-graph lookup and triple-carried JSON votes (`CompactVoteSet` unwired)
- **Rule:** On `main`, `verify_consensus_v2_commit_for_block` loads referenced prior QCs from the node's local disk store via `read_consensus_v2_qc_graph_for_proposal` before invoking `verify_consensus_v2_commit`. Because verification consults local disk QCs in addition to `commit.prior_qcs`, a warm node holding extra local QC files can accept a commit bundle that a fresh history-free syncing node rejects. Each committed Consensus v2 block still stores three full hex-encoded JSON vote sets (`BlockHeader.certificate`, `consensus_v2_commit.prepare_qc`, and `consensus_v2_commit.precommit_qc`), repeating the public key and shared fields on every vote. `CompactVoteSet` (`crates/types/src/compact_vote.rs`) implements the `54 + k * (5 + sig_len)` binary vote-set encoder/decoder only; **no validator writes, transmits, or verifies `CompactVoteSet` yet** (not built).
- **Enforced by:** `verify_consensus_v2_commit_for_block` (`crates/node/src/consensus_v2_finality.rs:389`), `read_consensus_v2_qc_graph_for_proposal` (`crates/node/src/consensus_v2_store.rs:615`); `compact_vote_set_len` (`crates/types/src/compact_vote.rs:83`, codec only — wiring **not built**).
- **Verified by:** Rust tests `targeted_qc_graph_loader_ignores_thousands_of_unrelated_history_files`, `targeted_qc_graph_loader_fails_closed_on_tampered_swapped_corrupt_and_invalid_qcs`, `a_timeout_certificate_carries_each_distinct_qc_its_votes_name` (`crates/node/src/consensus_v2_store.rs:1385, 1458, 1540`). Compact-vote consensus wiring: **not built / no consensus test**.

### Part 1 Rule-to-Evidence Summary

| Rule | Enforcing code (`ed1ec35fb`) | Rust test evidence | Lean theorem (`formal/lean/consensus-v2`) |
|---|---|---|---|
| C1 | `ordering_fast/src/lib.rs:338, 345, 355`; `consensus_v2.rs:64` | `computes_supermajority_quorum_thresholds`; `canonicalizes_validator_set_and_rotates_leaders` | `ConsensusV2.bft_quorum_intersection_honest` |
| C2 | `ordering_fast/src/consensus_v2.rs:19-21, 169, 276, 1280, 1304` | `r7_legacy_signature_shape_refuses_a_foreign_algorithm_identifier`; `canonical_v2_artifacts_bind_domain_committee_round_block_phase_and_signer` | Not modeled (signatures abstracted) |
| C3 | `ordering_fast/src/consensus_v2.rs:486`; `consensus_v2_finality.rs:106` | `consensus_v2_proposal_rejects_exhausted_timeout_view_without_overflow`; `failed_proposer_advances_and_commits_for_n4_and_n6_with_restart_safe_locks` | `ConsensusV2.verifyProposal_validQc_spec` |
| C4 | `ordering_fast/src/consensus_v2.rs:610, 653, 1051, 1068` | `durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary`; `four_nodes_require_prepare_and_precommit_qcs_for_exact_block` | `ConsensusV2.bft_commit_agreement`; `ConsensusV2.cross_view_no_conflicting_prepare_qc` |
| C5 | `consensus_v2.rs:881, 928, 995, 1245`; `consensus_v2_store.rs:218, 266, 723, 902`; `vote_locks.rs:84` | `every_phase_rejects_a_round_below_any_persisted_phase`; `prepare_authorization_is_persisted_before_duplicate_or_conflicting_vote`; `delayed_precommit_is_rejected_after_preparing_a_newer_view` | `ConsensusV2.HonestStep.preserves`; `ConsensusV2.honest_prepare_unique`; `ConsensusV2.honest_precommit_unique` |
| C6 | `consensus_v2.rs:1547, 1560, 1572, 1596`; `consensus_v2_store.rs:96` | `rule_switches_exactly_at_the_activation_height`; `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4` | `ConsensusV2.bug1_every_quorum_deadlocks_highestTimeoutQc`; `ConsensusV2.bug1_fixed_succeeds_every_quorum` |
| C7 | `consensus_v2.rs:995, 1245` | `timeout_then_same_view_precommit_costs_one_view_then_commits_n4` | `ConsensusV2.bug2_timeout_then_precommit_same_view_allowed`; `ConsensusV2.bug2_timeout_then_precommit_stalls_next_view` |
| C8 | `storage_vote_guard.rs:15`; `validator_signer.rs:121`; `validator_signer_guard.rs:700` | `guard_persists_before_signing_and_refuses_conflict_after_restart`; `guard_refuses_a_vote_below_a_round_another_phase_signed` (no dedicated unit fault test in `storage_vote_guard.rs`) | Not modeled |
| C9 | `validator_loop.rs:43-47, 85-87, 176` | `validator_loop_skips_a_dead_proposer_on_its_own_timers`; `voter_rejects_too_early_heartbeat_prepare_vote_and_allows_after_interval` | Not modeled |
| C10 | `block_clock_types.rs:31-46, 91, 128, 136`; `block_clock.rs:49, 348, 482, 551, 594` | `a_block_time_must_follow_its_parent_and_not_run_ahead_of_the_voter`; `a_late_vote_counts_in_the_f_plus_one_next_blocks_or_within_the_time_window` | Not modeled |
| C11 | `consensus_v2_store.rs:28`; `block_replay_wallet.rs:1484, 1675, 1737, 1870` | `superseded_registry_rotation_history_continues_to_next_certified_height`; `validator_registry_for_committed_block_skips_unreflected_future_and_checkpoint_updates` | Not modeled |
| C12 | `consensus_v2_finality.rs:389`; `consensus_v2_store.rs:615`; `compact_vote.rs:83` | `targeted_qc_graph_loader_fails_closed_on_tampered_swapped_corrupt_and_invalid_qcs`; compact-vote wiring **not built** | Not modeled |

### Part 1 Worked Examples (computed from the code)

#### Example 1.1 — Quorum, honest overlap, lexicographic leader rotation, and late-vote bounds
Computed directly from `bft_fault_tolerance`, `bft_quorum_threshold`, `leader_for_view`, `late_vote_carrier_blocks`, and `max_late_votes_per_block` over unpadded IDs `validator-0..validator-(n-1)` sorted lexicographically by UTF-8 (`ConsensusV2ValidatorSet::try_new`, C1):

| Committee `n` | Fault bound `f` | Quorum `q` | Min quorum overlap `2q - n` | Min honest overlap `2q - n - f` | Late-vote carrier blocks `f + 1` | Max late votes / block `max(n - q, 1) * 64` | Leader at `(h=924, v=0)` (index) | Leader at `(h=924, v=1)` (index) |
|---:|---:|---:|---:|---:|---:|---:|---|---|
| 4 | 1 | 3 | 2 | 1 | 2 | 64 | `validator-0` (0) | `validator-1` (1) |
| 6 | 1 | 5 | 4 | 3 | 2 | 64 | `validator-0` (0) | `validator-1` (1) |
| 7 | 2 | 5 | 3 | 1 | 3 | 128 | `validator-0` (0) | `validator-1` (1) |
| 10 | 3 | 7 | 4 | 1 | 4 | 192 | `validator-4` (4) | `validator-5` (5) |
| 12 | 3 | 9 | 6 | 3 | 4 | 192 | `validator-0` (0) | `validator-1` (1) |
| 16 | 5 | 11 | 6 | 1 | 6 | 320 | `validator-6` (12) | `validator-7` (13) |
| 25 | 8 | 17 | 9 | 1 | 9 | 512 | `validator-9` (24) | `validator-0` (0) |
| 35 | 11 | 24 | 13 | 2 | 12 | 704 | `validator-21` (14) | `validator-22` (15) |

*Note on lexicographic sort:* For `n >= 11` with unpadded IDs, `"validator-10"` sorts immediately after `"validator-1"` and before `"validator-2"`, so index `12` at `n = 16` is `validator-6`, index `24` at `n = 25` is `validator-9`, and index `14` at `n = 35` is `validator-21`. On live `postfiat-wan-devnet-2` (`n = 6`, `q = 5`), `((924 % 6) + (0 % 6)) % 6 = 0` gives `validator-0`, matching `benchmarks/cobalt-adversarial-verification/e5/finality-history.json`, where `validator-0` proposed block `924` at view `0`.

#### Example 1.2 — `Strict` timeout-QC deadlock vs `MergeSameBlock` (`n = 4`) and issue #375 stall
- **Deadlock under `Strict` (`v0.5.0-devnet2`):** With `n = 4, q = 3` at `(h=1, v=0)`, the C1 leader is index `((1 % 4) + (0 % 4)) % 4 = 1` (`validator-1`). Suppose faulty leader `validator-1` proposes block `42` and collects Prepare votes from all four validators, then constructs two valid Prepare QCs for the exact same block `42` — `QC_1` signed by `{0, 1, 2}` and `QC_2` signed by `{0, 1, 3}` (different `certificate_id`s, identical rank `(1, 0, Prepare)`) — delivers `QC_1` to `{0, 2}`, delivers `QC_2` to `{3}`, and stops. When view `0` times out, every 3-of-4 timeout quorum includes at least one validator reporting `QC_1` and one reporting `QC_2`. `highest_timeout_qc_strict` rejects every quorum, freezing height `1`. Under `MergeSameBlock`, both QCs certify block `42`, so `highest_timeout_qc_merge_same_block` deterministically picks `min(QC_1.certificate_id, QC_2.certificate_id)` and view `1` (leader `validator-2`) succeeds.
- **Same-view timeout-then-precommit (issue #375):** With `n = 4, q = 3` at `(h=1, v=0)`, `validator-3` times out holding `high_qc = None`, then receives a Prepare QC for block `A` at `(1, 0)` and signs Precommit for `A` (locking on `A`). View `0` forms a Timeout Certificate with `high_qc = None`, so view `1`'s leader (`validator-2`, which holds no lock) validly proposes fresh block `B`. `validator-3` refuses `B` because it is locked on `A`; with one validator (`validator-0`) offline, view `1` cannot reach `q = 3` and times out with `validator-3` now reporting its `(1, 0)` Prepare QC for `A`, and view `2` (leader `validator-3`) reproposes and commits `A`.

#### Example 1.3 — Pacemaker backoff and real vs compact vote sizes
- **Pacemaker timer (`validator_loop_view_timeout_ms`, defaults `base = 30,000 ms`, `max = 300,000 ms`):**
  - `view 0`: `30,000 ms` (30 s) -> `view 1`: `60,000 ms` (60 s) -> `view 2`: `120,000 ms` (120 s) -> `view 3`: `240,000 ms` (240 s) -> `view 4+`: `300,000 ms` (300 s cap).
- **Live block 924 vs unwired `CompactVoteSet` (`54 + k * (5 + sig_len)` per set; 2 QCs at `k = q` + 1 proposal at `k = 1`):**
  - Real `benchmarks/cobalt-adversarial-verification/e5/h924-block-certificate.json` (`n = 6`, all 6 votes in legacy `certificate`, `prepare_qc`, and `precommit_qc`, JSON hex ML-DSA-65): **`205,323` B (`200.5` KiB)**, plus `h924-block-proposal.json`: **`11,844` B (`11.6` KiB)**.
  - Unwired `CompactVoteSet` (2 QCs at `k = q` + 1 proposal signature; binary KiB = `bytes / 1,024`, MiB = `bytes / 1,048,576`):
    - `n = 6, q = 5`: `36,616` B (`35.8` KiB) `ML-DSA-65` | `51,114` B (`49.9` KiB) `ML-DSA-87` | `327,929` B (`320.2` KiB) `SLH-DSA-SHA2-256s`.
    - `n = 16, q = 11`: `76,384` B (`74.6` KiB) `ML-DSA-65` | `106,698` B (`104.2` KiB) `ML-DSA-87` | `685,493` B (`669.4` KiB) `SLH-DSA-SHA2-256s`.
    - `n = 25, q = 17`: `116,152` B (`113.4` KiB) `ML-DSA-65` | `162,282` B (`158.5` KiB) `ML-DSA-87` | `1,043,057` B (`1,018.6` KiB / `0.99` MiB) `SLH-DSA-SHA2-256s`.

---

## 3. Part 2 — Cobalt and on-chain governance

Cobalt in this repository is **not** a block-finality protocol. Consensus v2 owns block ordering and finality at every height. Cobalt is an optional ratification mode (`authority_mode = 1`) for **validator registry updates only** (`admit`, `remove`, `suspend`, `reactivate`, `rotate_key`). Every other governance action remains on Foundation-mode signed governance authorizations even while Cobalt is active.

### Governance state: what is on-chain vs advisory-only

| Store / file | Where it lives | Consensus-enforced? | What it holds |
|---|---|---|---|
| `GovernanceState` | Committed ledger state (`redb` / `governance.json`) | **Yes** | `authority_mode` (`0` Foundation or `1` Cobalt), `active_validators`, `active_validator_count`, `amendments`, `validator_registry_updates`, `cobalt_authority_transitions`, `cobalt_trust_graph_root`, `cobalt_lock_hash`, activation heights, pause flags, bridge/FastPay/FastSwap parameters |
| `validator_registry.json` | Node data directory (updated atomically on commit) | **Yes** | Sorted active `ValidatorRegistryRecord` entries (`node_id`, `algorithm_id = "ML-DSA-65"`, `public_key_hex`, `active`); root committed in every `ValidatorRegistryUpdateRecord` and `ConsensusV2Domain.committee_root` |
| `CobaltShadowService` (`state.json`, `protocol-history.jsonl`, `signer-private.json`) | Separate sidecar directory (`postfiat-cobalt-shadow`) | **No** (`live_authority = false`, `controls_block_consensus = false`) | Advisory peer messages, local protocol transcripts, parent-linked shadow history, commit-reveal beacon drafts; never writes node consensus state |

### How a governance decision becomes a rule validators enforce

Governance batches do **not** flow through the public RPC mempool or `validator_loop`. Local direct mutation (`apply_amendment`, `crates/node/src/governance.rs:332`) is disabled and always returns an error. Every on-chain governance change follows one ordered path:

1. **Off-chain draft and signing:** An operator builds a `GovernanceActionBatch` containing one or more amendments, a `CobaltGovernanceAuthorityTransitionV1`, or a `ValidatorRegistryUpdateRecord` (in Cobalt mode, assembled with a `CobaltValidatorUpdateDecisionCertificateV1` produced off-chain from validator key files). Because `validator-signer` refuses governance and Cobalt signing contexts, signers sign from key files via CLI commands (`sign_governance_amendment_authorization`, `sign_validator_registry_update_authorization`, `cobalt_handoff_rehearsal`).
2. **Consensus v2 ordering:** Validators certify the batch as a `batch_kind = "governance"` block through the validator transport path (`apply_governance_batch` / `apply_governance_batch_with_replay`, `crates/node/src/governance.rs:2775`).
3. **Admission and replay verification:** Before executing, both live commit and historical block replay (`crates/node/src/block_replay_wallet.rs:3565`) run `verify_signed_governance_batch` (`crates/node/src/consensus_artifacts.rs:3667`), which dispatches authority-mode checks (`verify_governance_authority_batch`, `crates/node/src/cobalt_handoff.rs:125`) and per-action signature/quorum verification.
4. **Execution and scheduled activation:** `execute_governance_batch_with_replay` (`crates/node/src/execution_actions.rs:1335`) mutates `GovernanceState`. Authority transitions take effect at their exact block height (`activation_height == proposal_slot`). Validator registry updates persist into `validator_registry.json` when their `activation_height` commits (`live_validator_registry_after_due_updates`, `block_replay_wallet.rs:1675`) and become the active consensus signing committee starting at `activation_height + 1`.

### Numbered rules (Part 2)

#### G1. Exclusive authority modes and Cobalt's narrow validator-trust-only scope
- **Rule:** `GovernanceState.authority_mode` is either `0` (`GOVERNANCE_AUTHORITY_MODE_FOUNDATION`, default at genesis) or `1` (`GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED`). The two modes cannot be mixed in one batch. In mode `1`, **only** `validator_registry_updates` authenticate via Cobalt (`authority_scope = "validator_trust_evolution_v1"`). Plain amendments (all 37 kinds), parameterized bridge/egress/lane/Solana/PQ rules, FastSwap/FastPay bootstraps, and storage commitments **continue to authenticate via Foundation `SignedGovernanceAuthorizationV2`** even while `authority_mode == 1`. Label-only `authority_mode` amendments are refused.
- **Enforced by:** `GOVERNANCE_AUTHORITY_MODE_FOUNDATION`, `GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED` (`crates/types/src/shielded_bridge_governance.rs:256-257`); `verify_governance_authority_batch` (`crates/node/src/cobalt_handoff.rs:125`), `verify_cobalt_scoped_governance_batch` (`:207`).
- **Verified by:** Rust tests `authority_modes_are_exclusive_and_cobalt_scope_is_validator_trust_only` (`crates/node/src/cobalt_handoff.rs:1874`), `governance_bft_kind_list_matches_the_cobalt_whitelist` (`crates/node/src/tests/governance_bft_quorum.rs:211`).

#### G2. Authority handoff and forward-only rollback (`CobaltGovernanceAuthorityTransitionV1`)
- **Rule:** Switching between mode `0` and mode `1` (`activate_cobalt` or `rollback_to_foundation`) requires a standalone governance batch carrying exactly one `CobaltGovernanceAuthorityTransitionV1` (no other actions in the batch), committed at its exact `activation_height == proposal_slot`. It binds `(chain_id, genesis_hash, from_authority_mode, to_authority_mode, old_registry_root, cobalt_registry_root, trust_graph_root, cobalt_lock_hash, previous_transition_id, amendment_sequence, activation_height, cobalt_protocol_version, authority_scope)`. It must advance `amendment_sequence` strictly forward, chain `previous_transition_id` to the prior transition (if any), match the live registry root, and carry `>= floor(2n/3) + 1` distinct ML-DSA-65 approvals from the **current** active registry under `postfiat-l1-v2/cobalt-authority-transition/v1`.
- **Enforced by:** `verify_cobalt_authority_transition` (`crates/node/src/cobalt_handoff.rs:224`), `verify_cobalt_authority_transition_binding` (`:384`), `apply_cobalt_authority_transition` (`:767`).
- **Verified by:** Rust tests `handoff_requires_distinct_mldsa65_quorum_approvals`, `transition_replay_and_non_forward_rollback_are_rejected`, `handoff_uses_the_consensus_ordered_governance_batch_and_committed_state_path`, `production_operator_lifecycle_emits_an_applicable_cobalt_handoff_batch` (`crates/node/src/cobalt_handoff.rs:1827, 2062, 2286, 2344`).

#### G3. Foundation-mode quorum rules: pre-gate exposure vs `governance_bft_quorum_v1`
- **Rule:** Foundation-mode actions authenticate via `SignedGovernanceAuthorizationV2` (`postfiat-l1-v2/governance-authorization/v2`, ML-DSA-65, binding `chain_id`, `genesis_hash`, `protocol_version`, 0-based `committee_epoch`, `registry_root`, `proposal_slot`, `action_id`, and `signer`).
  - **Below `governance_bft_quorum_v1_activation_height` (live on `v0.5.0-devnet2`):** Except for a few special kinds (external-lane, PQ exit freeze, Solana exit, FastPay committee rules v1), `verify_signed_governance_batch` checks only the `quorum` declared inside the amendment or registry update rather than `floor(2n/3) + 1`, and accepts unsigned `governance_agent_dry_runs`. One active validator can declare `quorum = 1` and sign a plain amendment or Foundation-mode validator key rotation.
  - **At or above `governance_bft_quorum_v1_activation_height` (PR #386, merged on `main`, not on devnet-2):** Every plain amendment, Foundation-mode validator registry update, and bootstrap requires `>= max(declared_quorum, floor(2n/3) + 1)` distinct active-registry signatures, and unsigned `governance_agent_dry_runs` are refused.
- **Enforced by:** `governance_bft_quorum_v1_active` (`crates/types/src/core_chain.rs:437`); `verify_signed_governance_authorization_set` (`crates/node/src/consensus_artifacts.rs:3364`), `verify_signed_governance_batch` (`:3667`).
- **Verified by:** Rust tests `governance_bft_every_plain_kind_needs_the_bft_quorum`, `governance_bft_one_validator_cannot_schedule_or_pull_activation_heights`, `governance_bft_one_validator_cannot_rotate_another_validators_key`, `governance_bft_refuses_unsigned_dry_run_records`, `governance_bft_init_from_genesis_file_enforces_gate_at_block_one` (`crates/node/src/tests/governance_bft_quorum.rs:230, 337, 424, 557, 891`).

#### G4. Single pending validator registry update guard (post-gate)
- **Rule:** Once `governance_bft_quorum_v1_activation_height` is active, at most **one** validator registry update may be in a governance batch, and no new registry update may be recorded while an earlier recorded update has not yet activated (`activation_height >= block_height`). The new update's `previous_registry_root` must match the live registry root and its `activation_height` must lie within the allowed horizon. Below the gate, multiple pending updates are accepted.
- **Enforced by:** `verify_one_pending_validator_registry_update` (`crates/node/src/consensus_artifacts.rs:3630`), `gated_registry_update_refusal` (`crates/node/src/execution_actions.rs:2329`), `pending_validator_registry_update` (`:2363`).
- **Verified by:** Rust tests `governance_bft_refuses_a_second_registry_update_while_one_is_pending`, `governance_bft_refuses_two_registry_updates_in_one_batch`, `registry_update_pending_rule_is_inactive_below_the_gate`, `governance_bft_refuses_a_registry_update_whose_root_does_not_follow`, `governance_bft_refuses_a_registry_update_beyond_the_horizon` (`crates/node/src/tests/governance_bft_quorum.rs:1594, 1660, 1707, 1730, 1783`).

#### G5. Cobalt-mode validator registry update verification and size bounds
- **Rule:** When `authority_mode == 1`, a governance batch carrying a `validator_registry_update` must contain **exactly one** update, must carry zero `signed_authorizations`, and must commit at exact `activation_height == proposal_slot`. Verification checks:
  1. `previous_registry_root`, `previous_trust_graph_root`, and `cobalt_lock_hash` match the current committed state;
  2. `cobalt_decision_certificate` fits within `MAX_COBALT_AUTHORITY_CERTIFICATE_BYTES = 1,048,576` bytes (`1.00` MiB) on wire and `MAX_COBALT_DECOMPRESSED_VALUE_BYTES = 16,777,216` bytes (`16.00` MiB) decompressed (raw-deflate + base64);
  3. All RBC (`Propose`, `Echo`, `Ready`, `Accept`), ABBA (`Init`, `Aux`, `Conf`, `Finish(true)`), and DABC (`FullKnowledgeCheck`) signatures verify under ML-DSA-65 against the current active committee with the **exact same sorted signer set** across all stages and strong support under the embedded `TrustGraph`;
  4. `cobalt_authorizations` carry matching distinct ML-DSA-65 signatures from that committee under `postfiat-l1-v2/cobalt-validator-trust/v1` meeting quorum.
- **Enforced by:** `verify_cobalt_validator_trust_update` (`crates/node/src/cobalt_handoff.rs:439`), `MAX_COBALT_AUTHORITY_CERTIFICATE_BYTES` (`crates/node/src/cobalt_authority_certificate.rs:37`), `MAX_COBALT_DECOMPRESSED_VALUE_BYTES` (`:38`), `verify_cobalt_validator_update_decision_certificate` (`:485`).
- **Verified by:** Rust tests `cobalt_authority_rejects_quorum_only_and_tampered_protocol_decisions`, `cobalt_update_replay_parent_is_rejected_after_first_apply`, `cobalt_validator_update_fits_and_verifies_through_the_live_governance_batch_path`, `twenty_validator_post_quantum_decision_certificate_fits_consensus_batch`, `burn5_cobalt_authority_rejects_replayed_full_knowledge_checkpoint`, `burn5_cobalt_authority_bounds_shared_check_expansion` (`crates/node/src/cobalt_handoff.rs:1462, 1515, 1971, 2129, 2158, 2198`).

#### G6. Trust-graph safety math exists in `crates/consensus_cobalt` but is NOT called by live admission
- **Rule (library):** `crates/consensus_cobalt` defines non-uniform `TrustView`s composed of `EssentialSubset`s `(n_S, q_S, t_S)` enforcing the Cobalt paper's strict inequalities `t_S < 2 * q_S - n_S` and `2 * t_S < q_S`, strong support (`>= q_S` in every essential subset), weak support (`>= t_S + 1` in every essential subset), pairwise linkage analysis (`analyze_trust_graph`), safety-cover extraction (`extract_cobalt_safety_cover`), and transition safety-witness checking (`verify_cobalt_safety_witness`).
- **Live gap:** Neither `verify_cobalt_validator_trust_update` (`cobalt_handoff.rs:439`) nor `validate_validator_registry_update_trust_graph_binding` (`crates/consensus_cobalt/src/internal_validation.rs:2158`) ever inspects the **new** `TrustGraph` object or calls `verify_cobalt_safety_witness`, `extract_cobalt_safety_cover`, or `analyze_trust_graph`. `new_trust_graph_root` is checked only as a valid 96-hex digest distinct from `previous_trust_graph_root` and matching `trust_graph_transition_id`. Likewise, `verify_cobalt_authority_transition_binding` (`cobalt_handoff.rs:384`) checks `cobalt_lock_hash` and `trust_graph_root` only for 96-hex format.
- **Enforced by (library only):** `validate_essential_subset` (`crates/consensus_cobalt/src/trust_graph_governance.rs:738`), `has_strong_support` (`:894`), `has_weak_support` (`:907`), `analyze_trust_graph` (`:920`), `verify_cobalt_safety_witness` (`:314`), `extract_cobalt_safety_cover` (`crates/consensus_cobalt/src/cobalt_cover_extractor.rs:3`). Live wiring: **not built**.
- **Verified by (library tests only):** Rust tests `validates_essential_subset_math_from_cobalt_paper`, `evaluates_strong_and_weak_support_against_local_view`, `cobalt_safety_witness_accepts_bounded_single_rotation`, `cobalt_safety_witness_rejects_rotation_without_honest_quorum_overlap`, `cobalt_cover_extractor_derives_complete_cover_and_hash` (`crates/consensus_cobalt/src/tests.rs:236, 263, 417, 1129, 1183`). Live node admission test for new-graph safety witness: **no test / not built**.

#### G7. Live Cobalt transcript is single-shot synchronous; live ABBA common coin fails closed
- **Rule:** When generating a live Cobalt contribution, `create_protocol_contribution_at_activation_height` (`crates/node/src/cobalt_shadow.rs:1432`) takes one `RbcPropose` and synchronously signs all eight stage messages (`RbcEcho`, `RbcReady`, `RbcAccept`, `AbbaInit(true)`, `AbbaAux(true)`, `AbbaConf(true)`, `AbbaFinish(true)`, and `DabcFullKnowledgeCheck`) in one pass. In `crates/consensus_cobalt/src/rbc_abba_mvba.rs:1702`, `abba_common_coin` explicitly returns `Err` when `CobaltRuntimeMode::Live` is selected for both `DeterministicTest` and `SignedBeacon`. The shadow sidecar implements ML-DSA-65 commit-reveal beacon messages (`create_beacon_commitment`, `create_beacon_reveal`, `cobalt_shadow.rs:2313, 2353`), but they are not wired into `abba_common_coin` or live certificate verification.
- **Enforced by:** `create_protocol_contribution_at_activation_height` (`crates/node/src/cobalt_shadow.rs:1432`), `abba_common_coin` (`crates/consensus_cobalt/src/rbc_abba_mvba.rs:1702`), `CobaltRuntimeMode` (`crates/consensus_cobalt/src/core_types.rs:788`).
- **Verified by:** Rust test `signed_protocol_transcript_converges_and_replays_after_restart` (`crates/node/src/cobalt_shadow_tests.rs:982`). Live asynchronous ABBA coin fallback: **not built**.

#### G8. Registry updates, missing proof of possession, and legacy `validator_set` count shortcut
- **Rule:** `apply_validator_registry_update_to_registry` applies `admit`, `remove`, `suspend`, `reactivate`, and `rotate_key` mutations to `validator_registry.json`, verifies `previous_registry_root` and `new_registry_root`, and checks unique sorted `node_id`s and valid `1,952`-byte ML-DSA-65 public keys. It does **not** require any proof-of-possession signature from an admitted or rotated validator's new key. Separately, plain amendment `GOVERNANCE_KIND_VALIDATOR_SET` (`"validator_set"`) remains active in `GovernanceState`: applying it sets `active_validator_count = n` and clears `active_validators`, falling back to synthetic numbered IDs `validator-0..validator-(n-1)`.
- **Enforced by:** `validate_validator_registry` (`crates/node/src/storage_commit.rs:443`), `validator_registry_root` (`:555`), `apply_validator_registry_update_to_registry` (`:713`), `validate_validator_registry_entry` (`crates/consensus_cobalt/src/internal_validation.rs:2243`); `GOVERNANCE_KIND_VALIDATOR_SET` (`crates/types/src/shielded_bridge_governance.rs:7, 1604`).
- **Verified by:** Rust tests `certifies_validator_registry_update_and_rejects_tampering` and `validates_registry_update_lifecycle_shapes` (`crates/consensus_cobalt/src/tests.rs:3683, 4644`). Proof of possession on new validator keys: **not built / no test**.

#### G9. Historical replay verifies governance batches and handles superseded rotations
- **Rule:** During full chain verification (`block_replay_wallet.rs:3565`), archived `batch_kind = "governance"` blocks run `verify_signed_governance_batch` whenever committee authorization, v2 signatures, Solana exit, PQ registry, FastPay committee rules v1, or `governance_bft_quorum_v1` apply, then execute `execute_governance_batch_with_replay`. `activate_validator_registry_updates_for_height` (`:1484`) applies updates strictly older than the replayed block height (`activation_height < block.header.height`) and rewinds superseded drill rotations when the next committed root anchors an earlier registry state.
- **Enforced by:** `block_replay_wallet.rs:3565`, `activate_validator_registry_updates_for_height` (`crates/node/src/block_replay_wallet.rs:1484`), `execute_governance_batch_with_replay` (`crates/node/src/execution_actions.rs:1335`).
- **Verified by:** Rust tests `live_registry_activation_treats_superseded_rotations_as_applied_history`, `live_registry_activation_fails_closed_on_wrong_root_reordered_or_missing_history`, `superseded_unapplied_rotation_history_replays_for_checkpoint_export`, `recorded_offchain_rollback_history_replays_for_checkpoint_export` (`crates/node/src/tests/validator_registry_continuation_tests.rs:478, 521, 685, 947`).

#### G10. `CobaltShadowService` is an advisory sidecar outside `validator_loop`
- **Rule:** `postfiat-cobalt-shadow` (`crates/node/src/cobalt_shadow.rs`, `cobalt_shadow_runtime.rs`) maintains signed state (`COBALT_SHADOW_AUTHORITY_MODE = "shadow-advisory"`), parent-linked history catch-up (refusing gaps with `catch_up_required`), bounded queues, and private-network listener checks. It never sets `live_authority = true`, never controls block consensus, and is not started or supervised by `validator_loop`.
- **Enforced by:** `COBALT_SHADOW_AUTHORITY_MODE` (`crates/node/src/cobalt_shadow.rs:52`), `CobaltShadowState` (`:471`).
- **Verified by:** Rust tests `adversarial_drill_converges_without_live_authority`, `signed_history_catch_up_refuses_gap_then_converges`, `protocol_journal_recovers_journal_before_state_and_stable_state_restart` (`crates/node/src/cobalt_shadow_tests.rs:70, 1100, 1287`), `sidecar_policy_is_bounded_and_not_coupled_to_validator_lifecycle` (`crates/node/src/cobalt_shadow_runtime.rs:722`).

#### G11. Unwired Cobalt governance and admission modules
- **Rule:** The following modules exist and pass unit tests, but have **zero** callers in live node consensus or governance batch execution:
  - `crates/cobalt_decision_oracle` (offline UNL split / safe-halt comparison oracle);
  - `validator_admission_policy` (`crates/consensus_cobalt/src/tests.rs:4883`, independent-operator admission checklist);
  - `validator_entry_profile` (`crates/consensus_cobalt/src/validator_entry_profile_tests.rs:123`, shadow-only entry profile);
  - `verify_nonuniform_governance_certificate` (`crates/consensus_cobalt/src/trust_graph_governance.rs:1339`), `validate_trust_graph_lifecycle_record` (`:469`), and `validate_trust_graph_rollback_record` (`:630`).
- **Enforced by:** **Not built** in live node admission.
- **Verified by (offline unit tests only):** Rust tests `compatible_shared_subset_decides` and `missing_shared_subset_halts` (`crates/cobalt_decision_oracle/src/lib.rs:775, 787`), `validator_admission_policy_admits_clean_independent_candidate` (`crates/consensus_cobalt/src/tests.rs:4883`), `validator_entry_profile_decision_is_marked_shadow_only` (`crates/consensus_cobalt/src/validator_entry_profile_tests.rs:235`), `verifies_nonuniform_governance_certificate_against_local_views` (`crates/consensus_cobalt/src/tests.rs:1224`).

#### G12. Separate `validator-signer` daemon excludes governance and Cobalt contexts
- **Rule:** `validator_signer_key_for_context` (`crates/node/src/validator_signer.rs:121`) maps only block-consensus, transport, Task Node binding, attendance, FastPay, and FastSwap contexts to `Vote` or `Proposal` keys and returns `None` (refusal) for every governance and Cobalt context (`governance-authorization/v2`, `cobalt-authority-transition/v1`, `cobalt-validator-trust/v1`, `cobalt-protocol/v1`). Operators signing governance or Cobalt messages must pass raw validator key files directly to CLI commands.
- **Enforced by:** `validator_signer_key_for_context` (`crates/node/src/validator_signer.rs:121`).
- **Verified by:** Code inspection (`validator_signer.rs:121-148`); **no test** asserting governance/Cobalt signing through `validator-signer` (unsupported in current code).

### Part 2 Rule-to-Evidence Summary

| Rule | Enforcing code (`ed1ec35fb`) | Rust test evidence | Live consensus status |
|---|---|---|---|
| G1 | `shielded_bridge_governance.rs:256-257`; `cobalt_handoff.rs:125, 207` | `authority_modes_are_exclusive_and_cobalt_scope_is_validator_trust_only` | Wired; Cobalt verified on devnet-2 through height 924 |
| G2 | `cobalt_handoff.rs:224, 384, 767` | `handoff_requires_distinct_mldsa65_quorum_approvals`; `transition_replay_and_non_forward_rollback_are_rejected` | Wired; exercised on devnet-2 at heights 916, 920–923 |
| G3 | `core_chain.rs:437`; `consensus_artifacts.rs:3364, 3667` | `governance_bft_every_plain_kind_needs_the_bft_quorum`; `governance_bft_one_validator_cannot_rotate_another_validators_key` | Wired on `main`; **not deployed** in `v0.5.0-devnet2` |
| G4 | `consensus_artifacts.rs:3630`; `execution_actions.rs:2329, 2363` | `governance_bft_refuses_a_second_registry_update_while_one_is_pending` | Wired on `main`; **not deployed** in `v0.5.0-devnet2` |
| G5 | `cobalt_handoff.rs:439`; `cobalt_authority_certificate.rs:37-38, 485` | `cobalt_authority_rejects_quorum_only_and_tampered_protocol_decisions`; `twenty_validator_post_quantum_decision_certificate_fits_consensus_batch` | Wired; exercised on devnet-2 at heights 917 and 924 |
| G6 | `trust_graph_governance.rs:314, 738, 894, 920`; `cobalt_cover_extractor.rs:3` | `validates_essential_subset_math_from_cobalt_paper`; `cobalt_safety_witness_accepts_bounded_single_rotation` | **Library only** — never called by live admission |
| G7 | `cobalt_shadow.rs:1432, 2313, 2353`; `rbc_abba_mvba.rs:1702` | `signed_protocol_transcript_converges_and_replays_after_restart` | Single-shot bundle wired; live ABBA coin **not built** |
| G8 | `storage_commit.rs:443, 555, 713`; `shielded_bridge_governance.rs:7, 1604` | `certifies_validator_registry_update_and_rejects_tampering` | Wired; key PoP **not built**; `validator_set` shortcut still present |
| G9 | `block_replay_wallet.rs:1484, 3565`; `execution_actions.rs:1335` | `live_registry_activation_treats_superseded_rotations_as_applied_history`; `superseded_unapplied_rotation_history_replays_for_checkpoint_export` | Wired in replay |
| G10 | `cobalt_shadow.rs:52, 471`; `cobalt_shadow_runtime.rs` | `adversarial_drill_converges_without_live_authority`; `sidecar_policy_is_bounded_and_not_coupled_to_validator_lifecycle` | Advisory sidecar only; outside `validator_loop` |
| G11 | `cobalt_decision_oracle/src/lib.rs`; `trust_graph_governance.rs:469, 630, 1339` | `compatible_shared_subset_decides`; `validator_admission_policy_admits_clean_independent_candidate` | **Not built** in live consensus |
| G12 | `validator_signer.rs:121` | No test (refused by context whitelist) | Governance/Cobalt require raw key files |

### Part 2 Worked Examples (computed from the code)

#### Example 2.1 — Cobalt essential-subset fault tolerance (`t_S < 2q_S - n_S` and `2t_S < q_S`)
Computed from `validate_essential_subset` (`crates/consensus_cobalt/src/trust_graph_governance.rs:738`) when `q_S = floor(2n_S / 3) + 1`:

| Subset size `n_S` | Quorum `q_S` | `2q_S - n_S` | `floor((q_S - 1) / 2)` | Max valid Cobalt `t_S` | Standard BFT `f = floor((n_S - 1) / 3)` |
|---:|---:|---:|---:|---:|---:|
| 4 | 3 | 2 | 1 | 1 | 1 |
| 6 | 5 | 4 | 2 | 2 | 1 |
| 7 | 5 | 3 | 2 | 2 | 2 |
| 10 | 7 | 4 | 3 | 3 | 3 |
| 16 | 11 | 6 | 5 | 5 | 5 |
| 25 | 17 | 9 | 8 | 8 | 8 |

#### Example 2.2 — Real live devnet-2 Cobalt artifacts (heights 920–924) and SLH-DSA sizing cost
Measured directly from the committed E5 evidence files in `benchmarks/cobalt-adversarial-verification/e5/`:

- **`h920-transition.json` (`rollback_to_foundation`, 5 of 6 ML-DSA-65 approvals):** **`36,328` B (`35.5` KiB)**.
- **`h924-registry-update.json` (Cobalt-authorized `rotate_key` of `validator-5`, 5 of 6 signers):** **`366,193` B (`357.6` KiB)** total, containing:
  - `cobalt_authorizations`: `5` ML-DSA-65 signatures (`35,475` B JSON), stored outside the compressed certificate;
  - `cobalt_decision_certificate`: `319,207` B JSON wrapping a raw-deflate + base64 protocol transcript whose decompressed JSON is `310,450` B (because high-entropy signatures compress poorly, base64's 4/3 overhead makes the wrapped payload slightly larger than the decompressed JSON);
  - **Total ML-DSA-65 signatures inside one 6-validator key rotation = `46`** (`41` inside the compressed certificate + `5` separate `cobalt_authorizations`): `1` `RbcPropose` + `35` RBC/ABBA stage signatures (`5` signers x `7` stages: `RbcEcho`, `RbcReady`, `RbcAccept`, `AbbaInit`, `AbbaAux`, `AbbaConf`, `AbbaFinish`) + `5` DABC `FullKnowledgeCheck` signatures + `5` `cobalt_authorizations`.

Scaling that `1 + 9q` signature count across committee sizes and signature schemes (raw signature bytes only, before ~2x JSON/hex expansion; `1 KiB = 1,024 B`, `1 MiB = 1,048,576 B`):

| Committee `(n, q)` | Cobalt ceremony signatures (`1 + 9q`) | Cobalt raw sigs (ML-DSA-65) | Cobalt raw sigs (ML-DSA-87) | Cobalt raw sigs (SLH-DSA-SHA2-256s) | Direct SLH-DSA governance (`q` sigs raw) | Direct 3-of-5 / 4-of-5 SLH-DSA raw |
|---|---:|---:|---:|---:|---:|---:|
| `(6, 5)` | 46 | `152,214` B (`148.6` KiB) | `212,842` B (`207.9` KiB) | **`1,370,432` B (`1.31` MiB)** — exceeds `1.00` MiB cap raw | `148,960` B (`145.5` KiB) | `89,376` B (`87.3` KiB) / `119,168` B (`116.4` KiB) |
| `(16, 11)` | 100 | `330,900` B (`323.1` KiB) | `462,700` B (`451.9` KiB) | **`2,979,200` B (`2.84` MiB)** (~`5.68` MiB JSON hex) | `327,712` B (`320.0` KiB) | `89,376` B (`87.3` KiB) / `119,168` B (`116.4` KiB) |
| `(25, 17)` | 154 | `509,586` B (`497.6` KiB) | `712,558` B (`695.9` KiB) | **`4,587,968` B (`4.38` MiB)** (~`8.75` MiB JSON hex) | `506,464` B (`494.6` KiB) | `89,376` B (`87.3` KiB) / `119,168` B (`116.4` KiB) |

Because ML-DSA and SLH-DSA signatures are incompressible, carrying Cobalt's `1 + 9q`-signature ceremony on SLH-DSA exceeds the existing `1.00` MiB `MAX_COBALT_AUTHORITY_CERTIFICATE_BYTES` ceiling even at 6 validators, whereas a direct 3-of-5 or 4-of-5 SLH-DSA governance quorum fits in `87.3–116.4` KiB raw regardless of validator count.

---

## 4. What is live on a chain (from repository records)

The table below reflects **only** dated records committed in this repository. It is not a live network query.

| Capability | State in repository records | Exact chain / height / release | Evidence in repository |
|---|---|---|---|
| Consensus v2 block finality (`Strict` timeout-QC rule, 5-of-6 quorum, ML-DSA-65, 3 vote sets) | **Live on frozen devnet-2** | `postfiat-wan-devnet-2`, height `2059`, `v0.5.0-devnet2` (`9f04bf2a`), observed `2026-11-30` | [chain-state-current.md](../status/chain-state-current.md), [network-status.md](../status/network-status.md), [component-observations.json](../status/component-observations.json) |
| Cobalt activation & validator key rotation (`authority_mode = 1`, `validator_trust_evolution_v1`) | **Last verified live at height 924** (not re-checked at height 2059) | `postfiat-wan-devnet-2`: activated h916, rotated `validator-5` h917, view-change converged h919, rollback/return h920–923, rotated `validator-5` h924 (`2026-08-26`, `8cc7d15e`) | [cobalt-adversarial-verification-results.md](../governance/cobalt-adversarial-verification-results.md), [cobalt-implementation.md](../governance/cobalt-implementation.md), `benchmarks/cobalt-activation-live/packet/activation-status.json`, `benchmarks/cobalt-adversarial-verification/e5/` |
| `MergeSameBlock` timeout-QC fix (PR #367) | **Merged on `main`, NOT deployed or activated** | Not in `v0.5.0-devnet2`; activation height unset on devnet-2 | [network-status.md](../status/network-status.md#this-weeks-source-and-application-changes) |
| `governance_bft_quorum_v1` & single pending registry update (PRs #386, #401) | **Merged on `main`, NOT deployed or activated** | Not in `v0.5.0-devnet2`; activation height unset on devnet-2 | [network-status.md](../status/network-status.md#this-weeks-source-and-application-changes) |
| Autonomous `validator_loop` pacemaker & heartbeat blocks (PR #374) | **Merged on `main`, NOT deployed** | Not in `v0.5.0-devnet2`; `heartbeat_block_activation_height` unset on devnet-2 | [network-status.md](../status/network-status.md#this-weeks-source-and-application-changes) |
| Block clock & late attendance votes (PR #371) | **Merged on `main`, NOT deployed or activated** | Genesis-only field `block_clock_activation_height` unset on devnet-2 | [network-status.md](../status/network-status.md#this-weeks-source-and-application-changes) |
| Separate `validator-signer` process (`SignerGuard`) | **Merged on `main`, NOT deployed on fleet** | Live six still run key-file units; two-user deployment open | [network-status.md](../status/network-status.md#other-running-components) |
| Advisory `CobaltShadowService` sidecar | **Last checked `2026-08-25`** (`live_authority = false`) | Not re-checked in November 2026 reads | [cobalt-implementation.md](../governance/cobalt-implementation.md#active-runtime-identities) |
| Independent outside voting validator admission | **Never run on any chain** | All 6 recorded validators are Foundation-administered | [network-status.md](../status/network-status.md#in-one-paragraph), [cobalt-adversarial-verification-results.md](../governance/cobalt-adversarial-verification-results.md) |
| `CompactVoteSet`, ML-DSA-87 / SLH-DSA validator & governance votes, live trust-graph safety witness, live ABBA common coin | **Not built / not wired** | Zero live consensus callers on `main` (`ed1ec35fb`) | Sections 2 and 3 of this spec |

---

## 5. Cobalt and the new chain *(standalone founder brief — proposed / open choices)*

*(This section can be read alone. Unlike the as-built Sections 1–4, it describes how this subsystem interacts with the planned replacement devnet and lists the choices the founder must still make.)*

**Context.** The present devnet (`postfiat-wan-devnet-2`) is frozen. It will be replaced by a new devnet running the present node software with **three changes** on a **new genesis**:

1. a **keyed state engine** under the ledger (state stored as individual binary key-value rows instead of whole-file snapshots, specified in [Part S](ledger-state-by-key-v1.md), [Part R](ledger-rows-and-execution-v1.md), and [Part B](block-and-vote-format-v1.md));
2. **compact consensus votes** (binary vote sets carrying a validator's position index, a 1-byte signature-scheme tag, and raw signature bytes without repeating public keys, specified in [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md)); and
3. **root-key accounts and multi-scheme signatures** (accounts with an immutable hash-based recovery root and switchable everyday keys, plus a hash-based governance threshold that survives a break in lattice cryptography, specified in [Multi-Scheme Signatures v1](signatures-multischeme-v1.md)).

On the old devnet, governance split into two worlds: Foundation-mode signed authorizations controlled every protocol rule, while Cobalt (`authority_mode = 1`) controlled only validator registry updates using a 46-signature off-chain ML-DSA-65 ceremony that never checked the new trust graph's safety witness. None of the three new-chain changes is wired into live consensus on `main` yet.

### 5.1 What must be in the new genesis for governance to work from block one

Every item below must be pinned explicitly in the signed new genesis record (no silent local defaults):

| Genesis setting | Required value / rule on the new chain | Why it is needed from block 1 |
|---|---|---|
| **Governance signer set & threshold** | Sorted list of `n_g` governance signers, threshold `q_g`, and hash-based signature scheme **`SLH-DSA-SHA2-256s`** (a stateless hash-based post-quantum signature with `64`-byte public keys and `29,792`-byte signatures). *Who holds those keys is Choice CG2.* | Keeps governance operable even if lattice signatures (ML-DSA) are broken; prevents a single validator from approving governance actions |
| **Validator roster & three registered keys per validator** | Sorted list of `n >= 4` unique `validator_id`s, each registering with proofs of possession: (a) active consensus vote key (`ML-DSA-87`, scheme tag `02`, `2,592`-byte public key, `4,627`-byte signature), (b) stateless emergency consensus vote key (`SLH-DSA-SHA2-256s`, scheme tag `03`), and (c) separate `SLH-DSA-SHA2-256s` peer-link identity key. Optional stateful hash-based voting (`HSS` / RFC 8554 LMS, scheme tag `05`) is left absent at devnet genesis. | Binds exact schemes into the unified `committee_root` from block 1; lets validators switch to hash-based voting without a manual key-collection scramble |
| **Consensus & governance safety gates at height 1** | `consensus_v2_activation_height = 1`, `consensus_v2_timeout_qc_merge_activation_height = 1` (`MergeSameBlock`), `governance_bft_quorum_v1_activation_height = 1`, and single-pending-registry-update enforcement active from height 1 | Eliminates the `Strict` timeout-QC deadlock (F2), pre-gate single-validator governance exposure (F1), and stacked pending updates from block 1 |
| **Drop `validator_set` count shortcut** | Refuse legacy amendment `GOVERNANCE_KIND_VALIDATOR_SET` (which clears `active_validators` and reverts to synthetic `validator-0..n-1` IDs) from height 1 | Every membership change must name explicit validator IDs, schemes, and keys |
| **Validator-update authority mode** | Set explicitly per **Choice CG1**: either direct hash-based governance for both validator updates and parameters (Option A), or Cobalt validator-trust mode with an explicit genesis `TrustGraph` and updated certificate bounds (Option B) | Removes ambiguity over whether Cobalt's 46-signature ceremony runs on block 1 |
| **Legacy certificate & clock/heartbeat settings** | Explicit settings for **Choice CG3** (drop vs retain legacy `BlockCertificate`), **Choice CG4** (`block_clock_activation_height`, `heartbeat_block_activation_height`, `late_vote_window_ms`), and **Choice CG5** (same-view timeout-then-precommit rule) | `block_clock` and `heartbeat_block` are genesis-only settings in current code and cannot be enabled retroactively through ordinary amendments |
| **Shared governance nonce & empty pending slots** | `governance_nonce = 0`, `active_roster_epoch = 1`, empty pending roster/parameter rows and empty emergency slots | Prevents governance replay across epochs without coupling governance authorization to a user account sequence |

### 5.2 How each of the three changes interacts with Consensus and Cobalt

1. **Keyed state engine (and activation heights replaced by genesis settings):**
   - On `main` today, validator and governance state lives in whole-file `GovernanceState` plus `validator_registry.json`, layered with historical activation-height branches and devnet-2 replay exceptions. On the new chain, launch rules activate cleanly at height 1 via genesis settings, and governance/roster state is proposed to live in keyed rows ([Part R](ledger-rows-and-execution-v1.md)): `validator/<id>`, immutable `validator_roster_meta/<digest>` and `validator_roster_member/<digest>/<ordinal>`, `roster_epoch/<epoch>`, `active_roster_epoch`, `governance_param/<name>`, `governance_pending_roster`, `governance_pending_param`, and `governance_nonce`.
   - **Critical off-by-one boundary to align:** On `main` today (`C11`), a registry update naming `activation_height = H` commits in block `H` under the old committee and takes effect for consensus signing at `H + 1`. In the proposed keyed-state design ([Part R](ledger-rows-and-execution-v1.md#origin-and-historical-authority)), a validator registry update committed at height `t` names `first_effective_height = A >= t + 1`, and block `A` itself is the **first** block signed by the new committee (applied before transactions at block `A`). The new-chain port must standardize on one definition and use 1-based `committee_epoch` everywhere so consensus and governance never disagree by one block or one epoch (F9).
2. **Compact votes and validator keys:**
   - Replacing hex-JSON vote sets with `CompactVoteSet` (`crates/types/src/compact_vote.rs`) removes repeated public keys and shared metadata. Under **Choice CG3 Option A** (dropping the redundant third legacy `BlockCertificate`, carrying only `prepare_qc`, `precommit_qc`, and the proposal signature), a 6-validator block's vote payload drops from `205,323` B (`200.5` KiB, live block 924) to `51,114` B (`49.9` KiB) under `ML-DSA-87`, and `162,282` B (`158.5` KiB) at 25 validators. Under **Choice CG3 Option B** (keeping the third legacy vote set), each block adds one extra `ML-DSA-87` QC (`23,214` B / `22.7` KiB at `n = 6`; `78,798` B / `77.0` KiB at `n = 25`).
   - Every compact vote carries a 1-byte `scheme_tag` checked against the scheme bound inside the unified `committee_root` — the single digest over `(validator_id, algorithm_id, pubkey_raw)` for every active committee member (proposed in [Part B](block-and-vote-format-v1.md), closing the committee-root scheme-binding open item in [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md)). All validators in one epoch use one active voting scheme.
   - **Direct impact on Cobalt:** Cobalt's current live certificate requires `1 + 9q` signatures inside one governance batch (`46` signatures at `n = 6`, `154` at `n = 25`). Under `ML-DSA-87`, raw signatures alone reach `695.9` KiB (`~1.36` MiB in hex JSON) at `n = 25`; under `SLH-DSA-SHA2-256s`, raw signatures reach **`1.31` MiB at `n = 6`** and **`4.38` MiB at `n = 25`**, exceeding Cobalt's own `1.00` MiB certificate cap before reaching 7 validators.
3. **Root-key accounts, governance signers, and the hash-based governance threshold:**
   - [Multi-Scheme Signatures v1](signatures-multischeme-v1.md) specifies that governance actions — especially emergency actions that retire a compromised account signature scheme (`emergency.retire`) or switch validator consensus voting off `ML-DSA-87` (`emergency.vote`) — authenticate with a **hash-based (`SLH-DSA-SHA2-256s`) governance threshold**, completely independent of lattice keys.
   - A governance transaction (proposed binary validator-update or parameter/emergency transaction in [Part B](block-and-vote-format-v1.md)) is relayed on-chain by any ordinary fee-paying account (including a root-key account). The relayer pays fees and advances its own account sequence; governance authority comes solely from `q_g` signatures of the governance signer set over `(chain_id, genesis_hash, governance_nonce, action_payload)` and advances the shared `governance_nonce` by 1.
   - Under **Choice CG1 Option A**, both validator updates and parameter/emergency updates use this single hash-based governance quorum; under **Choice CG1 Option B**, validator updates continue through a ported Cobalt protocol ceremony. Under **Choice CG2 Option A** (a dedicated `3-of-5` or `4-of-5` offline SLH-DSA governance roster), raw signatures cost `87.3–116.4` KiB regardless of validator count; under **Choice CG2 Option B** (`floor(2n/3) + 1` over the validators' own SLH-DSA keys), raw signatures scale with committee size (`145.5` KiB at `n = 6`, `494.6` KiB at `n = 25`).

### 5.3 What an emergency validator switch looks like

There are two distinct emergency scenarios; governance handles them differently:

**Case A — Healthy chain (scheduled validator replacement or emergency voting-scheme switch):**
1. At committed height `t`, operators detect either a compromised/offline validator or an emerging lattice cryptanalytic threat requiring a switch from active voting suite `02` (`ML-DSA-87`) to either suite `03` (the pre-registered stateless `SLH-DSA-SHA2-256s` emergency vote keys) or, once hardware-qualified in the future, suite `05` (stateful `HSS` / RFC 8554 LMS).
2. At least `q_g` holders of the **SLH-DSA-SHA2-256s governance keys** sign either a validator-update transaction or an emergency vote-switch parameter entry (`emergency.vote`, which can also atomically cancel a conflicting ordinary pending roster or parameter change by matching its authorizing nonce) naming `first_effective_height = A >= t + 1` and the next `governance_nonce`.
3. Any relayer submits the governance batch; the current `ML-DSA-87` committee certifies it in a block at height `<= A - 1`, storing it in the pending emergency slot (or pending roster slot).
4. The old committee continues certifying blocks through height `A - 1`. At the start of block `A`, every validator deterministically applies the switch, closes epoch `e` at `A - 1`, opens epoch `e + 1` at `A` with the new `committee_root`, and signs block `A` with the replacement keys (or the pre-registered `SLH-DSA-SHA2-256s` emergency vote keys, without needing fresh key-registration proofs). Under `SLH-DSA-SHA2-256s` compact votes (two QCs + proposal), a block's votes take `320.2` KiB at `n = 6` and `0.99` MiB at `n = 25` — within the proposed `4` MiB (`4,194,304`-byte) normal single-frame ceiling in [Part B](block-and-vote-format-v1.md) (while [Multi-Scheme Signatures v1](signatures-multischeme-v1.md) proposes an `8` MiB emergency frame ceiling and a 10-second target cadence for up to 35 validators).
5. `SignerGuard` and safety state keep strict round monotonicity across the switch without resetting history.

**Case B — Halted committee or forged lattice finality (chain cannot certify another normal block):**
1. If more than `f` validators are permanently lost, or if an attacker breaks `ML-DSA-87` and forges a conflicting `Precommit` QC, ordinary Consensus v2 cannot self-heal on-chain.
2. Operators halt validator services and agree out-of-band on the last honest certified height `h*` and whole-state checkpoint root (`state_root` at `h*`).
3. At least `q_g` holders of the **SLH-DSA-SHA2-256s governance keys** sign an offline emergency recovery record pinning `(chain_id, genesis_hash, h*, state_root(h*), target suite 03 or qualified 05, replacement validator roster, recovery_nonce)`.
4. Validators replay cleanly to `h*`, quarantine any suffix past `h*`, and restart at `h* + 1` under the replacement hash-based committee; external nodes and bridges verify the SLH-DSA governance quorum against the pre-compromise genesis governance anchor. *(This offline checkpoint-restart command is **not yet built** in `crates/node/src`.)*

### 5.4 What changes for this part on the new chain

- **Changed by the new genesis settings (already built on `main`):** `MergeSameBlock` timeout-QC merging, `governance_bft_quorum_v1` supermajority enforcement, and single-pending-registry-update enforcement activate from block 1 instead of sitting behind unactivated heights; `GOVERNANCE_KIND_VALIDATOR_SET` is retired at genesis; and the fleet deploys `validator_loop` and `validator-signer`.
- **Changed by the three new-chain code upgrades (not yet wired into consensus):** Consensus v2 adopts `CompactVoteSet`, `ML-DSA-87` active voting with pre-registered `SLH-DSA-SHA2-256s` emergency fallback, unified scheme-binding `committee_root`, empty-graph commit verification, keyed governance/roster rows, proof of possession on new validator keys, and a hash-based (`SLH-DSA-SHA2-256s`) governance threshold.
- **Controlled by founder choices CG1–CG5 below:** Whether validator updates drop or port Cobalt's 46-signature ceremony (CG1), who holds the governance keys (CG2), whether the third legacy `BlockCertificate` vote set is dropped (CG3), whether `block_clock` and `heartbeat_block` activate at height 1 (CG4), and whether issue #375 is closed at height 1 (CG5).

### 5.5 Choices for the founder

None of the choices below are decided by this specification. Each lists Option A, Option B, rough engineering effort, what the recommended option gives up, and a recommendation.

| Choice | Option A | Option B | Engineering cost, trade-off (what the recommendation gives up), and recommendation |
|---|---|---|---|
| **CG1. Keep or retire Cobalt's 46-signature protocol ceremony on the new devnet?** | **Retire Cobalt ceremony on the new devnet.** Govern both validator updates and protocol parameters through one direct `SLH-DSA-SHA2-256s` governance quorum from block 1; keep `crates/consensus_cobalt` archived for future research. | **Port Cobalt ceremony to the new chain.** Rewrite Cobalt transcripts onto `SLH-DSA` / `ML-DSA-87`, raise the `1.00` MiB cap to `>= 10` MiB, wire `verify_cobalt_safety_witness` and `extract_cobalt_safety_cover` into live admission, and build a live ABBA common coin. | **Effort:** Option A ~1–2 engineer-days (reuses the hash-based governance path already required by `signatures-multischeme-v1.md`); Option B ~3–5 engineer-weeks across crypto, storage bounds, and consensus wiring. **What Option A gives up:** Deferred path to non-uniform trust graphs (per-validator UNLs) for future independent operators; validator changes rely on a single shared governance quorum until a decentralized replacement is built. **Recommendation: Option A.** |
| **CG2. Who holds the hash-based (`SLH-DSA-SHA2-256s`) governance keys on the new devnet?** | **Dedicated offline governance signer set** (e.g., `3-of-5` or `4-of-5` independent SLH-DSA keys), separate from validator hot consensus voting keys. | **Validator-derived governance set** (`floor(2n/3) + 1` over each validator's registered SLH-DSA key). | **Effort:** Similar (~1–2 engineer-days to wire either roster in genesis and verifier); Option A keeps batches fixed at `87.3–116.4` KiB raw while Option B scales to `494.6` KiB raw at `n = 25`. **What Option A gives up:** Concentrates governance power in 5 named keyholders rather than distributing it across the full validator set; requires an explicit custody and key-distribution plan (who holds each of the 5 offline keys) so it is not a single-operator bottleneck. **Recommendation: Option A** (only if keys are distributed across distinct custodians/devices; otherwise custody risk matches Option B). |
| **CG3. Drop legacy `BlockCertificate` on the new genesis (2 vote sets vs 3)?** | **Drop legacy `BlockCertificate` at height 1.** Blocks carry only compact `prepare_qc` + `precommit_qc` (matching [Part B](block-and-vote-format-v1.md)). | **Keep legacy `BlockCertificate` alongside Consensus v2 QCs** (3 vote sets per block, matching devnet-2). | **Effort:** Option A ~2–4 engineer-days to update internal verifiers and any RPC/bridge consumer still reading `BlockHeader.certificate`; Option B ~0 extra days up front but adds `22.7` KiB (`n = 6`) to `77.0` KiB (`n = 25`) of redundant votes per block forever. **What Option A gives up:** Drop-in compatibility for legacy tooling/exporters that parse `BlockHeader.certificate` instead of `ConsensusV2Commit`. **Recommendation: Option A.** |
| **CG4. Enable `block_clock` and `heartbeat_block` from height 1 on the new devnet?** | **Enable both from height 1** (default 5-minute heartbeat, 30-second late-vote window). | **Leave both unset** (blocks only when transactions arrive, matching devnet-2). | **Effort:** ~0 days either way (both are existing genesis fields on `main`). **What Option A gives up:** Zero-growth idle chains — adds ~288 empty blocks/day (~`14` MiB/day of `ML-DSA-87` compact vote headers at `n = 6`) and requires validator host clocks to stay within 10 seconds of each other. **Recommendation: Option A** (both fields are genesis-only and cannot be enabled later without a reset). |
| **CG5. Close issue #375 (forbid same-view Precommit after Timeout) at new genesis?** | **Forbid same-view Precommit after Timeout** from height 1 (`round > highest_timeout_round` in `authorize_consensus_v2_precommit_vote`). | **Preserve current behavior** (`round >= highest_timeout_round`, allowing the 1-view extra stall). | **Effort:** Option A ~1 engineer-day (~10-line Rust change, test update, and switching the Lean proof to `ConsensusV2.bug2_strict_timeout_blocks_post_timeout_precommit`); Option B ~0 days. **What Option A gives up:** Changes a tested safety-state transition right before launch and slightly narrows the window where a late Prepare QC can finalize inside an already-timed-out view (though eliminating the next-view stall). **Recommendation: Option A.** |

---

## 6. Formal model (`formal/lean/consensus-v2`) and adversarial harnesses

- **Lean 4 formal model (`formal/lean/consensus-v2`):**
  - `lean-check.toml` pins **136 theorems** and **229 transitively referenced definitions** (`executables = ["consensus_v2_check"]`).
  - **Proved:** Consensus v2 BFT safety (`ConsensusV2.bft_commit_agreement`, `ConsensusV2.bft_verifyCommit_agreement`, `ConsensusV2.bft_precommit_qc_agreement`), cross-view lock persistence (`ConsensusV2.cross_view_no_conflicting_prepare_qc`), honest vote uniqueness (`ConsensusV2.honest_prepare_unique`, `ConsensusV2.honest_precommit_unique`, `ConsensusV2.honest_timeout_unique`), state monotonicity (`ConsensusV2.HonestStep.preserves`, `ConsensusV2.trace_monotone_le`), quorum intersection (`ConsensusV2.bft_quorum_intersection_honest`), non-vacuous execution (`ConsensusV2.systemExecution_nonvacuous_commit_f0`, `ConsensusV2.systemExecution_nonvacuous_commit_f1`), and both liveness findings (`ConsensusV2.bug1_every_quorum_deadlocks_highestTimeoutQc` / `ConsensusV2.bug1_fixed_succeeds_every_quorum`, and `ConsensusV2.bug2_timeout_then_precommit_stalls_next_view` / `ConsensusV2.bug2_strict_timeout_blocks_post_timeout_precommit`).
  - **Not modeled:** Rust-to-Lean refinement (hand-written model), liveness, cryptography/hashing, networking, pacemaker timers, disk/WAL/restarts, `block_clock`, validator committee changes, and all of `crates/consensus_cobalt`.
- **Cobalt adversarial harnesses (`crates/cobalt_adversarial_oracle`, `crates/cobalt_e1_harness`, `crates/cobalt_e2_harness`, `crates/cobalt_e3_harness`, `crates/cobalt_decision_oracle`, `crates/node/src/cobalt_e5_live_drill.rs`):**
  - Exercise offline non-uniform UNL scenarios, fork-control comparisons, safe-halt splits, and the devnet-2 E5 live rollback/return/rotation drill at heights 920–924. They test controlled-testnet protocol behavior and do **not** test independent external operators or live trust-graph safety-witness enforcement.

---

## 7. Findings

Each finding below tracks one distinct issue verified against `public/main` (`ed1ec35fb`).

| ID | Severity | Code location (`ed1ec35fb`) | Finding | Status on `main` |
|---|---|---|---|---|
| **F1** | **High** | `crates/node/src/consensus_artifacts.rs:3667-3855` | Below `governance_bft_quorum_v1_activation_height`, `verify_signed_governance_batch` checks only the `quorum` declared inside plain amendments and Foundation-mode validator registry updates (allowing one validator with `quorum = 1` to approve them), accepts unsigned `governance_agent_dry_runs`, and allows stacked pending registry updates. | Fixed behind `governance_bft_quorum_v1_activation_height` (PRs #386, #401); **not deployed** in `v0.5.0-devnet2`. |
| **F2** | **High** | `crates/ordering_fast/src/consensus_v2.rs:1572-1594` | `highest_timeout_qc_strict` rejects any Timeout Certificate carrying two distinct signer-subset Prepare QCs at equal max rank even when both certify the exact same block, deadlocking view change at that height. | Fixed behind `consensus_v2_timeout_qc_merge_activation_height` (`MergeSameBlock`, PR #367); **not deployed** in `v0.5.0-devnet2`. |
| **F3** | **High** | `crates/node/src/cobalt_handoff.rs:384-574`; `crates/consensus_cobalt/src/internal_validation.rs:2158-2198` | Live Cobalt validator-update verification never checks the new `TrustGraph` via `verify_cobalt_safety_witness`, `extract_cobalt_safety_cover`, or `analyze_trust_graph`; `new_trust_graph_root`, `cobalt_lock_hash`, and transition `trust_graph_root` are validated only as 96-hex digests and ID hashes. | **Open** on `main`. |
| **F4** | **Medium** | `crates/node/src/cobalt_shadow.rs:1432-1549, 2313-2360`; `crates/consensus_cobalt/src/rbc_abba_mvba.rs:1702-1745` | Live Cobalt protocol transcripts are built synchronously in one call (`46` signatures / `357.6` KiB JSON for one 6-validator key rotation), requiring identical signers across all stages; `abba_common_coin` returns `Err` in `CobaltRuntimeMode::Live` and the shadow commit-reveal beacon is unconnected. | **Open** on `main`. |
| **F5** | **Medium** | `crates/node/src/storage_commit.rs:443-490`; `crates/consensus_cobalt/src/internal_validation.rs:2243-2257` | Validator admission and key rotation check ML-DSA-65 public-key byte length and uniqueness only, without requiring proof of possession from the new key. | **Open** on `main`. |
| **F6** | **Medium** | `crates/types/src/shielded_bridge_governance.rs:7, 1604-1607` | Legacy plain amendment `GOVERNANCE_KIND_VALIDATOR_SET` still clears `active_validators` and reverts to synthetic numbered IDs `validator-0..n-1`. | **Open** on `main`. |
| **F7** | **Medium** | `crates/node/src/validator_signer.rs:121-148` | Separate `validator-signer` daemon refuses all governance and Cobalt signing contexts, forcing operators to pass raw validator key files directly to CLI commands. | **Open** on `main`. |
| **F8** | **Medium** | `crates/node/src/cobalt_handoff.rs:125-205` | Cobalt-ratified mode (`authority_mode = 1`) governs only `validator_registry_updates`, leaving all 37 plain amendments and parameterized/bootstrap governance actions on Foundation `SignedGovernanceAuthorizationV2`. | **Open** on `main`. |
| **F9** | **Medium** | `crates/node/src/consensus_v2_store.rs:58-65`; `crates/node/src/consensus_artifacts.rs:3718-3722`; `crates/node/src/governance.rs:273, 1062` | `live_consensus_v2_context` numbers `committee_epoch` starting at `1` (`1 + applied_updates`), whereas `verify_signed_governance_batch` and governance authorization signing number `committee_epoch` starting at `0` (`applied_updates`), creating an off-by-one convention mismatch across interfaces. | **Open** on `main`. |
| **F10** | **Medium** | `crates/ordering_fast/src/consensus_v2.rs:995-1049, 1245` | Same-view timeout-then-precommit is still permitted (issue #375), costing one extra view on timeout/prepare races. | **Open** on `main` (tracked in issue #375). |
| **F11** | **Medium** | `crates/ordering_fast/src/consensus_v2.rs:64, 1280`; `crates/node/src/storage_commit.rs:443`; `crates/node/src/cobalt_handoff.rs:951`; `crates/types/src/compact_vote.rs` | Consensus v2, Cobalt, governance authorizations, and the validator registry hardcode `ML-DSA-65`; every block triple-carries hex-JSON votes (`200.5` KiB at live block 924); `CompactVoteSet` is an unwired codec. | **Open** on `main`. |
| **F12** | **Low** | `crates/node/src/consensus_v2_finality.rs:389-420`; `crates/node/src/consensus_v2_store.rs:615` | `verify_consensus_v2_commit_for_block` loads prior QCs from local disk via `read_consensus_v2_qc_graph_for_proposal` instead of verifying strictly against an empty QC graph populated only from `commit.prior_qcs`, allowing warm and history-free nodes to disagree on incomplete commit bundles. | **Open** on `main`. |
| **F13** | **Low** | `crates/node/src/cobalt_shadow.rs:52`; `crates/cobalt_decision_oracle/src/lib.rs`; `crates/consensus_cobalt/src/trust_graph_governance.rs:469, 630, 1339` | `CobaltShadowService` is an advisory sidecar outside `validator_loop`, and `cobalt_decision_oracle`, `validator_admission_policy`, `validator_entry_profile`, `NonUniformGovernanceCertificate`, `TrustGraphLifecycleRecord`, and `TrustGraphRollbackRecord` have zero live consensus callers. | **Open** on `main`. |

---

## 8. Open items

1. **Founder decisions CG1–CG5** (Section 5.5): whether to retire or port Cobalt's protocol ceremony on the new devnet, governance roster composition, dropping legacy `BlockCertificate`, enabling `block_clock` / `heartbeat_block` at height 1, and closing issue #375.
2. **Wire `CompactVoteSet` and multi-scheme consensus/governance verification:** Connect `crates/types/src/compact_vote.rs` into Consensus v2 (`ML-DSA-87` active voting, `SLH-DSA-SHA2-256s` emergency voting and governance threshold, unified scheme-binding `committee_root`, empty-graph commit verification).
3. **Add proof of possession on validator admission and key rotation**, remove `GOVERNANCE_KIND_VALIDATOR_SET` on the new genesis, and standardize on one activation-boundary and 1-based `committee_epoch` convention across consensus and governance.
4. **Build the offline emergency checkpoint-restart command** (Section 5.3 Case B) authenticated by the genesis `SLH-DSA-SHA2-256s` governance threshold, and provide governance/emergency signing tooling separate from hot validator files.
5. **Deploy `validator-signer` under two OS users** and add a dedicated unit fault-injection test for `require_unambiguous_storage_for_vote` in `crates/node/src/storage_vote_guard.rs`.
6. **If Choice CG1 selects Option B (keep Cobalt):** Wire `verify_cobalt_safety_witness`, `extract_cobalt_safety_cover`, and `analyze_trust_graph` into live `verify_cobalt_validator_trust_update`, implement live `abba_common_coin`, and re-qualify certificate size bounds for `ML-DSA-87` / `SLH-DSA`.

---

## 9. How to check this spec

Manifest and proof-manifest checks on `superstructure/manifests`:

```bash
./scripts/check-superstructure
./scripts/check-superstructure --strict
python3 scripts/test-check-superstructure.py
```

Focused Rust test suites on `public/main` (`ed1ec35fb`) covering the rules in Sections 2 and 3 (proportional scope — does not invoke the Orchard/Halo2 suite):

```bash
cargo test -p postfiat-ordering-fast --locked
cargo test -p postfiat-consensus-cobalt --locked
cargo test -p postfiat-cobalt-decision-oracle --locked
cargo test -p postfiat-node consensus_v2 --locked
cargo test -p postfiat-node block_clock --locked
cargo test -p postfiat-node vote_locks --locked
cargo test -p postfiat-node validator_signer_guard --locked
cargo test -p postfiat-node validator_loop --locked
cargo test -p postfiat-node cobalt_handoff --locked
cargo test -p postfiat-node cobalt_shadow --locked
cargo test -p postfiat-node governance_bft --locked
cargo test -p postfiat-node validator_registry_continuation --locked
```

Lean formal proof check (requires Lean 4 toolchain):

```bash
./scripts/check-lean-formal-proofs formal/lean/consensus-v2
```
