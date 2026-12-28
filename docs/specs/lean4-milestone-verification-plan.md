# Post Fiat L1v2 — Concrete Theorem-Level Lean 4 Formal Verification Gap Plan

> **Target Codebase Baseline:** `postfiatl1v2` `main` @ `769ccea41` (2026-12-08, PR #617) + active draft PRs `#601` (`8100a0d77`), `#604` (`c51763a2b`), `#613` (`b5e95f005`)  
> **Lean Baseline Audited:** `/home/postfiat/repos/postfiat-lean` (Nov 30, 2026 snapshot) **and** canonical in-repo `postfiatl1v2@769ccea4:formal/lean/` (PRs `#280`, `#366`–`#369`, `#426`, `#430`, `#557`)  
> **Milestone Scope:** All 12 Big Milestone Pillars (`01`–`12`, including Pillar 11 from `public/superstructure/manifests`) + Near-Term NAVCoin / FX Fix / Cobalt Readiness Gates  
> **Toolchain:** Lean 4 `v4.20.0`, `lean4checker` `v4.20.0` (`aeaca0f19e8ff3ab8e0c98a52985cba7dcfb2234`)

---

## Executive Summary & Critical Structural Findings

1. **Zero `sorry` / Zero Custom Axioms — Strong Foundation, Stale Target Commit:**  
   All four no-Mathlib Lean 4 suites (`consensus-v2`, `fastpay-v3`, `bridge-finality`, `navcoin-vault`) compile with **zero `sorry`**, **zero custom `axiom`**, **zero `admit`**, and **zero `native_decide`/`unsafe`/`implemented_by`/`extern`**, depending strictly on Lean's three foundational axioms (`propext`, `Classical.choice`, `Quot.sound`). However, all four suites were hand-modeled against `postfiatl1v2` at **`cade001b2`** (+ PRs `#366`–`#368`), leaving **~250 merged PRs of consensus, cryptography, storage, FastPay, and bridge changes** (`cade001b2..769ccea4`) unmodeled.
2. **Split-Brain Between `/home/postfiat/repos/postfiat-lean` and `postfiatl1v2/formal/lean/`:**  
   `/home/postfiat/repos/postfiat-lean` is a stale Nov 30 working copy (**14,289 LOC / 297 theorems**), whereas `postfiatl1v2@769ccea4:formal/lean/` is the newer canonical home (**17,256 LOC / 379 theorems** across the 4 checked suites, adding `TimeoutQc.lean`, `Attestation.lean`, `FixedSpec.lean`, expanded `ExportRefund.lean` and `Safety.lean`, plus `lean-check.toml` SHA-256 manifests and `scripts/check-lean-formal-proofs`). In addition, `formal/lean/PFSH02/` contains **2,856 LOC / 112 Mathlib theorems** covering PFSH02/PFSH03 that are **currently excluded from CI**.
3. **Six High-Risk Unverified Surfaces on `main` (`769ccea4`) & Imminent PRs:**
   - **Option D Dual-Scheme Root Accounts** (`#556`, `#567`, `#568`, `#616`) — SLH-DSA root + ML-DSA-87 / SLH-DSA-SHAKE-256s everyday key appointments, epoch history, `SpendingMeter`, `FastPayGuardEdit`, and `DepositWitness`.
   - **Compact Consensus Votes, Block Clock & Bridge Genesis Binding** (`#371`, `#386`, `#401`, `#547`, `#579`, `#586`, `#608`) — height-gated `CompactVoteSet` codec, scheme-tag / committee-root binding, SP1 bridge genesis activation-height binding, and single-registry-update payload exclusivity.
   - **Keyed Ledger Engine & Multi-Process Lock Ordering** (`#554`, `#565`, `#572`, `#593`, `#595`, `#596`, `#602`, `#613`) — state-root parity with full-ledger replay, `redb` writer-lease vs commit-lock ordering, checkpoint barrier vs block-read lock ordering, and `chain_tip_generation` sidecar reconciliation.
   - **FastPay v3 Evolution + 25-Validator Compact Recovery** (`#365`, `#386`, `#572`, `#601`, `#604`, Train A `fastpay_fee_v1`) — arbitrary-size committee rules, cross-committee lock persistence, vote-order-insensitive fence replay, 65,536 fence-limit deposit refusal, and compact binary recovery round-trip injectivity up to 25v/64-inputs.
   - **Bridge v2/v3 Drift** (`#530`, `#571` `PFSOLRC2`, Train A bridge holds) — `PFTLReceiptFinalityVerifierV2.sol` was substantially rewritten in `#530` (breaking 1-to-1 alignment with `VerifierV2.lean`), and `SolanaBridge.lean` lacks `PFSOLRC2` 32-byte Option D recipient gating, `additional_solana_routes`, and aggregated `(asset, recipient)` bridge holds.
   - **Train A / Train B L1 State Machines** — Train A (`asset_gate`, `used_nft_serials`, `fastpay_fee_v1`, aggregated holds) is **already merged on `769ccea4`** with zero Lean coverage; Train B (`identity_set`, `NavFeeScheduleV1`, Credentials/`did:pftl`) and Cobalt governance (`crates/consensus_cobalt`) also have zero Lean coverage.

---

## Section 1: Audit of Existing Lean 4 Suites & Exact Gaps vs `postfiatl1v2` `main` (`769ccea4`)

### 1.1 Inventory, Hygiene & Repo-Sync Audit

Grep audit across every `.lean` file in both `/home/postfiat/repos/postfiat-lean` and `postfiatl1v2@769ccea4:formal/lean/` (excluding comments/strings):
- `sorry` / `sorryAx` / `admit`: **0**
- Custom `axiom`: **0**
- `native_decide` / `unsafe` / `implemented_by` / `extern` / `partial` / `Lean.ofReduceBool` / `Lean.trustCompiler`: **0**
- `[[allow]]` exceptions in all four `lean-check.toml` manifests: **`[]` (empty)**

| Suite | `postfiat-lean` (Nov 30 copy) | `769ccea4:formal/lean/` (Canonical) | Manifest Pins (`lean-check.toml`) | CI Status on `769ccea4` | Modeled Rust/Sol Commit |
| --- | --- | --- | --- | --- | --- |
| **`consensus-v2`** | 10 `.lean` files, 3,547 L, 92 thms | 11 `.lean` files (+`TimeoutQc.lean`), 4,951 L, 137 thms | 136 thms / 229 defs / `consensus_v2_check` | **Checked** (`lean-models`) | `cade001b2` + `#367` + `#430` |
| **`fastpay-v3`** | 10 `.lean` files, 3,967 L, 74 thms | 12 `.lean` files (+`Attestation.lean`, `FixedSpec.lean`), 4,737 L, 95 thms | 95 thms / 359 defs / `fastpay_v3_check` | **Checked** (`lean-models`) | `cade001b2` + `#366` |
| **`bridge-finality`** | 6 `.lean` files (incl. `Verify.lean`), 3,399 L, 48 thms | 5 `.lean` files (`ExportRefund.lean` +692 L; `Verify.lean` replaced by checker), 4,078 L, 60 thms | 59 thms / 377 defs / `bridge_finality_check` | **Checked** (`lean-models`) | `cade001b2` |
| **`navcoin-vault`** | 7 `.lean` files, 3,376 L, 83 thms | 7 `.lean` files (`Transitions.lean` +96 L), 3,490 L, 87 thms | 87 thms / 149 defs / `navcoin_vault_check` | **Checked** (`lean-models`) | `cade001b2` + `#368` |
| **`PFSH02`** *(bonus in-repo)* | *Absent* | 10 `.lean` files (Mathlib), 2,856 L, 112 thms | *None (excluded)* | **NOT CHECKED** (`EXCLUDED`) | `b121df606` (`#280`) |

> **Action 0 (Housekeeping):** Retire `/home/postfiat/repos/postfiat-lean` as an independent fork (or replace it with a read-only mirror/worktree of `postfiatl1v2/formal/lean/`) so no proof work lands against stale pre-`#366/#367/#430` files.

---

### 1.2 Suite 1: `consensus-v2` — Existing Coverage & Exact Gaps vs `769ccea4`

**Files (`postfiat-lean` / `769ccea4:formal/lean/consensus-v2/`):**
- `ConsensusV2/Types.lean` (360L / 362L, 18 thms): round ordering, `ConsensusV2ValidatorSafetyState`, QCs, TCs.
- `ConsensusV2/Quorum.lean` (270L, 18 thms): `bft_quorum_eq_n_sub_f`, `bft_quorum_intersection_honest` ($q = \lfloor 2n/3 \rfloor + 1, f = \lfloor (n-1)/3 \rfloor$).
- `ConsensusV2/StateMachine.lean` (500L / 548L, 3 thms): `authorizeTimeoutVote`, `applyPrepareVote`, `applyPrecommitVote`, `verifyCommit`.
- `ConsensusV2/Invariants.lean` (992L, 28 thms): per-validator monotonicity, `honest_prepare_unique`, `honest_precommit_unique`, `honest_timeout_unique`, `honest_locked_qc_origin`.
- `ConsensusV2/Safety.lean` (552L / 902L, 11 / 15 thms): `same_view_prepare_qc_unique`, `cross_view_no_conflicting_prepare_qc`, `bft_commit_agreement`, plus (in `769ccea4`) `bft_verifyCommit_agreement` and `systemExecution_nonvacuous_commit_f0`/`f1`.
- `ConsensusV2/TimeoutQc.lean` (*`769ccea4` only*, 754L, 37 thms): `highestTimeoutQcFixed_some_spec`, `highestTimeoutQcFixed_perm`, `highestTimeoutQcFixed_extends_strict`, `tc_high_qc_dominates_reported`.
- `ConsensusV2/ViewChangeLiveness.lean` (364L / 504L, 7 / 10 thms): proposer spent-view/mismatch lock preservation, single-validator prepare/precommit liveness, general `verifyTimeoutCertificate_ok_of_authentic_votes`.
- `ConsensusV2/BugHunt.lean` (255L / 253L, 7 thms): concrete 4-validator counterexamples for timeout-QC deadlock & timeout-then-precommit extra-view stall.

**Exact Gaps vs `postfiatl1v2@769ccea4`:**

| Gap ID | Code Change in `769ccea4` | What Is Unmodeled | Required Target Theorems (`ConsensusV2/...`) |
| --- | --- | --- | --- |
| **C-G1** | **Compact consensus votes** (`#547`, `#579`, `crates/types/src/compact_vote.rs`, `crates/ordering_fast/src/consensus_v2/compact.rs`) | `CompactVoteSet` header/record binary codec (`kind ∈ {BlockCertificate, Prepare, Precommit, TimeoutCertificate, ProposalSignature}`), height-gated switching (`compact_at(h)`), committee-root + `committee_size` + `signer_position` resolution, `scheme == committee.vote_scheme()` check, duplicate/out-of-bounds signer refusal before signature verification (`#579`). | `CompactVotes.lean`: `compact_roundtrip_eq` (`unpack (pack votes) = ok votes`), `compact_rejects_wrong_committee_root`, `compact_rejects_duplicate_or_oob_position`, `compact_rejects_mismatched_scheme`, `compact_activation_equivalence` (compact verification accepts iff legacy verification accepts at `h ≥ compact_vote_activation_height`), `bft_commit_agreement_compact`. |
| **C-G2** | **Dynamic active committee & validator profile schemes** (`#386`, `#401`, `#568`, `crates/types/src/genesis_registry.rs`) | `consensus-v2` assumes a fixed static committee `[0..n-1]`. Does not model dynamic committee transitions across heights, single-pending-update exclusivity (`#401`), governance BFT quorum ratification (`#386`), or ML-DSA-87 / profile link-key separation (`#568`, `#596`). | `CommitteeTransition.lean`: `at_most_one_pending_registry_update`, `governance_change_requires_active_bft_quorum`, `active_committee_at_height_unique`, `committee_rotation_preserves_quorum_intersection`, `profile_link_key_epoch_snapshot_consistent`. |
| **C-G3** | **Block clock & on-chain late attendance votes** (`#371`, `crates/types/src/block_clock_types.rs`) | Strict monotonicity `block_time_ms(h) > block_time_ms(h-1)` with no lower bound (so locked re-proposals stay valid), `BLOCK_TIME_MAX_FUTURE_DRIFT_MS = 10_000`, late-vote acceptance window (`≤ f+1` blocks OR `≤ late_vote_window_ms`, capped at `LATE_VOTE_MAX_SPAN_BLOCKS = 64`), and non-interference with finality. | `BlockClock.lean`: `locked_reproposal_never_rejected_for_past_time`, `late_vote_noninterference_with_commit`, `honest_validator_late_vote_includable_within_f_plus_1_blocks` (pigeonhole over `f+1` consecutive leaders). |
| **C-G4** | **Quorum-only / single-cert simplification (Pillar 12 open decision)** | Pillar 12 proposes carrying quorum-only votes and evaluating 1 certificate per block instead of 2 (`prepare_qc` + `precommit_qc`). Current model proves safety with 2-phase QCs; any 1-cert optimization MUST be proved before code ships. | `Safety.lean` extension: `quorum_only_qc_preserves_bft_commit_agreement`; if single-cert is ever adopted, require a full replacement `bft_commit_agreement_single_cert` proof before activation. |
| **C-G5** | **Multi-validator view-change liveness & GST** | README honestly notes `prepare_vote_ok_if_lock_dominated` is single-validator only and assumes `hlock_dom` without deriving it from precommit quorum intersection across honest traces. | `ViewChangeLiveness.lean`: `gst_view_change_quorum_progress` (under GST + honest proposer + no post-timeout same-view precommit, a quorum of honest validators votes for the proposer's block). |

---

### 1.3 Suite 2: `fastpay-v3` — Existing Coverage & Exact Gaps vs `769ccea4`

**Files (`postfiat-lean` / `769ccea4:formal/lean/fastpay-v3/`):**
- `Types.lean`, `Quorum.lean` (17 thms), `StateMachine.lean` (v1 live + v2 fixed transitions), `Bugs.lean` (5 thms: 6v/general multisubset deadlock, cross-lock cancellation, capacity-before-dedup), `Conservation.lean` (18 / 20 thms), `Safety.lean` (24 thms: `stepFixed_safety`, `no_conflicting_fences_for_ref`, `confirmed_transfer_blocks_replay`, `cancelled_fence_advances_version`), `Liveness.lean` (10 thms).
- *`769ccea4` only:* `Attestation.lean` (494L, 15 thms: `certified_payment_cannot_be_cancelled`, `traceFixed_certified_payment_never_cancelled`, `fixed_refuses_reviewer_cross_lock_cancel`), `FixedSpec.lean` (165L, 4 thms).

**Exact Gaps vs `postfiatl1v2@769ccea4` + Draft `#601` & `#604`:**

| Gap ID | Code Change in `769ccea4` / `#601` / `#604` | What Is Unmodeled | Required Target Theorems (`FastPayV3/...`) |
| --- | --- | --- | --- |
| **FP-G1** | **25-validator compact recovery filing** (`#604` draft `c51763a2b`, `#607`, `#573`) | Compact binary reveal/cancel encoding + packed payment details expanding back to exact signed bytes prior to signature check; height-gated activation `fastpay_compact_recovery_activation_height`; cap switch `(7v, 16 inputs) → (25v, 64 inputs)`; root-key profile gating; 131,072 B request size bound. | `CompactRecovery.lean`: `compact_expand_injective_on_canonical_hex`, `compact_expand_preserves_signed_preimage`, `compact_and_legacy_produce_identical_ledger_step`, `compact_rejected_below_activation_or_non_root_profile`, `compact_size_bound_25v_64inputs_le_131072` (checked exact byte arithmetic!). |
| **FP-G2** | **Vote-order-insensitive fence comparison & rollback/replay** (`#601` draft `8100a0d77`) | Proposal check forgiving validator vote ordering on identical fences, rolling back local unanchored copy and replaying block copy to obtain byte-identical state; 65,536 fence-limit deposit admission guard (`owned_deposit_fastpay_fence_limit`) preventing funds from being trapped in owned lane; bridge-block reconciliation persistence. | `VoteOrderAndLimits.lean`: `fence_equivalence_up_to_vote_perm`, `rollback_then_replay_yields_identical_state`, `deposit_refused_at_fence_limit_prevents_trapped_funds`, `reconciled_bridge_block_persists_fences`. |
| **FP-G3** | **Cross-committee input locks & arbitrary-size FastPay committees** (`#365`, `#386`/`#389`) | `Attestation.lean` assumes `HonestVoteAttestLock` as an external hypothesis and models a single static committee. Milestone 11 §7.15 exposed a real bug where per-committee lock tables allowed double-signing across a committee rotation (`#389` moved to one cross-committee lock table; `#365` added BFT-signed committee installs, window bounds, and lapse recovery). | `CommitteeLocks.lean`: model the validator's durable cross-committee lock table explicitly and **prove** `HonestVoteAttestLock` as a theorem (`cross_committee_lock_table_implies_honest_vote_attest_lock`), plus `committee_install_requires_bft_quorum`, `lapsed_committee_recovery_preserves_no_double_spend`. |
| **FP-G4** | **Option D epoch-bound FastPay certificates & guard interaction** (`#556`, `#567`, `#568`) | New-profile orders bind to retained root account authority (`EverydayEpoch`), verify votes/cancellations against current epoch key + anchor window + scheme cutoff, enforce `FastPayGuardEdit` / `SpendingMeter`, and preserve change-object ownership. | `OptionDFastPay.lean`: `certified_fastpay_settles_across_everyday_key_rotation`, `uncertified_vote_rejected_after_epoch_supersede`, `fastpay_guard_blocks_everyday_spend_above_limit`, `change_object_preserves_root_owner`. |
| **FP-G5** | **Sui-inspired FastPay fees & per-account object cap** (Train A merged on `769ccea4`, `owned_transfer.rs:56`) | `fastpay_minimum_fee_atoms` (`25 + ceil(bytes/512) + 1000 * max(0, out - in) + in`), fee burning inside conservation invariant (`sum(inputs) = sum(outputs) + fee_burned`), per-account soft cap, and `order_hash` canonical indexing (immune to certificate-signature malleability). | `FeesAndConservation.lean`: `fastpay_fee_monotone_in_outputs_and_bytes`, `fastpay_merge_no_new_object_surcharge`, `transfer_v3_with_fee_conserves_supply_minus_burn`, `order_hash_invariant_under_vote_subset_change`. |

---

### 1.4 Suite 3: `bridge-finality` — Existing Coverage & Exact Gaps vs `769ccea4`

**Files (`postfiat-lean` / `769ccea4:formal/lean/bridge-finality/`):**
- `VerifierV2.lean` (1,188L / 1,189L, 23 thms): V1 P0-01 exploit counterexample + V2 `ancestryRootCommitment` / `provenCommitteeRootCommitment` soundness, tip monotonicity, `v2_no_receipt_replay`, `v2_no_nullifier_replay`, height-uniqueness overwrite finding.
- `ExportRefund.lean` (874L / 1,566L, 13 / 25 thms): `l1_export_refund_mutual_exclusion`, `eth_mint_cancel_mutual_exclusion`, `l1_supply_conservation`, `bft_route_no_refund_and_eth_mint`, `unverified_refund_allows_cross_chain_double_spend`.
- `SolanaBridge.lean` (989L / 1,013L, 12 thms): `solana_single_receipt_cap_bound`, `solana_batch_cap_bound`, `solana_batch_fails_atomically_when_supply_exceeds_cap`, `solana_no_duplicate_deposit_credit`, `solana_epoch_authenticated_validator_binding`.

**Exact Gaps vs `postfiatl1v2@769ccea4`:**

| Gap ID | Code Change in `769ccea4` | What Is Unmodeled / Drifted | Required Target Theorems (`BridgeFinality/...`) |
| --- | --- | --- | --- |
| **BR-G1** | **`PFTLReceiptFinalityVerifierV2.sol` rewrite in `#530`** | **CRITICAL MODEL DRIFT:** `#530` replaced `ancestryRootCommitment`/`provenCommitteeRootCommitment` with chained `checkpointAuthority[cp]` (`startingAuthority` → `resultingAuthority`, `priorHeight`, `baseRouteConfigCommitment`), pinned `sp1RuntimeCodeHash` + `sp1ProofSelector`, added atomic mint/cancel via `activeReceipt` + `ReceiptCancelled`, and enforced the dual committee-number rule (consensus domain = updates+1, governance auth = updates). `VerifierV2.lean` still models the pre-`#530` Solidity structs! | Rewrite `VerifierV2.lean` to match `#530` (`beea091e9`): `v2_authority_chain_inductive_soundness` (every stored `checkpointAuthority[cp]` is reachable from `initialAuthority`), `v2_atomic_mint_or_cancel_exclusivity` (via `activeReceipt`), `v2_rejects_wrong_starting_authority`, `v2_rejects_mismatched_base_route_config`, `v2_dual_committee_number_consistency`. |
| **BR-G2** | **Bridge SP1 guest genesis-authenticated compact votes & strict transition payload** (`#586`, `#608`, `crates/pfusdc_proofs`, `crates/pftl_uniswap_proofs`) | `VerifierV2.lean` treats SP1 guests as an opaque `ProofSound` oracle. Does not model `#586` (taking `compact_vote_activation_height` ONLY from genesis whose hash/chain_id/version match committed `genesis_hash`), `#608` (refusing transition payloads with any key beyond the one registry update, incl. `root_approval`, `validator_change`, `profile_approval`), or the open ML-DSA-87 bridge-proof gap noted in Dec 8 handoff. | `GuestTransitionSpec.lean`: `compact_activation_height_uniquely_determined_by_genesis_hash`, `committee_transition_rejects_extra_payload_keys` (incl. three older action-list gaps noted in `#608`!), `committee_transition_fail_closed_on_root_profile_until_mldsa87`. |
| **BR-G3** | **`PFSOLRC2` 32-byte Option D Solana bridge** (`#571`, `crates/execution/src/solana_bridge.rs`, `programs/pfusdc-sol-ingress/src/lib.rs`, `solana/pfusdc-vault/src/lib.rs`) | `SolanaBridge.lean` has zero model of: (1) `PFSOLRC1` (20B) vs `PFSOLRC2` (32B) `root_recipient_format` bidirectional genesis gate (`genesis.root_account_hash.is_some() ↔ values.root_recipient_format`); (2) `RootAddress::is_canonical(&evidence.recipient)`; (3) `route_binding` + `shred_version` + `solana_route_superseded` + `additional_solana_routes` multi-route isolation; (4) Train A aggregated `(asset, recipient)` bridge holds (replacing full-batch abort when one recipient is ineligible/refuses unsolicited assets). | Extend `SolanaBridge.lean`: `solana_v3_profile_format_biconditional`, `solana_v3_rejects_noncanonical_root_recipient`, `solana_superseded_route_never_credits`, `solana_multi_route_deposit_id_disjoint_conservation`, `solana_ineligible_recipient_parks_in_aggregated_hold_without_batch_jam`. |
| **BR-G4** | **B24 live contracts & unmodeled Solidity bindings** | `README.md` flags that `ops/b24-replacement/contracts` are not modeled at all, and 10 of 11 non-zero receipt bindings + `block.chainid` + `wrappedTokenRuntimeCodeHash` + `NonCanonicalPublicValues` are omitted. | Extend `VerifierV2.lean` with full `_requireReceiptBindings` predicate (`v2_all_11_receipt_bindings_nonzero`) and add `B24Contracts.lean` if B24 remains live past chain reset. |

---

### 1.5 Suite 4: `navcoin-vault` — Existing Coverage & Exact Gaps vs `769ccea4`

**Files (`postfiat-lean` / `769ccea4:formal/lean/navcoin-vault/`):**
- `Arithmetic.lean` (352L / 356L, 18 thms): `mulDivFloor`/`Ceil` specs, super/subadditivity, `integerSqrtFloor`/`Ceil` up to $2^{128}$.
- `MarketPolicy.lean` (736L / 731L, 15 thms): `computeNavFloor_satisfies_backing_invariant`, floor-capacity overshoot counterexamples, `computeBackingCapacityCeil_preserves_invariant`, split-redemption arbitrage counterexample & floor-base-value fix (`#368`).
- `RouteState.lean` (472L / 474L, 17 thms) & `Transitions.lean` (1,617L / 1,713L, 33 / 37 thms): 15-transition inductive `RouteState.Valid`, supply conservation across bridge transitions, pause safety & B23 paused-credit counterexample.

**Exact Gaps vs `postfiatl1v2@769ccea4` & Pillar 7 / Near-Term NAVCoin:**

| Gap ID | Code / Spec Delta | What Is Unmodeled | Required Target Theorems (`NavcoinVault/...`) |
| --- | --- | --- | --- |
| **NV-G1** | **Unbounded `Nat` vs checked `u64`/`u128`/`u256` + 100B PFT supply** (Milestone 11 §7.12, Pillar 7 §1) | `NavcoinVault` uses unbounded `Nat`; Rust uses checked `u64`/`u128` (and widened `u256` for Pillar 7 fee math). Does not prove absence of overflow at 100B PFT ($10^{17}$ atoms $< 2^{64} \approx 1.84 \times 10^{19}$). | `BoundedArithmetic.lean`: `mulDivFloor_u128_no_overflow_under_100b_supply`, `nav_fee_u256_intermediate_no_overflow`, `checked_sub_never_underflows_when_valid`. |
| **NV-G2** | **Pillar 7 `NavFeeScheduleV1` deterministic fee math & HWM** | Entire Pillar 7 fee schedule (`F_m`, `N_m`, `F_p`, `ΔS = floor(F * S / (V - F))`, `N_after`, `H' = max(H, N_after)`), `h_last = h_attach` initialization, mixed-rate lower-of-two-rates accrual, 7-day increase notice, `rates_locked`, `max_supply` clamping, non-issuer attestor requirement, and unclaimed bucket bypassing `asset_gate`. | `FeeSchedule.lean`: `fee_dilution_never_exceeds_accrued_value` (`ΔS * N_after ≤ F * U`), `nav_after_fees_satisfies_universal_backing` (`N_after = floor(V * U / S')`), `hwm_monotone_nondecreasing`, `zero_retroactive_tax_on_attach`, `rate_increase_blocked_before_7d_notice`, `mixed_interval_uses_min_rate`, `finalize_total_never_deadlocks_on_zero_supply_or_kyc_revoke`. |
| **NV-G3** | **Coupled rounding inside route transitions & `FxFixPacketV1`** | `README.md` notes primary transitions take `baseValue` as a free input (decoupled from `MarketPolicy.lean`). Scheduled London-style `FxFixPacketV1` settlement & Hyperliquid reserve attestation (`HyperCoreReserveReader`) are completely unmodeled. | `CoupledTransitions.lean` + `FxFix.lean`: compose `MarketPolicy` rounding into `primarySubscribeV2`/`primaryRedeem` (`coupled_step_preserves_solvency_and_valid`); prove `fx_fix_fee_bounded_by_100bps`, `fx_fix_clearing_conserves_assets`, `hyperliquid_attested_nav_requires_non_issuer_attestor`. |

---

### 1.6 Bonus In-Repo Suite: `PFSH02` (`postfiatl1v2@769ccea4:formal/lean/PFSH02/`)

- **Current state:** 10 `.lean` files, 2,856 LOC, 112 Mathlib theorems (`Params`, `Peel`, `DualBinding`, `Rank3Op`, `CompressedOracle`, `ZeroKnowledge`, `ValueConservation`, `ConjectureA4`, `AuthAndPrivacy` including `pfsh03_spend_auth_dichotomy` and `pfsh03_theorem4_zero_appA4`). Zero `sorry`, zero custom axioms.
- **Critical Gaps vs `769ccea4` + Pillar 5:**
  1. **Excluded from CI** (`EXCLUDED` in `scripts/check-lean-formal-proofs`).
  2. **Per-asset (`PFT` + `pfUSDC`) pool conservation & beta TVL cap:** `ValueConservation.lean` proves abstract single-asset shielded conservation; Pillar 5 requires per-asset `total_shielded_in(a) ≥ total_unshielded_out(a) + fees(a)` (with PFT fee burn vs `pfUSDC` governance collector routing), gated-asset exclusion, and beta TVL cap that **blocks new Shields while ALWAYS permitting Unshields/Exits** (and time-bounded exit-freeze auto-expiry).
  3. **ML-DSA-87 vs ML-DSA-65 spend-auth parameter decision** (Pillar 12 open decision): if PFSH03 migrates from ML-DSA-65 to ML-DSA-87, `Params.lean` wire-margin theorems (`pfsh03_wire_margins_exact`) must be updated and re-proved.

---

## Section 2: Classification of All 12 Big Milestone Pillars (A / B / C)

Classification legend:
- **(A) Existing Lean suite needing update** — directly maps to `consensus-v2`, `fastpay-v3`, `bridge-finality`, `navcoin-vault`, or `PFSH02`.
- **(B) Missing Lean suite** — on-chain consensus/execution/storage/crypto state machine requiring a **new** Lean 4 package (prioritized **High / Medium / Low**, with exact package name & target theorems).
- **(C) Off-chain / UI / Ops only** — not appropriate for Lean 4 (use deterministic test vectors, property/fuzz tests, integration tests, packet capture, or red-team checks instead).

### 2.1 Master Pillar Classification Matrix

| Pillar | Name | Overall Class | Target Lean Package(s) | Priority | Rationale |
| --- | --- | --- | --- | --- | --- |
| **01** | Hive Chat Governance Module | **(C)** *(minor B for Cobalt)* | — *(Cobalt covered in `cobalt-governance`)* | **Low / N/A** | Off-chain Task Node UI, Nostr room, IPFS pinning, LLM facilitator; L1 only carries standard 256B `payment_v2` memos. |
| **02** | Message Protocol Spec | **(A) + (C)** | **Update `fastpay-v3`** *(M2)*; rest (C) | **High (M2)** | M2 adds L1 consensus-enforced `fastpay_minimum_fee_atoms`, per-account owned-object caps, and `order_hash` canonical indexing. `.proto` SDKs, IPFS outbox, Explorer, x402 HTTP server are (C). |
| **03** | Validator Rewards Program | **(B-Med) + (C)** | **New `validator-lifecycle`** *(M2/M5)*; rest (C) | **Medium** | Admission Policy V1 (`admit/hold/reject` + max 2 correlated seats), Cobalt registry ratification, and deterministic height-window uptime/grace state machine (`pending → active → lapsed → revoked` + 3-day fast recovery + 2-of-3 observer quorum) are pure state machines with subtle edge-case bugs (like the 25-day recovery math trap). `upgrade`, `top`, systemd, docs are (C). |
| **04** | The NFT System | **(B-Med) + (C)** | **New `nft-tombstones`** *(M1)*; rest (C) | **Medium** | M1 is an activation-gated L1 consensus state machine (`nfts_by_id` keyed migration parity, permanent `used_nft_serials` tombstones, bit-63 serial partitioning, `ISSUER_BURNABLE` enforcement, blocking unsolicited `BURN_LOCKED + TRANSFER_LOCKED` mints). Burn-first CLI, UI, Explorer are (C). |
| **05** | The Task Node Local Experience (`PFSH03`) | **(A) + (C)** | **Update `PFSH02`** *(M2/M5)*; rest (C) | **High** | Bring `PFSH02` into CI; add per-asset (`PFT`/`pfUSDC`) pool conservation, TVL cap exit-liveness, pause/exit-freeze auto-expiry, and light-client quorum page verification. SwiftUI, Seatbelt, notarization, leak capture are (C). |
| **06** | Hive Chat Identity on Chain | **(B-High) + (C)** | **New `identity-registry`** *(M2)*; rest (C) | **High** | M2 introduces a complex consensus state machine (`identity_set`: `mint/update/link/unlink/rotate/rotate_account/revoke/handle_reassign`), 5 global uniqueness indexes, 30-day validator-link cooldown, permanent `compromised` npub tombstone, 2-of-3 cold registrar 7-day timelock, and non-deadlocking BIP-340 kill-switch. Relay, UI, Explorer are (C). |
| **07** | Optional Deterministic Fees for NAVCoins | **(A) + (C)** | **Update `navcoin-vault`** *(M1/M2)*; rest (C) | **High** | M1/M2 are pure exact-integer financial math & governance-notice state transitions (`NavFeeScheduleV1`, `u256` floor rounding, HWM, dilution `ΔS`, universal `floor(V×U/S)`, 7-day notice, `rates_locked`, unclaimed bucket). SDK packaging, Task Node UI, Explorer are (C). |
| **08** | On-chain Identity: DID, KYC & Optional Trust Lines | **(B-High) + (A) + (C)** | **New `asset-gate-credentials`** *(M1–M3)* + **update `bridge-finality`** *(holds)* | **High** | Already had a live 6-path gating-bypass bug! M1–M3 span single `asset_gate(...)` across 9 movement paths, one-way `requires_authorization` lock, Return-only exit guarantee, bounded 64-item clawback, DEX ineligible-maker anti-poisoning, aggregated `(asset, recipient)` bridge holds, Issuer Registry + `credential_create_and_accept` + renewal overwrite + `RevokeHolderPermit`. Adapters & UI are (C). |
| **09** | Finance Hub User Spec | **(C)** | — | **N/A** | Off-chain Task Node web app, isolated viewer origin, `srcdoc` CSP sandbox, Postgres daily Top-30 snapshot, signed Publish API. *(Optional tiny model for rank-30/35 hysteresis + 30d grace cooldown only if desired; Rust/JS property tests are better suited.)* |
| **10** | Information Hive Mind | **(C)** | — | **N/A** | Off-chain AI interview agents, RAM MNPI screening, Postgres claim clustering, legal compliance, research-host webhooks. Not appropriate for Lean 4. |
| **11** | Network Scaling and Expanded Testing | **(A) + (B-High) + (C)** | **Update `consensus-v2` & `fastpay-v3`** + **New `keyed-ledger`** | **Critical / High** | Directly encompasses `#371` block clock & late votes (A), `#386/#401` governance BFT quorum & dynamic active validator set (A), `#365/#389` cross-committee FastPay locks (A), 100B PFT `u64` overflow bounds (A/B), and the keyed-ledger storage engine + lock-ordering proofs `#554/#565/#593/#595/#596/#602/#613` (B-High). Multi-machine benchmarks & ops runbooks are (C). |
| **12** | Network P0s (Signatures, Latency, Bloat, Performance) | **(A) + (B-Critical) + (C)** | **New `root-accounts-option-d`** + **update `consensus-v2`, `fastpay-v3`, `bridge-finality`** | **Critical** | Directly encompasses Option D SLH-DSA + ML-DSA-87 root accounts (`#556/#567/#568/#616`, **B-Critical**), compact consensus votes (`#547/#579/#586/#608`, **A**), 25v/64-input compact recovery (`#604`, **A**), and `PFSOLRC2` 32-byte Option D bridge (`#571`, **A**). Benchmarks, machine provisioning, proxy tuning are (C). |
| **NT** | Near-Term: Hyperliquid NAVCoin, Scheduled FX Fix & Cobalt Readiness | **(A) + (B-High)** | **Update `navcoin-vault`** (`FxFix.lean`) + **New `cobalt-governance`** | **High** | Master `README.md` explicitly gates mainnet on **"Cobalt formal studies: Publish iterative Lean formal-verification studies on Cobalt"** (`crates/consensus_cobalt`: RBC/ABBA/MVBA + DABC registry + trust-graph cover extraction) and scheduled `FxFixPacketV1` + Hyperliquid reserve attestation. |

---

### 2.2 Detailed Milestone-by-Milestone Breakdown & Exact Target Theorems

#### Pillar 01 — Hive Chat Governance Module → **(C) Off-chain / UI only**
- **M1–M6:** Multi-channel Hive rooms, RFC 8785 canonical JSON IPFS pinning, `pf-gov-collector`, AI facilitator turn budgets, two-pass prompt-injection boundary, Explorer view, `verify-governance-session` CLI.
- **Why (C):** Uses existing `payment_v2` memos with zero L1 consensus changes. Verify via deterministic JS/Python test suites, adversarial prompt-injection tests, and offline verifier tests. *(Note: the underlying Cobalt deterministic governance runner is classified under Near-Term / `cobalt-governance` below.)*

#### Pillar 02 — Message Protocol Spec → **M2: (A) `fastpay-v3`; M1, M3–M6: (C)**
- **M2 (A — Update `fastpay-v3`):**
  - Target module: `formal/lean/fastpay-v3/FastPayV3/FeesAndConservation.lean`
  - Target theorems: `fastpay_minimum_fee_atoms_monotone`, `fastpay_merge_avoids_new_object_fee`, `applyOwnedTransferCertV3_with_fee_conserves_total_minus_burn`, `account_owned_object_cap_preserved_by_merge`, `order_hash_invariant_under_certificate_vote_subset`.
- **M1, M3–M6 (C):** `.proto` generation, X-Wing encryption test vectors, async IPFS outbox, Task Node payout pool DB locks, Explorer XSS escaping, x402 HTTP facilitator. *(Verify via cross-language byte-vector CI tests.)*

#### Pillar 03 — Validator Rewards Program → **M2, M5 (protocol logic): (B-Medium) `validator-lifecycle`; M1, M3, M4, M6: (C)**
- **M2 & M5 (B-Medium — New `formal/lean/validator-lifecycle/`):**
  - `AdmissionPolicy.lean`: `admit_respects_correlated_group_cap` (never exceeds 2 seats per correlated group, including Foundation scale-down), `admission_verdict_deterministic`, `ratification_requires_bft_quorum_of_current_set`.
  - `UptimeGrace.lean`: formal model of `pending → active → lapsed (14d grace) → revoked` over deterministic block-height days + 3-observer 2-of-3 agreement (`postfiat-validator-uptime-v1`):
    - `day0_ramp_in_active_on_inclusion` (new validator exempt from 25-of-30 history while ≥95% on observed days),
    - `fast_recovery_3_consecutive_days_restores_active` (proves the 6-day outage / 25-day math trap is eliminated!),
    - `stale_feed_blocks_grants_never_revokes_active`,
    - `two_of_three_observer_agreement_unique` (no split-brain when ≤1 observer is Byzantine/offline),
    - `per_operator_single_grant_across_chains`.
- **M1, M3, M4, M6 (C):** Signed release artifacts, `postfiat-node upgrade` bash/Rust rollback, `postfiat-node top` TUI, systemd/Docker RPC profiles, `<250ms` read latency tuning, clean-host rehearsal.

#### Pillar 04 — The NFT System → **M1 (L1 storage/flags): (B-Medium) `nft-tombstones`; M2–M5: (C)**
- **M1 (B-Medium — New `formal/lean/nft-tombstones/`):**
  - Models `crates/execution/src/nft_escrow_asset_execution.rs` (Train A, already merged on `769ccea4`).
  - `KeyedMigration.lean`: `vec_to_keyed_migration_preserves_lookup_and_state_root` (exact equivalence between pre-activation `Vec` lookup and post-activation `nfts_by_id` map).
  - `TombstoneSafety.lean`:
    - `used_nft_serials_monotonic` (`id ∈ s.used_nft_serials → id ∈ s'.used_nft_serials` across ALL ops including `nft_burn`),
    - `burned_migrated_nft_cannot_be_reminted` (proves burn-then-remint replay is impossible),
    - `serial_partition_disjoint` (migrated bit-63=1 serials and sequential fresh bit-63=0 serials never collide),
    - `issuer_burn_rejected_when_flag_off` (`ISSUER_BURNABLE = false` guarantees Task Node can never burn a user NFT),
    - `unsolicited_permanent_lock_mint_rejected` (`BURN_LOCKED ∧ TRANSFER_LOCKED ∧ recipient ≠ issuer` always fails).
- **M2–M5 (C):** `wallet_wasm` bindings, old-chain inventory scanner, burn-first batch migrator CLI, Task Node UI, Explorer NFT view.

#### Pillar 05 — The Task Node Local Experience (`PFSH03`) → **M2/M5 (L1 pool & light-client): (A) `PFSH02`; M1, M3, M4: (C)**
- **M2 & M5 (A — Update & CI-enable `formal/lean/PFSH02/`):**
  - `PFSH02/PoolAccounting.lean` (no-Mathlib subpackage or PFSH02 module):
    - `per_asset_pool_conservation` (`∀ asset ∈ {PFT, pfUSDC}, total_shielded_in(asset) ≥ total_unshielded_out(asset) + fees_burned_or_routed(asset)`),
    - `cross_asset_value_isolation` (no transition can debit one asset's shielded pool to credit another),
    - `gated_asset_barred_from_shielded_pool`,
    - `beta_tvl_cap_blocks_shield_allows_unshield` (exits ALWAYS remain live when TVL cap is reached or pool is paused),
    - `exit_freeze_auto_expires_after_bounded_blocks` (time-bounded governance exit freeze cannot permanently trap funds).
  - `PFSH02/LightClientQuorum.lean`: `certified_page_root_authentic_under_bft_quorum` (2+ independent RPCs + finalized ML-DSA quorum verification binds Mac app's Merkle root to canonical chain).
- **M1, M3, M4 (C):** Unified BIP-39 KDF vectors, Seatbelt CDHash pinning, Apple Developer ID notarization, M5/8GB MBA benchmarks, SwiftUI parity tabs, HTTP/TCP leak capture.

#### Pillar 06 — Hive Chat Identity on Chain → **M2: (B-High) `identity-registry`; M1, M3, M4: (C)**
- **M2 (B-High — New `formal/lean/identity-registry/`):**
  - Models Train B `identity_set` (`mint`, `update`, `link`, `unlink`, `rotate`, `rotate_account`, `revoke`, `handle_reserve`, `handle_reassign`).
  - `Uniqueness.lean`:
    - `active_identity_bijections_preserved` (5 global uniqueness invariants preserved across every transition: 1 active identity per `account`, `nostr_pubkey`, `(registered_namespace, handle)`, `validator node_id`, and `old_chain_account`),
    - `custom_domain_never_squats_global_index` (non-registered domains excluded from global uniqueness index).
  - `AntiHijack.lean`:
    - `compromised_npub_permanently_tombstoned` (once rotated with `compromised` or revoked, `npub` can NEVER be rebound to any account),
    - `rotate_account_requires_dual_consent` (requires both old-account and destination-account signatures; validator/controller links reset to `pending_reconfirmation`),
    - `linked_key_self_unlink_frontrun_immune` (binds to `link_id`, independent of owner `sequence`),
    - `validator_link_cooldown_30d_enforced` (prevents multi-operator reward hopping),
    - `handle_reassign_requires_2of3_cold_registrar_and_7d_timelock` (hot registrar key can ONLY attest unclaimed handles, NEVER reassign existing ones),
    - `bip340_killswitch_preserves_mldsa_liveness` (if classical BIP-340 is disabled by governance, pure ML-DSA `update`, `rotate_account`, `link`/`unlink`, `revoke` remain enabled — zero deadlock).
- **M1, M3, M4 (C):** Browser `signedCollaborationProof` prefix guard, v2 KDF vectors, Mint UI, Explorer Identity card, `relay.postfiat.org` deployment.

#### Pillar 07 — Optional Deterministic Fees for NAVCoins → **M1, M2: (A) `navcoin-vault`; M3, M4: (C)**
- **M1 & M2 (A — Update `formal/lean/navcoin-vault/`):**
  - New module `NavcoinVault/FeeSchedule.lean` (no Mathlib, executable against the 120 cross-language Rust/Python vectors from PR `#293`!):
    - `fee_rates_bounded_by_protocol_caps` (`annual ≤ 500 bps`, `hwm ≤ 5000 bps`, `spread ≤ 500 bps`, `fix ≤ 100 bps`),
    - `zero_fee_schedule_identity_transition` (when no schedule attached, `ΔS = 0` and `N_after = floor(V × U / S)`),
    - `universal_nav_floor_enforced_all_profiles` (`nav_per_unit == floor(V × U / S)` even for zero-fee assets),
    - `fee_dilution_dust_favors_holders` (`ΔS * N_after ≤ F * U` and `floor(F * S / (V - F))` never over-mints),
    - `hwm_monotone_and_no_retroactive_tax` (`h_last = h_attach`, `H_0 = N_current`, `H' ≥ H`),
    - `mixed_rate_interval_uses_min_rate`,
    - `fee_increase_requires_7d_notice_and_blocks_exit_cap_cut` (including legacy spread updates on unscheduled NAVCoins),
    - `rates_locked_irreversible_but_recipient_rotatable`,
    - `attested_hwm_fee_requires_non_issuer_attestor` (`attested_value > 0 ∧ hwm > 0 → attestor ≠ issuer`),
    - `epoch_finalize_never_deadlocks_on_zero_supply_max_supply_or_revoked_recipient_kyc` (unclaimed bucket bypasses `asset_gate`).
- **M3, M4 (C):** Task Node neutral-framing UI, Explorer fee views, Python/JS/Rust SDK packaging & docs.

#### Pillar 08 — On-chain Identity: DID, KYC & Optional Trust Lines → **M1–M3: (B-High) `asset-gate-credentials` + (A) `bridge-finality`; M4, M5: (C)**
- **M1–M3 (B-High — New `formal/lean/asset-gate-credentials/`):**
  - Models Train A `asset_gate(...)` (already merged on `769ccea4`, `crates/execution/src/issued_asset_ledger_helpers.rs:292`) + Train B Issuer Registry, Credentials, `did:pftl`, and permissionless DEX/escrow.
  - `AssetGate.lean`:
    - `implicit_line_never_auto_authorized` (closes the live 6-path gating-bypass bug: newly created line for a gated asset ALWAYS has `authorized = false`, so live credential checks are never bypassed after revocation!),
    - `single_gate_coverage_all_9_paths` (payments, swaps, DEX offers, escrows, NAV mint/redeem, bridge credits, shielded entry/exit, fast-lane permits, `nav_fee_claim` all invoke `asset_gate`),
    - `permissionless_asset_never_retroactively_gated` (`requires_authorization: false → true` is unreachable),
    - `return_only_exit_liveness` (when credential expires/revokes under Return-only mode, `AssetBurn`, `NavRedeemAtNav`, `offer_cancel`, escrow refund, and direct `pay-issuer` ALWAYS succeed; third-party transfer ALWAYS fails),
    - `policy_tightening_requires_7d_notice_except_compromised_issuer`.
  - `HoldsAndClawback.lean`:
    - `aggregated_hold_keyed_by_asset_recipient` (state cardinality bounded by `|assets × recipients|`, zero per-transfer hold bloat),
    - `bridge_hold_conserves_supply_and_claimable_or_returnable`,
    - `bounded_clawback_max_64_items_conserves_supply`,
    - `dex_ineligible_maker_skip_does_not_exhaust_64_fill_budget`.
  - `Credentials.lean`:
    - `delegated_create_and_accept_requires_subject_signature`,
    - `credential_renewal_overwrites_height_and_signing_account` (closes compromised-key renewal bypass!),
    - `credential_delete_returns_exact_deposit`,
    - `revoked_fast_holder_permit_rejected_at_lane_height`,
    - `issuer_admin_two_step_transfer_preserves_valid_admin`.
- **M4, M5 (C):** W3C VC webhook adapter, open-source ZK-passport off-chain verifier, CLI, wallet UI, Explorer views.

#### Pillar 09 — Finance Hub User Spec → **(C) Off-chain / UI only**
- **M1–M5 (C):** Isolated viewer origin (`hub-viewer.postfiat.org`), Goodbrief `srcdoc` CSP sandbox, Today landing page, watchlist, signed Publish API, daily Postgres Top-30 snapshot, Pillar 10 briefs & `<1s` takedown overlay.
- **Why (C):** 100% off-chain Node.js/Postgres/React application logic. Verify via unit/property tests (e.g., testing rank 30/35 hysteresis + 30-day grace cooldown and monotonic Publish API rollback rejection) and web-security/CSP tests.

#### Pillar 10 — Information Hive Mind → **(C) Off-chain / UI only**
- **M1–M5 (C):** Coverage manifest matching, RAM MNPI screening, two-phase LLM company agents, Postgres claim store, Reviewer Agent prompt-injection delimiters, model-owner approval queue, research-host webhooks, accelerated alpha reward payouts.
- **Why (C):** Off-chain AI/NLP + database workflow; formal verification in Lean does not apply. Verify via red-team suites, zero-retention RAM tests, and DB integration tests.

#### Pillar 11 — Network Scaling and Expanded Testing → **(A) `consensus-v2` + `fastpay-v3` + (B-High) `keyed-ledger` + (C)**
*(Sourced from `public/superstructure/manifests:big_milestone/pillars/11-network-scaling-and-expanded-testing.md` + Dec 8 handoff `#554/#565/#572/#593/#595/#596/#602/#613`)*
- **Protocol items (A):**
  - Block clock & late attendance votes (`#371`) → `consensus-v2/BlockClock.lean` (Gap C-G3).
  - Governance BFT quorum & dynamic active validator set (`#386`, `#401`, §7.13–7.14) → `consensus-v2/CommitteeTransition.lean` (Gap C-G2).
  - Cross-committee FastPay input locks & arbitrary-size committee (`#365`, `#389`, §7.9, §7.15) → `fastpay-v3/CommitteeLocks.lean` (Gap FP-G3).
  - 100B PFT supply `u64` overflow bounds (`#391`, §7.12) → `navcoin-vault/BoundedArithmetic.lean` (Gap NV-G1) + `fastpay-v3`.
- **Keyed Ledger Engine & Concurrency Safety (B-High — New `formal/lean/keyed-ledger/`):**
  - Models `crates/state_engine/` (`#554`, `#565`) + `crates/storage/src/transactional.rs` + `crates/node/src/keyed_ledger/` (`#572`, `#593`, `#595`, `#596`, `#602`, `#613`).
  - `StateRootParity.lean`:
    - `keyed_state_root_eq_full_ledger_replay` (abstract state-transition refinement: keyed record-identity tree root equals full carried-over ledger hash after arbitrary valid block sequences),
    - `reordered_record_writes_same_canonical_root` (commutativity of disjoint record updates),
    - `checkpoint_cut_plus_wal_replay_eq_live_state` (restart recovery across a checkpoint cut reproduces identical tip & state root).
  - `LockOrdering.lean`:
    - Explicit lock-hierarchy graph over `{RedbWriterLease, CommitLock, CheckpointBarrier, BlockReadLock}` modeling every production acquisition path in `#593`, `#602`, `#613`:
    - `all_node_paths_respect_strict_lock_order` (`RedbWriterLease < CommitLock` and `CheckpointBarrier < BlockReadLock`),
    - `strict_lock_order_implies_deadlock_freedom` (acyclic wait-for graph theorem — rules out both the `#593` cold-start `storage_writer_busy` deadlock and the `#602` checkpoint-vs-block-read deadlock!),
    - `read_only_parent_never_schedules_cut` (`#596`),
    - `tip_generation_sidecar_monotone_and_stale_reconcile_safe` (`#595`).
- **Operational items (C):** Multi-machine WAN benchmarks, encrypted transport link keep-alive (`#610`), wallet proxy removal (`#415`), clean validator rebuilds, unsafe devnet switch removal.

#### Pillar 12 — Network P0s (Signatures, Latency, Bloat, Performance) → **(B-Critical) `root-accounts-option-d` + (A) `consensus-v2`, `fastpay-v3`, `bridge-finality` + (C)**
- **Option D Dual-Scheme Root Accounts (B-Critical — New `formal/lean/root-accounts-option-d/`):**
  - Models `#556`, `#567`, `#568`, `#616` (`crates/types/src/root_accounts.rs`, `crates/execution/src/root_accounts.rs`, `crates/execution/src/deposit_authority.rs`).
  - `AddressDomainSeparation.lean`:
    - `address_binds_scheme_and_hash` (32-byte `RootAddress` domain-separates scheme so a key of one scheme can never authenticate as another),
    - `everyday_context_epoch_injective` (`everyday_context(e1) = everyday_context(e2) → e1 = e2`, preventing cross-epoch replay without changing tx preimages),
    - `everyday_lane_context_disjoint_from_account_context`.
  - `AppointmentLifecycle.lean`:
    - `appoint_requires_root_scheme_and_everyday_consent`,
    - `everyday_key_never_equals_root_key`,
    - `everyday_key_fingerprint_globally_unique` (`everyday_key_owners` bijection prevents two root accounts sharing an everyday key),
    - `epoch_intervals_partition_heights_monotonically` (append-only `EverydayEpoch` list: contiguous/non-overlapping `[active_from, superseded_at)` with `epochs.len = epoch`, only last open),
    - `superseded_everyday_key_rejected_for_new_spends`,
    - `scheme_retirement_forces_recovery_mode_without_trapping_funds` (`dual == requires_account_recovery` in `DepositWitness::verify` guarantees root-only SLH-DSA recovery works if ML-DSA-87 is ever retired!).
  - `SpendingGuard.lean`:
    - Models `SpendingMeter` + `FastPayGuardEdit` + protective fee isolation:
    - `spending_meter_window_monotonic_and_resets_cleanly`,
    - `spending_meter_blocks_debit_above_limit` (gross native debits within one window never exceed `limit`),
    - `spending_meter_persists_across_guard_edits_within_window`,
    - `free_edit_consumed_exactly_once_and_protection_fee_isolated_from_spendable_limit`,
    - `root_and_successor_verify_fees_dominate_work_cost` (`ROOT_VERIFY_FEE = 128` charged on SLH-DSA root/successor verifications).
- **Compact Votes, 25v Compact Recovery & `PFSOLRC2` Bridge (A):** Covered in Gaps **C-G1**, **FP-G1**, **BR-G2**, **BR-G3** above.
- **Latency/Jitter/Performance Benchmarks & Transport Hardening (C):** 6/12/16/25-machine WAN runs, persistent links, `#605` streaming JSON kind read, `#603` challenge-response hello handshake *(note: if `#603` challenge-response hello is later expanded into a full authenticated key-exchange protocol, consider a small protocol-handshake model or Tamarin/ProVerif check)*.

#### Near-Term Readiness Gates (`README.md`) → **(A) `navcoin-vault` + (B-High) `cobalt-governance`**
- **Scheduled FX Fix & Hyperliquid NAVCoin (A — `navcoin-vault/FxFix.lean`):** Covered in Gap **NV-G3**.
- **Cobalt Formal Studies (B-High — New `formal/lean/cobalt-governance/`):**
  - Directly fulfills the master `README.md` mainnet gate: *"Publish iterative Lean formal-verification studies and deep-dive blog posts on Cobalt."*
  - Models `crates/consensus_cobalt/src/` (`rbc_abba_mvba.rs`, `dabc_registry.rs`, `trust_graph_governance.rs`, `cobalt_cover_extractor.rs`):
    - `RbcAbbaMvba.lean`: `rbc_agreement_and_validity` (under $n \ge 3f+1$), `abba_binary_agreement_and_validity`, `mvba_external_validity_and_agreement`.
    - `TrustGraphCover.lean`: `quorum_slice_intersection_under_cover_bound`, `dabc_registry_transition_unique_per_epoch`, `cobalt_sole_registry_path_no_conflicting_validator_sets` (closing gate `Z1`).

---

## Section 3: Concrete CI Enforcement Specification (Anneal-Inspired TCB Hygiene)

`postfiatl1v2@769ccea4` already has an unusually strong starting CI harness (`.github/workflows/lean-formal-verification.yml` + `scripts/check-lean-formal-proofs`). Inspired by **Google Anneal's TCB hygiene** (minimizing the trusted computing base, preventing silent specification weakening, isolating metaprogramming/unsafe escapes, and mechanically linking specs to implementation behavior), we harden it from **8 existing gates** to **12 enforced gates**.

### 3.1 Existing 8 Gates (Keep & Enforce Strictly)
All already implemented in `scripts/check-lean-formal-proofs` for `formal/lean/*/`:
1. **Strict package layout:** Every `.lean` file under `formal/lean/` must belong to a declared package; no nested `lakefile.toml`, no executable `lakefile.lean`.
2. **Pinned toolchain & SHA-256 verification:** `lean-toolchain` pinned to `leanprover/lean4:v4.20.0`, tarball verified against `formal/lean/lean-release.sha256`.
3. **Restricted `lakefile.toml`:** Declarative keys only; zero `[[require]]` dependencies for no-Mathlib packages; `warningAsError = true`, `autoImplicit = false`.
4. **Comment/string-stripped source scan:** Rejects `sorry`, `sorryAx`, `admit`, `axiom`, `native_decide`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`, `debug.*`, `elab`, `macro`, `syntax`, `run_cmd`/`run_elab`/`run_meta`/`run_tac`, `#eval`, `initialize`, `addDecl`/`addAndCompile`, and external imports outside `Init`.
5. **Strict compilation:** `lake build --wfail` over **all** modules (including modules not imported by the package root).
6. **Whole-environment axiom audit:** Every theorem and non-codegen user declaration may depend **only** on `{propext, Classical.choice, Quot.sound}`; zero `sorryAx`, zero user axioms, zero `Lean.ofReduceBool`/`Lean.trustCompiler`; compiler IR axioms (`lcProof`, `lcUnreachable`, `lcErased`) restricted solely to compiler-generated auxiliary closures that no theorem or user definition depends on.
7. **Independent kernel replay (`lean4checker`):** Pinned `lean4checker v4.20.0` (`aeaca0f1...`, verified via `formal/lean/lean4checker.sha256`) replays every `.olean` module through a fresh Lean kernel.
8. **Statement & transitive-definition SHA-256 manifest + self-test:** Every theorem's canonical kernel type AND every transitively referenced package-local definition/structure/inductive is pinned by SHA-256 in `lean-check.toml`; `scripts/check-lean-formal-proofs --self-test` injects violations into temporary copies and asserts every gate rejects them.

### 3.2 Four New Anneal-Inspired TCB Hygiene Gates to Add

| Gate | Name | Mechanism | Failure Policy |
| --- | --- | --- | --- |
| **Gate 9** | **Enable `PFSH02` in CI (Separate Cached Mathlib Job)** | Remove the blind CI blindspot on `PFSH02`: add a dedicated `lean-pfsh02` workflow job pinned to `formal/lean/lake-manifest.json` + `lake exe cache get`, running `lake build PFSH02 --wfail`, whole-package axiom audit (strictly `{propext, Classical.choice, Quot.sound}`, zero `sorryAx`, zero custom axioms), `lean4checker` replay of all `PFSH02.*` modules, and `formal/lean/PFSH02/lean-check.toml` theorem-fingerprint pinning. Keep the core `lean-models` job Mathlib-free (`<5 min` runtime). | Blocking on PRs touching `formal/lean/PFSH02/**` or `crates/privacy_binius*/**`; nightly on `main`. |
| **Gate 10** | **Zero-Allowlist Lock & `CODEOWNERS` Spec-Tamper Guard** | Enforce `allow = []` by default in `lean-check.toml` (any non-empty `[[allow]]` requires an explicit `@postfiatorg/formal-verification-reviewers` approval). Add `.github/CODEOWNERS` entries for `formal/lean/*/lean-check.toml`, `scripts/check-lean-formal-proofs`, and `.github/workflows/lean-formal-verification.yml` so an agent/author **cannot silently weaken a theorem statement and regenerate its SHA-256 manifest** without formal-review sign-off (mirroring Anneal's separation between proof-authoring and spec-review). | Blocking branch-protection rule on `main`. |
| **Gate 11** | **Rust / Solidity ↔ Lean Differential Conformance Vectors** | Close the *"hand-written model is not mechanically linked to Rust/Solidity"* gap! Extend each package's `Main.lean` executable (`--emit-vectors` / `--check-vectors <json>`) to consume/emit canonical JSON test vectors checked directly inside `cargo test` and `forge test`:<br>• `navcoin-vault`: 120 exact-atom `NavFeeScheduleV1` + `MarketPolicy` vectors<br>• `fastpay-v3`: recovery reveal/cancel + `#604` compact binary round-trip + `fastpay_minimum_fee_atoms` vectors<br>• `consensus-v2`: `CompactVoteSet` encode/decode/refusal + `highestTimeoutQcFixed` vectors<br>• `bridge-finality`: `#530` Foundry fixture public values + `PFSOLRC2` Solana deposit vectors<br>• `root-accounts-option-d`: `SpendingMeter` + `EverydayEpoch` + `DepositWitness` vectors | Blocking in `rust-ci.yml` + `lean-formal-verification.yml` whenever vectors or modeled files change. |
| **Gate 12** | **Modeled-Source Drift Manifest (`[sources]` in `lean-check.toml`)** | Add a `[sources]` table to each `lean-check.toml` pinning the git blob SHA-256 (or reviewed commit) of the exact Rust/Solidity source files each Lean package models (e.g., `crates/execution/src/root_accounts.rs`, `crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol`). Add a lightweight CI step (`scripts/check-lean-source-drift`) that runs on **every PR touching modeled `crates/` or `solana/` paths**: prints a clear PR summary listing which Lean models drifted, requires either a model update OR an explicit `lean-drift-reviewed: <reason>` trailer before cutting a release / activation height. | Advisory check on normal PRs; **blocking on release tags & consensus activation-height PRs**. |

### 3.3 Proposed GitHub Actions Workflow Topology

```yaml
# .github/workflows/lean-formal-verification.yml (hardened)
jobs:
  lean-models:            # Fast (<5m), no Mathlib: all formal/lean/*/ packages (existing 4 + new suites)
                          # Runs Gates 1–8 + Gate 10 (allow=[] check) + --self-test
  lean-pfsh02-mathlib:    # Cached Mathlib v4.20.0 olean job: builds PFSH02, audits axioms,
                          # runs lean4checker on PFSH02.*, verifies PFSH02/lean-check.toml (Gate 9)
  lean-rust-conformance:  # Runs Lean executables to check shared JSON vectors against Rust/Foundry (Gate 11)
  lean-source-drift:      # Lightweight (<10s) check on PRs touching modeled crates/ or solana/ files (Gate 12)
```

*(Long-term Phase 4 R&D: evaluate **Charon + Aeneas** or **Anneal-style Rust-to-Lean extraction** for pure, allocation-light Rust kernels — specifically `crates/execution/src/market_policy.rs`, `crates/types/src/compact_vote.rs`, `SpendingMeter` in `crates/types/src/root_accounts.rs`, and `NavFeeScheduleV1` math — to upgrade from differential-vector conformance to mechanical code-to-proof refinement.)*

---

## Section 4: Ordered Execution Roadmap & Effort Estimates

Estimates assume parallel agent-assisted Lean 4 proof engineering + human/independent formal review (1 **eng-day** ≈ 1 focused day of proof authoring + review + manifest pinning + differential vector wiring).

### Phase 0 — Hygiene, CI Hardening & Repo Consolidation *(3–4 eng-days)*
*Unblocks every subsequent phase and eliminates silent blindspots before writing new proofs.*

| Step | Deliverable | Target Files | Effort | Dependencies |
| --- | --- | --- | --- | --- |
| **0.1** | Retire stale `/home/postfiat/repos/postfiat-lean` split-brain; standardize all work in `postfiatl1v2/formal/lean/`. | `formal/lean/` | 0.5d | None |
| **0.2** | Implement CI **Gate 9** (`lean-pfsh02-mathlib` job + `PFSH02/lean-check.toml`), **Gate 10** (`CODEOWNERS` + `allow = []` guard), and **Gate 12** (`[sources]` drift manifest). | `.github/workflows/lean-formal-verification.yml`, `scripts/check-lean-formal-proofs`, `.github/CODEOWNERS` | 2d | 0.1 |
| **0.3** | Add **Gate 11** JSON differential vector harness scaffolding to `Main.lean` of all 4 existing suites. | `formal/lean/*/Main.lean` | 1d | 0.1 |

### Phase 1 — Mainnet-Reset / First-Block P0 Proofs *(16–22 eng-days, parallelizable across 4 lanes)*
*Directly gates the Option D chain reset (Pillar 12), 25-validator scaling (Pillar 11), and live bridge deploys (`#530`, `#571`, `#586`, `#608`).*

| Step | Suite (Action) | Scope & Key Theorems | Effort | Dependencies |
| --- | --- | --- | --- | --- |
| **1.1** | **`root-accounts-option-d`** *(New, B-Critical)* | Option D SLH-DSA root + ML-DSA-87 / SLH-DSA-SHAKE-256s everyday accounts (`#556/#567/#568`): `AddressDomainSeparation.lean`, `AppointmentLifecycle.lean`, `SpendingGuard.lean` (~18 theorems + Rust vectors). | 5–6d | Phase 0 |
| **1.2** | **`bridge-finality`** *(Update, A)* | Re-align `VerifierV2.lean` with `#530` (`checkpointAuthority` chaining, `activeReceipt`, 11 bindings); add `GuestTransitionSpec.lean` (`#586` genesis-authenticated compact height, `#608` strict single-registry-update payload); extend `SolanaBridge.lean` (`#571` `PFSOLRC2` 32B Option D gate, superseded/multi-route, Train A aggregated holds). | 4–6d | Phase 0 |
| **1.3** | **`consensus-v2`** *(Update, A)* | Add `CompactVotes.lean` (`#547/#579`), `CommitteeTransition.lean` (`#386/#401/#568`), `BlockClock.lean` (`#371` late votes & strict monotonic time); prove quorum-only QC safety (Pillar 12). | 4–5d | Phase 0 |
| **1.4** | **`fastpay-v3`** *(Update, A)* | Add `CompactRecovery.lean` (`#604` 25v/64-input binary expand injectivity & 131 KB bound), `VoteOrderAndLimits.lean` (`#601` vote-perm rollback/replay + 65,536 fence limit), `CommitteeLocks.lean` (`#365/#389` proving `HonestVoteAttestLock`), `OptionDFastPay.lean`, `FeesAndConservation.lean` (Train A `fastpay_fee_v1`). | 4–5d | Phase 0; `#601`/`#604` merge |

### Phase 2 — Keyed Ledger, Train A & Train B Consensus State Machines *(16–21 eng-days, parallelizable across 4 lanes)*
*Covers every newly merged Train A L1 state machine (`asset_gate`, NFT tombstones), keyed-ledger concurrency (`#593/#602/#613`), and Train B (`identity_set`, `NavFeeScheduleV1`, Credentials).*

| Step | Suite (Action) | Scope & Key Theorems | Effort | Dependencies |
| --- | --- | --- | --- | --- |
| **2.1** | **`keyed-ledger`** *(New, B-High)* | `StateRootParity.lean` (`#554/#565` keyed vs full-ledger replay parity, checkpoint+WAL recovery) & `LockOrdering.lean` (`#593/#595/#596/#602/#613` deadlock-freedom over `{RedbWriterLease, CommitLock, CheckpointBarrier, BlockReadLock}` + sidecar generation monotonicity). | 4–5d | Phase 0 |
| **2.2** | **`asset-gate-credentials`** *(New, B-High)* | Pillar 8 M1–M3: `AssetGate.lean` (6-path bypass closure, 9-path single gate, Return-only liveness, one-way permissionless lock), `HoldsAndClawback.lean` (aggregated holds, bounded 64-item clawback, DEX anti-poisoning), `Credentials.lean` (delegated 0-PFT accept, renewal overwrite, `RevokeHolderPermit`). | 5–6d | Phase 0; Train B spec freeze |
| **2.3** | **`navcoin-vault`** *(Update, A)* | Pillar 7 M1–M2 + Near-Term FX Fix + 100B PFT bounds: `FeeSchedule.lean` (`u256` fee/HWM/dilution math verified against 120 vectors, 7d notice, non-issuer attestor, unclaimed bucket), `BoundedArithmetic.lean` (`u64`/`u128`/`u256` no-overflow at $10^{17}$ atoms), `CoupledTransitions.lean`, `FxFix.lean`. | 4–5d | Phase 0; PR `#293`/`#294` |
| **2.4** | **`identity-registry`** *(New, B-High)* | Pillar 6 M2: `Uniqueness.lean` (5 global uniqueness bijections, custom-domain isolation) & `AntiHijack.lean` (`compromised` npub tombstone, dual-consent `rotate_account`, 30d validator cooldown, 2-of-3 cold registrar 7d timelock, non-deadlocking BIP-340 kill-switch). | 3–5d | Phase 0; Train B `identity_set` |

### Phase 3 — Shielded Pool Accounting, Cobalt Studies & Medium-Priority L1 Suites *(11–16 eng-days)*
*Closes the remaining mainnet readiness gates (Cobalt Lean studies, PFSH03 pool accounting, NFT tombstones, validator lifecycle).*

| Step | Suite (Action) | Scope & Key Theorems | Effort | Dependencies |
| --- | --- | --- | --- | --- |
| **3.1** | **`cobalt-governance`** *(New, B-High)* | Mainnet readiness gate (`README.md`): `RbcAbbaMvba.lean` (RBC/ABBA/MVBA safety & validity) + `TrustGraphCover.lean` (cover-bound quorum intersection, DABC unique registry transition per epoch — Gate `Z1`). | 5–7d | Phase 0 |
| **3.2** | **`PFSH02`** *(Update, A)* | Pillar 5 M2/M5: `PoolAccounting.lean` (per-asset `PFT`/`pfUSDC` conservation, beta TVL cap exit-liveness, exit-freeze auto-expiry) + `LightClientQuorum.lean` + ML-DSA-87 margin update if adopted. | 2–3d | Step 0.2 |
| **3.3** | **`nft-tombstones`** *(New, B-Medium)* | Pillar 4 M1: `KeyedMigration.lean` (`Vec` → `nfts_by_id` parity) + `TombstoneSafety.lean` (permanent `used_nft_serials`, bit-63 serial disjointness, `ISSUER_BURNABLE=false`, permanent-lock spam rejection). | 2–3d | Phase 0 |
| **3.4** | **`validator-lifecycle`** *(New, B-Medium)* | Pillar 3 M2/M5: `AdmissionPolicy.lean` (2-seat correlated cap, BFT ratification) + `UptimeGrace.lean` (Day-0 ramp-in, 3-day fast recovery, stale-feed safety, 2-of-3 observer uniqueness). | 2–3d | Phase 0 |

### Phase 4 — Direct Rust-to-Lean Extraction Pilot *(Optional / Post-Launch R&D, 8–12 eng-days)*
- Pilot **Charon + Aeneas** (or Anneal-style extraction) on the 4 purest, highest-value Rust financial/codec kernels (`market_policy.rs`, `NavFeeScheduleV1` math, `compact_vote.rs`, `SpendingMeter`) to eliminate hand-translation risk completely where it matters most.

### Total Effort Summary

| Phase | Suites Touched / Added | Estimated Effort | Wall-Clock (4 Parallel Lanes) | Launch Gate Alignment |
| --- | --- | --- | --- | --- |
| **Phase 0** | CI + `PFSH02` CI + Vector Harness | 3.5 eng-days | ~2 days | Prerequisite |
| **Phase 1** | `root-accounts-option-d` (new) + `bridge-finality`, `consensus-v2`, `fastpay-v3` (updates) | 17–22 eng-days | ~1.5 weeks | **Option D Chain Reset + 25v + Bridge Deploy** |
| **Phase 2** | `keyed-ledger`, `asset-gate-credentials`, `identity-registry` (new) + `navcoin-vault` (update) | 16–21 eng-days | ~1.5 weeks | **Train A / Train B Rollout & Keyed Storage** |
| **Phase 3** | `cobalt-governance`, `nft-tombstones`, `validator-lifecycle` (new) + `PFSH02` (update) | 11–16 eng-days | ~1 week | **Mainnet Readiness & Public Blog Studies** |
| **Total (Phases 0–3)** | **5 existing updated + 7 new suites (12 total)** | **~48–62 eng-days** | **~4–5 weeks** | Full L1 Formal Verification Coverage |
