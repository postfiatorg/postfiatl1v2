# Consensus and Governance v1

## Plain-English summary

- **What is safe today:** Once two-round consensus is active, a block becomes final only after five of six validators approve it in both voting rounds in one view (the two groups of five can differ), preventing conflicting finalized blocks while fewer than a third are faulty, honest safety state persists across restarts, and signatures stay unforgeable. Nodes also verify execution, storage, clock, and commit consistency before accepting a block. On November 30, six Foundation-run devnet-2 validators reported the same height-2059 tip on an older release, and Cobalt—the ratification mode for formal validator-roster changes—earlier approved a live key rotation at height 924 under existing trust rules.
- **What is broken or open:** That observed devnet-2 release lacks two merged high-severity fixes: without the governance supermajority gate, one active validator can meet a declared quorum of one for plain amendments or Foundation key rotations lacking a higher minimum, unsigned dry runs pass, and pending Foundation updates can stack; without the timeout-merge fix, split first-round certificates tying at the highest rank seen so far for one block can stall view change. In current source, live Cobalt checks existing trust rules and the proposed graph's digest without verifying proposed-graph safety, and an older Foundation-authorized amendment can still reset the validator list to synthetic numbered IDs wherever other admission checks permit. Current source also hardcodes the retired signature scheme, omits incoming-key proof of possession and cross-validator key uniqueness, and lacks usable compact-certificate bridge proofs, new-key bridge verification, and bridge proofs across scheduled Foundation or Cobalt-approved roster changes.
- **What must be done for the new chain:** The founder decided to freeze devnet-2 and port the node to a new genesis with corrected supply, keyed storage, compact votes, and multi-scheme keys while keeping FastPay, bridges, Foundation governance, and Cobalt intact. Before launch, the port must enable the governance supermajority and timeout-merge fixes at block one, drop the numbered-ID validator amendment, move voting, governance, Cobalt, and bridge proofs off the retired scheme, finish compact and roster-change bridge verification (including rebuilding the withdrawal proof program and key), and check Cobalt's compressed certificate size against certificate, batch, and frame limits.
- **What the founder must choose:** Five launch choices remain open: starting block one in Foundation or Cobalt mode; offline key custody if an independent hash-based governance quorum is adopted; omitting the redundant ordinary block certificate; enabling block timestamps and idle heartbeat blocks from block one; and forbidding a finality vote in a view after timing out. The founder must also decide whether to require live safety checks on proposed Cobalt trust graphs before launch, confirm the pending ruling that a certified FastPay order survives an account key replacement or spending-guard change, and settle remaining chain parameters (including stateful voting keys after measurement).

## How to read this document

- **Founder / decision-maker:** Plain-English summary, **Choices for the founder**, and **Section 5.1**.
- **Protocol / port engineer:** **Limits (L1–L11)**, **Sections 2–3** (rules and worked examples), and **Section 5.2**.
- **Auditor / verifier:** **Findings (F1–F13)**, **Section 4** (dated fleet records), and **Sections 6–7** (proof boundary, code index, and check commands).

## Limits that apply throughout

These eleven single-topic limits apply across the spec; rules, tables, and findings cite them by label (`L1–L11`).

- **L1. Source pin versus observed fleet and custody (`F1`, `F2`).** Code claims refer to `public/main` at `26e68ab6f` (identical to `3e0eeaffd` outside six CI workflow files). On 2026-11-30, all six Foundation-administered validators on `postfiat-wan-devnet-2` reported `v0.5.0-devnet2` at height `2059` with software key files (no HSM custody recorded), lacking later `F1`/`F2`, pacemaker, clock, transport, read-reuse, and compact-vote changes; that fleet read did not verify block signatures, and a separate 2026-11-30 read-server observation reached height `2130` without attesting all six binaries. These dated reads establish neither subsequent deployments nor outside-validator admission.
- **L2. Pre-gate Foundation governance quorum exceptions (`F1`, `G3`, `G4`).** Below `governance_bft_quorum_v1_activation_height`, a plain amendment or Foundation validator-key rotation can pass with one signature where no action-specific minimum applies. PQ rehearsal fee, fee withdrawal, and exit freeze already require a supermajority, as does the PQ rehearsal amendment while its fee schedule is in force; exit freeze can require more, and external-lane, Solana exit, and FastPay committee actions follow their own rules. Below that gate, `verify_signed_governance_batch` also accepts unsigned `governance_agent_dry_runs` and stacked pending Foundation registry updates.
- **L3. Cobalt live scope and height-924 boundary (`F3`, `F4`, `F8`, `F13`).** Live Cobalt governs only formal validator registry updates (`F8`), never orders or finalizes blocks, and leaves ordinary rules and `validator_set` on Foundation authorization (`L4`; handoffs follow `G2`, pre-gate dry runs follow `L2`). At height `924` (2026-08-26) on `postfiat-wan-devnet-2`, Cobalt checked approval under existing trust rules without establishing proposed-graph safety (`F3`). Live admission never calls `abba_common_coin` or the `G11` offline tools; the advisory sidecar can supply signed contributions without controlling admission (`F4`, `F13`).
- **L4. Legacy `validator_set` shortcut and Solana exit interlock (`F6`, `G1`, `G8`).** Plain amendment `GOVERNANCE_KIND_VALIDATOR_SET` (`"validator_set"`) routes through Foundation authorization in either mode (`F6`), setting `active_validator_count = n`, clearing `active_validators`, and falling back to synthetic numbered IDs `validator-0..validator-(n-1)` wherever other admission checks—such as the Solana exit interlock (`verify_rotation_interlock`, `G8`)—permit it.
- **L5. Hardcoded `ML-DSA-65` (`F11`, `C2`, `G2`, `G3`, `G5`, `G8`).** Consensus v2, Cobalt, governance authorizations, and the validator registry hardcode `ML-DSA-65`.
- **L6. Three retained block vote sets (`F11`, `C4`, `C12`, `CG3`).** With Consensus v2 active, the node retains three block vote sets—ordinary block votes (`certificate`), Prepare votes (`prepare_qc`), and Precommit votes (`precommit_qc`)—storing legacy vote lists before compact activation.
- **L7. Compact vote-set encoding and `1,024`-validator codec ceiling (`F11`, `C12`).** From `compact_vote_activation_height`, the node stores each compact vote set (`CompactVoteSet`, binary `54 + k * (5 + sig_len)` bytes) as base64 in JSON across all five slots (block certificates, Prepare and Precommit QCs, timeout certificates, and proposal signatures), and the compact codec accepts `1` through `1,024` validators (`COMPACT_VOTE_SET_MAX_COMMITTEE = 1024`).
- **L8. Bridge proof compact-certificate gap (`F11`, `C12`).** The PFT lane withdrawal verifier reads the compact activation height in Rust source, but the packaged proof program still expects legacy certificates and needs a rebuilt program and matching verifier key. PFT lane checkpoint, pfUSDC, and both PFTL Uniswap proof versions also need source changes for compact certificates, and every bridge path needs new-voting-key support.
- **L9. Bridge proof committee-change and rotation gap (`F9`, `F12`, `C11`, `C12`).** For an earlier block, the shared bridge verifier checks the Precommit certificate, header, and parent link, plus the old committee's authorization under that proof version's epoch rule (`F9`) on committee change. Because it requires a Foundation roster change to be signed, included, and activated at the same height—whereas the node also permits approval in an earlier block—the bridge port must cover scheduled Foundation changes and Cobalt-approved changes such as the height-`924` rotation; no bridge proof path crosses a Cobalt-approved rotation (`F12`).
- **L10. Formal proof boundary (`formal/lean/consensus-v2`).** `formal/lean/consensus-v2` is hand-written (not extracted from Rust). It proves agreement at a height under its assumptions, does not prove end-to-end network liveness (which also requires responsive, reachable validators, proposal-body availability, and delays within capped deadlines), and omits `crates/consensus_cobalt`, cryptography/hashing, networking, pacemaker timers, disk/WAL/storage restarts, `block_clock`, committee changes, and activation-height switches.
- **L11. Document scope and unbuilt proposals.** Section 4 dates deployment observations; Findings, Choices, and Section 5 also cover proposed or unfinished work. Nothing in Section 5 is built unless explicitly attributed to `26e68ab6f`. Optional implementations under "Companion-spec proposals" in Section 5.2 are unbuilt in `crates/node/src` at the pin and become launch requirements only if selected.

## Findings and open items

Verified against `public/main` (`26e68ab6f`); code locations are indexed in Section 7.

| ID | Severity | Finding | Status at `26e68ab6f` | Refs |
|---|---|---|---|---|
| **F1** | **High** | Pre-gate Foundation governance lets one active validator meet a declared quorum of one for plain amendments or Foundation key rotations without an action-specific minimum, accepts unsigned dry runs, and allows stacked pending Foundation registry updates (L2). | Fixed behind `governance_bft_quorum_v1_activation_height` (PRs #386, #401; absent from `v0.5.0-devnet2`, L1); port sets `1` in new genesis (Section 5.2). | `G3`, `G4`, L2 |
| **F2** | **High** | `Strict` rejects a Timeout Certificate when distinct Prepare QCs tie at the highest rank seen so far—even for one block and even before a higher rank—which can stall view change (Example 1.2). | Fixed behind `consensus_v2_timeout_qc_merge_activation_height` (`MergeSameBlock`, PR #367; absent from `v0.5.0-devnet2`, L1); port sets `1` in new genesis (Section 5.2). | `C6`, L1 |
| **F3** | **High** | Live Cobalt verifies the current trust graph and registry binding, then checks only the proposed graph's digest and transition ID without verifying safety (`G6`). | **Open**; founder decision below (**Choices for the founder**). | `G6`, L3 |
| **F4** | **Medium** | Cobalt contributors sign all eight stages synchronously with a common stage signer set (`52` sigs, `357.6` KiB at h924, Example 2.2); live verification skips `abba_common_coin` (which rejects both live sources), and the shadow beacon is unwired. | **Open**. | `G5`, `G7`, L3 |
| **F5** | **Medium** | Validator admission and key rotation omit incoming-key proof of possession (key PoP) and cross-ID public-key uniqueness. | **Open**. | `G8` |
| **F6** | **Medium** | Foundation authorization can still admit `validator_set` in either mode where other checks permit, falling back to synthetic numbered IDs (L4). | **Open** (decided to drop on new devnet, Section 5.1). | `G1`, `G8`, L4 |
| **F7** | **Medium** | `validator-signer` excludes governance and Cobalt contexts, requiring validator key files or local Cobalt keys. | **Open**. | `G12` |
| **F8** | **Medium** | In Cobalt mode (`authority_mode = 1`), Cobalt governs only formal `validator_registry_updates`, leaving ordinary rules and `validator_set` on Foundation authorization (L3, L4). | **Open** (scope limit). | `G1`, L3 |
| **F9** | **Medium** | Consensus v2 uses 1-based epochs (`1 + applied_updates`) while Foundation governance uses 0-based (`applied_updates`), splitting bridge-proof expectations (L9). | **Open**. | `C11`, L9 |
| **F10** | **Medium** | Same-view timeout-then-precommit remains permitted (issue #375), costing one extra view in the tested `n = 4` schedule (Example 1.2). | **Open** (`CG5`). | `C7` |
| **F11** | **Medium** | Hardcoded `ML-DSA-65` (L5), three block vote sets (L6), `1–1,024` compact ceiling (L7), and unfinished bridge compact/new-key support (L8). | Compact codec wired (#547); `ML-DSA-87`/`SLH-DSA`, bridge compact proofs, and 3rd-set removal (`CG3`) **open**. | `C12`, L5–L8 |
| **F12** | **Medium** | Empty-graph checks reject commits relying on local disk QCs (`C12`), and bridge verifiers cannot cross scheduled Foundation or Cobalt-approved roster changes (L9). | **Open**. | `C12`, L9 |
| **F13** | **Low** | Advisory sidecar runs outside `validator_loop` (`G10`), and `G11` modules have no live consensus or governance callers. | **Open** (scope limit). | `G10`, `G11`, L3 |

### Open workstreams

1. **Required port work (Section 5.2):** Set `governance_bft_quorum_v1_activation_height = 1` (`F1`) and `consensus_v2_timeout_qc_merge_activation_height = 1` (`F2`) in the new genesis; drop `GOVERNANCE_KIND_VALIDATOR_SET` (`F6`, L4); port voting, registry, governance, Cobalt, and bridge proofs off `ML-DSA-65` (L5); finish bridge compact and roster-change proofs (L8, L9); measure Cobalt's certificate and update sizes (`Example 2.2`).
2. **Optional follow-on work and companion-spec proposals (L11):** Live `abba_common_coin` (`F4`), governance/Cobalt signing outside hot key files (`F7`), and Section 5.2 companion-spec proposals.
3. **Open founder decisions and pending ruling (below):** Choices `CG1–CG5`, live proposed-graph safety verification (`F3`), the manager's pending FastPay ruling (NOT YET CONFIRMED BY THE FOUNDER), and remaining parameters.

## Choices for the founder

None of the choices below are decided by this specification.

| Choice | Option A | Option B | Trade-off and recommendation |
|---|---|---|---|
| **CG1. Initial authority mode at block 1** | **Foundation mode (`authority_mode = 0`),** with Cobalt handoff and updates ported off `ML-DSA-65` and ready to activate. | **Cobalt mode (`authority_mode = 1`),** establishing initial transition, trust graph, and lock at genesis. | Both keep Foundation governance and a working Cobalt path (nothing removed or postponed). Option A avoids genesis-bootstrap transition/graph/lock state while keeping roster updates under Foundation mode until handoff. **Recommendation: Option A.** |
| **CG2. Governance quorum custody (if `signatures-multischeme-v1.md`'s independent quorum is adopted)** | **Dedicated offline `SLH-DSA-SHA2-256s` signer set** (e.g., `3-of-5` or `4-of-5`; `87.3–116.4` KiB raw), separate from validator voting keys. | **Validator-operator set** (`floor(2n/3) + 1` over separate `SLH-DSA-SHA2-256s` governance keys, never reusing emergency voting keys; `494.6` KiB raw at `n = 25`). | Option A keeps raw signature bytes fixed as `n` grows, but concentrates governance in a smaller named set (distinct keys alone do not establish independent custody without a custody plan). **Recommendation: Option A** (only with distinct custodians). |
| **CG3. Omit or keep legacy `BlockCertificate` (L6)** | **Omit `BlockCertificate`** (SBK1, `block-and-vote-format-v1.md`): view-0 commits carry proposal plus Prepare/Precommit QCs; later views add the preceding Timeout Certificate and any referenced Prepare QCs. | **Keep `BlockCertificate`** (3 compact sets per block, matching `#547` at `26e68ab6f`). The extra `ML-DSA-87` set adds `23,214` raw bytes at `(6, 5)` and `78,798` at `(25, 17)` (Example 1.3). | Option A drops one vote set per block, at the cost of updating verifiers and consumers reading `BlockHeader.certificate`. **Recommendation: Option A.** |
| **CG4. Enable `block_clock` and/or `heartbeat_block` from height 1** | **Enable both at height 1** (default 5-minute heartbeat, 30-second late-vote window). | **Enable one or neither:** `block_clock` alone timestamps blocks without idle blocks; `heartbeat_block` alone emits empty idle blocks without timestamps; neither disables both. Both fields are genesis-only at `26e68ab6f`. | `block_clock` buys monotonic timestamps, on-chain late attendance (`block_attendance`), and drift warnings (`>= 5_000` ms), at the cost of extra header/certificate bytes (`time_and_late_votes_root`, up to `max(n - q, 1) * 64` late votes) and keeping clocks within `10_000` ms future drift (`C10`). `heartbeat_block` buys 5-minute idle blocks—advancing height and carrying late votes—at the cost of steady idle certificate storage/bandwidth; omitting it saves idle storage while still permitting operator governance batches and required locked reproposals (`C9`). **Recommendation: Option A** (each setting can be chosen independently). |
| **CG5. Close issue #375 (`F10`, forbid same-view Precommit after Timeout)** | **Forbid same-view Precommit after Timeout** (`round > highest_timeout_round` in `authorize_consensus_v2_precommit_vote`, matching `BugHunt.lean` `bug2_strict_timeout_blocks_post_timeout_precommit`). | **Keep current behavior** (`round >= highest_timeout_round`, allowing the `n = 4` next-view stall in `C7`). | Option A modifies a tested safety-state transition before launch, but removes the post-timeout locking race where a validator that timed out with `high_qc = None` locks on a delayed Prepare QC and stalls view `v + 1` (`C7`, Example 1.2). It blocks only fresh Precommits after timeout; an existing Precommit quorum still finalizes and verifies. **Recommendation: Option A.** |
| **F3. Live proposed-graph safety check (`G6`)** | **Wire `verify_cobalt_safety_witness` into live Cobalt admission** (`verify_cobalt_validator_trust_update`) before turning on Cobalt mode (`authority_mode = 1`). | **Keep digest-only checking** (`validate_validator_registry_update_trust_graph_binding`) at launch and rely on off-chain graph review. | Because live admission checks only the proposed graph's 96-hex digest and transition ID without inspecting the proposed `TrustGraph` or verifying honest quorum overlap with the current cover (`G6`), Option B lets an approved update commit a malformed or unsafe `new_trust_graph_root`, whereas Option A carries the proposed graph on the update and wires the existing library verifier. **Author's recommendation (for the founder to decide): Option A** before enabling Cobalt mode (`authority_mode = 1`). |

### Pending manager ruling: FastPay at an account key change (NOT YET CONFIRMED BY THE FOUNDER)

- *"FastPay and a key change: a FastPay order certified while the sender's everyday key was valid stays good after the sender replaces the key or turns on a guard. A key change stops new orders under the old key; it never voids a certified one."* This follows the founder's rule that an ordinary account behaves exactly as today, and is **NOT YET CONFIRMED BY THE FOUNDER**.
- It is safe for a user's key replacement or guard change provided six conditions hold in the code: (1) kept record of past keys with height ranges; (2) vote-time check against the current key only; (3) settle-time check against the order's key epoch with `valid_from` below the change height; (4) coins follow the account's current key; (5) exact settlement window; and (6) the rule stops when governance retires a whole scheme. Retirement of a whole signature scheme is a separate case.

### Other open founder items

- The founder decided to measure LMS and XMSS for validator voting. Whether to adopt either scheme remains open, along with the general chain hash, default guard amount, size caps and whole-state commitment cadence.

---

## 1. Scope and metadata

| Field | Value |
|---|---|
| Document scope | `public/main` at `26e68ab6f0f387aa942153bcd24c776d02d29384` (L1, L11) |
| Recorded fleet baseline | Dated repo records only: `v0.5.0-devnet2` (`9f04bf2a22c7b0e74ce927d20c91e9d18def6c16`) across six validators on `postfiat-wan-devnet-2` at height `2059` (2026-11-30; L1); Cobalt last verified at height `924` (2026-08-26; L3) |
| SuperStructure box | `consensus` ([component.toml](../../superstructure/consensus/component.toml)) |
| Code covered | `crates/ordering_fast`, `crates/consensus_cobalt`, `crates/cobalt_decision_oracle`, `crates/pfusdc_proofs/src/lib.rs`, `crates/types/src/{block_clock_types.rs, compact_vote.rs, core_chain.rs, shielded_bridge_governance.rs}`, `crates/node/src/{block_clock.rs, block_replay_wallet.rs, block_vote_records.rs, cobalt_*.rs, consensus_artifacts.rs, consensus_artifacts_compact.rs, consensus_v2_*.rs, execution_actions.rs, governance.rs, solana_exit_governance.rs, storage_commit.rs, storage_vote_guard.rs, transport_runtime.rs, validator_catch_up.rs, validator_loop.rs, validator_signer*.rs, vote_locks.rs}` |
| Formal proofs | `formal/lean/consensus-v2` (136 pinned theorems, 229 definitions in `lean-check.toml`; L10, Section 6) |

The `consensus` component covers two subsystems that do not share a consensus loop:

1. **Part 1 — Block ordering and finality (Section 2):** Consensus v2, double-sign locks, pacemaker, and block clock.
2. **Part 2 — Cobalt and on-chain governance (Section 3):** Off-chain authorization of roster changes and amendments, ordering in `batch_kind = "governance"` blocks, live/replay signature checks (`G9`), and scheduled activation.

---

## 2. Part 1 — Block ordering and finality (Consensus v2, block clock, and pacemaker)

Consensus v2 orders one block per height `h >= 1` once active, using a two-phase BFT loop over a sorted validator committee:

```mermaid
flowchart LR
    P["Leader(h, v)<br/>ConsensusV2Proposal"] --> PV["Prepare Votes<br/>(>= q = floor(2n/3)+1)"]
    PV --> PQC["Prepare QC<br/>(authorizes Precommit)"]
    PQC --> PCV["Precommit Votes<br/>(>= q; authorizing records durable lock & high_qc)"]
    PCV --> PCQC["Precommit QC<br/>(protocol finality boundary; block admit also checks BlockCertificate)"]
    P -. "view timeout" .-> TV["Timeout Votes<br/>(carry durable high_qc)"]
    TV --> TC["Timeout Certificate<br/>(>= q, Strict or MergeSameBlock)"]
    TC --> Next["Leader(h, v+1)<br/>reproposes high_qc block or fresh block"]
```

### Network, fault, and synchrony assumptions

- **Safety (agreement):** Holds asynchronously (arbitrary delay, loss, duplication, reordering) whenever at most `f = floor((n - 1) / 3)` validators are Byzantine, honest validators persist safety state without rollback, and honest ML-DSA-65 signatures remain unforgeable. Once five of six validators precommit a block, no competing block can finalize at that height while fewer than a third are faulty.
- **Liveness (progress):** Not proved end-to-end in Lean (L10). `MergeSameBlock` fixes the `Strict` same-block timeout tie (`C6`, Example 1.2). Progress still requires responsive validators (`>= q`, at most `f` faulty), proposal bodies for locked reproposals, valid timeout certificates for view advance, and timely authenticated links within the capped view timeouts (`C9`; an arbitrary eventual delay bound need not fit that cap).

### Numbered rules (Part 1)

#### C1. Active committee, fault bound, quorum, and deterministic leader rotation
- **Rule:** `ConsensusV2ValidatorSet::try_new` sorts active validators lexicographically by UTF-8 `validator_id`, requires `n >= 1`, sets fault bound `f = (n - 1) / 3` (integer floor) and quorum `q = (2 * n) / 3 + 1`, and assigns sole proposer `sorted_validators[((h % n) + (v % n)) % n]` for `(h, v)`.
- **Edge cases:** `validate_text` rejects duplicate IDs, blank IDs, control characters, IDs over 256 bytes, and non-`1,952`-byte hex keys. Lexicographic UTF-8 sort puts `"validator-10"` before `"validator-2"` for unpadded IDs.
- **Enforced by:** `bft_fault_tolerance` (`crates/ordering_fast/src/lib.rs:338`), `bft_quorum_threshold` (`:345`), `leader_for_view` (`:355`), `ConsensusV2ValidatorSet::try_new` (`crates/ordering_fast/src/consensus_v2.rs:72`), `validate_text` (`:1827`).
- **Verified by:** Rust: `computes_supermajority_quorum_thresholds`, `canonicalizes_validator_set_and_rotates_leaders` (`crates/ordering_fast/src/lib.rs:2286, 2302`), `exhaustive_quorum_model_covers_n4_and_n6` (`crates/ordering_fast/src/consensus_v2/tests.rs:607`). Lean: `ConsensusV2.bft_quorum_intersection_honest`, `ConsensusV2.bft_quorum_eq_n_sub_f`.

#### C2. Domain separation and hardcoded ML-DSA-65 signatures
- **Rule:** Every Consensus v2 artifact binds `ConsensusV2Domain` (`chain_id`, `genesis_hash`, `protocol_version`, `committee_epoch`, `committee_root`) and requires `ML-DSA-65` (`1,952`-byte keys, `3,309`-byte signatures; L5) under distinct FIPS 204 contexts: Proposal (`postfiat-l1-v2/consensus-proposal/v2`), Prepare/Precommit (`postfiat-l1-v2/consensus-vote/v2`), Timeout (`postfiat-l1-v2/consensus-timeout-vote/v2`). `ConsensusV2BlockRef` binds `height`, `parent_block_id`, `payload_hash`, `state_root`, and optional `bridge_exit_root`, `pftl_uniswap_receipt_root`, `external_lane_export_root`, and `time_and_late_votes_root` across five versioned hash-domain tags.
- **Edge cases:** Foreign algorithm IDs are refused. `batch_kind` and `batch_id` bind via `payload_hash` (`batch_archive_payload_hash`), not separate fields of `ConsensusV2BlockRef`. Late attendance votes bypass `ConsensusV2Domain`, signing `postfiat.block_attendance_vote.v1` (`BLOCK_ATTENDANCE_MESSAGE_DOMAIN`) as the first message field under `postfiat-l1-v2/block-attendance/v1` (`BLOCK_ATTENDANCE_SIGNATURE_CONTEXT`; `C10`).
- **Enforced by:** `CONSENSUS_V2_PROPOSAL_CONTEXT`..`CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT` (`crates/ordering_fast/src/consensus_v2.rs:25-27`), `consensus_v2_domain` (`:185`), `consensus_v2_block_ref_with_time_and_late_votes_root` (`:292-358`), `validate_signature_shape` (`:1424`), `verify_signature` (`:1448`); `batch_archive_payload_hash` (`crates/node/src/storage_commit.rs:3463-3493`).
- **Verified by:** Rust: `r7_legacy_signature_shape_refuses_a_foreign_algorithm_identifier`, `canonical_v2_artifacts_bind_domain_committee_round_block_phase_and_signer`, `consensus_v2_commit_must_bind_the_exact_bridge_exit_root`, `consensus_v2_signatures_bind_the_exact_pftl_uniswap_receipt_root` (`crates/ordering_fast/src/consensus_v2/tests.rs:39, 352, 148, 182`).

#### C3. Proposal validation and locked-block reproposal across view changes
- **Rule:** A proposal at `(h, v)` must match `domain` and be signed by `leader_for_view(committee, h, v)`. At view `0`, `valid_qc` and `timeout_certificate_id` must be `None` with no Timeout Certificate. At `v >= 1`, the proposal must supply and name a verified `Precommit`-phase Timeout Certificate for `(h, v - 1)` and match its `high_qc` (including `None`), with any nonempty reference resolving to a verified Prepare QC for the proposed block.
- **Edge cases:** `timeout_certificate.round.view.checked_add(1) == Some(proposal.round.view)` rejects a `u64::MAX` timeout as a predecessor, while a `u64::MAX` proposal can still follow `u64::MAX - 1`.
- **Enforced by:** `verify_consensus_v2_proposal` (`crates/ordering_fast/src/consensus_v2.rs:502`), `verify_consensus_v2_proposal_evidence` (`:571-630`), `consensus_v2_required_reproposal` (`crates/node/src/consensus_v2_finality.rs:129`).
- **Verified by:** Rust: `consensus_v2_proposal_rejects_exhausted_timeout_view_without_overflow`, `consensus_v2_max_view_timeout_property_rejects_all_successor_proposals`, `failed_proposer_advances_and_commits_for_n4_and_n6_with_restart_safe_locks` (`crates/ordering_fast/src/consensus_v2/tests.rs:53, 100, 622`). Lean: `ConsensusV2.verifyProposal_validQc_spec`.

#### C4. Consensus v2 activation, two-phase QCs, and finality versus block admission
- **Rule:** Consensus v2 applies from `consensus_v2_activation_height`. `Prepare` and `Precommit` QCs require `>= q` valid signatures from strictly sorted unique active members for exact `(domain, round, phase, block)`. A non-nil `Precommit` QC establishes protocol finality (`consensus_v2_commit_from_precommit_qc`); admitting a block requires both its ordinary `BlockCertificate` (L6) and a matching `ConsensusV2Commit` (proposal, matching non-nil `prepare_qc` and `precommit_qc` at `(height, view, block)`, `timeout_certificate` at `view >= 1`, and any `prior_qcs`), plus execution, header, and certificate checks.
- **Edge cases:** Below activation, earlier block-certificate rules apply and an attached Consensus v2 commit is refused. At most `n` `prior_qcs` (`commit.prior_qcs.len() <= n`) are allowed, all `Prepare` QCs from earlier views at the same height.
- **Enforced by:** `certify_consensus_v2_votes` (`crates/ordering_fast/src/consensus_v2.rs:663`), `verify_consensus_v2_qc` (`:712`), `consensus_v2_commit_from_precommit_qc` (`:1190`), `verify_consensus_v2_commit` (`:1207`); `consensus_v2_active_at` (`crates/node/src/consensus_v2_finality.rs:34`), `verify_consensus_v2_finality_requirement` (`:449-487`); `crates/node/src/block_replay_wallet.rs:348-420`.
- **Verified by:** Rust: `durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary`, `adversarial_delay_loss_duplication_reorder_partition_byzantine_and_restart_are_safe_n4_n6` (`crates/ordering_fast/src/consensus_v2/tests.rs:495, 731`), `four_nodes_require_prepare_and_precommit_qcs_for_exact_block` (`crates/node/src/consensus_v2_finality.rs:633`). Lean: `ConsensusV2.bft_commit_agreement`, `ConsensusV2.bft_verifyCommit_agreement`, `ConsensusV2.cross_view_no_conflicting_prepare_qc`.

#### C5. Durable safety state, Precommit locking, cross-phase monotone floor, and proposal locks
- **Rule:** Before releasing a fresh Prepare, Precommit, or Timeout signature, a validator takes an exclusive per-height file guard (`with_safety_guard`), checks durable `ConsensusV2SafetyState`, and atomically writes and syncs the update first. Fresh votes enforce strict per-phase advance (`round > highest_<phase>_round`) and a shared cross-phase floor (`round >= max(highest_prepare_round, highest_precommit_round, highest_timeout_round)`). A validator takes `locked_qc` and updates `high_qc` on **authorizing a Precommit** for a verified non-nil Prepare QC (`authorize_consensus_v2_precommit_vote`); preparing a conflicting proposal requires a strictly higher-ranked `valid_qc` and keeps the durable lock. Proposal voting also takes a durable slot lock (`reserve_block_proposal_vote_lock`).
- **Edge cases:** Observing or storing a Prepare QC does not take `locked_qc`. Retrying the same timeout round via `consensus_v2_timeout_vote_once` can return the persisted vote without signing again. Honest timeouts report durable `high_qc`, while verifiers check the reference against the QC graph without seeing private state. `reserve_block_proposal_vote_lock` blocks same-view equivocation while allowing a higher view after timeout once Consensus v2 is active.
- **Enforced by:** `verify_consensus_v2_timeout_vote` (`crates/ordering_fast/src/consensus_v2.rs:870`), `authorize_consensus_v2_timeout_vote` (`:1020`), `authorize_consensus_v2_prepare_vote` (`:1067`), `authorize_consensus_v2_precommit_vote` (`:1134-1188`), `require_consensus_v2_monotone_round` (`:1389`); `create_consensus_v2_precommit_vote` (`crates/node/src/consensus_v2_finality.rs:274-301`); `persist_consensus_v2_prepare_authorization_with` (`crates/node/src/consensus_v2_store.rs:249`), `persist_consensus_v2_precommit_authorization_with` (`:297`), `consensus_v2_timeout_vote_once` (`:764`), `with_safety_guard` (`:943`); `reserve_block_proposal_vote_lock` (`crates/node/src/vote_locks.rs:84`).
- **Verified by:** Rust: `every_phase_rejects_a_round_below_any_persisted_phase`, `same_view_phase_progression_and_historical_verification_remain_valid`, `delayed_certificate_quorum_schedules_preserve_unique_commit_for_n4_and_n6` (`crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs:31, 116, 193`), `prepare_authorization_is_persisted_before_duplicate_or_conflicting_vote` (`crates/node/src/consensus_v2_store.rs:1044`), `delayed_precommit_is_rejected_after_preparing_a_newer_view`, `snapshot_restore_preserves_the_cross_phase_signing_floor` (`crates/node/src/consensus_v2_delayed_certificate_tests.rs:179, 241`), `activated_consensus_v2_lock_rejects_same_view_equivocation_but_allows_timeout_view`, `burn5_directory_sync_failure_blocks_new_and_retried_reservations` (`crates/node/src/vote_locks.rs:1000, 866`). Lean: `ConsensusV2.HonestStep.preserves`, `ConsensusV2.honest_prepare_unique`, `ConsensusV2.honest_precommit_unique`, `ConsensusV2.honest_timeout_unique`, `ConsensusV2.trace_monotone_le`.

#### C6. Timeout-QC selection: `Strict` (`v0.5.0-devnet2`) vs `MergeSameBlock` (activation-gated)
- **Rule:** Timeout votes may cite a verified Prepare QC at the same height and no later view resolving in the QC graph; `consensus_v2_timeout_qc_merge_activation_height` picks how `high_qc` is derived. Below activation (`Strict`, in `v0.5.0-devnet2`, L1), `highest_timeout_qc_strict` scans in order and rejects if two votes cite distinct `certificate_id`s at the highest `(height, view, phase)` rank seen so far—even for the same block and even before a higher rank (`F2`, Example 1.2). From activation (`MergeSameBlock`, PR #367), `highest_timeout_qc_merge_same_block` finds the global max rank in two passes, picks the lexicographically smallest `certificate_id` (order-independent) when all top-rank QCs certify the same `block`, and rejects if they certify different blocks.
- **Edge cases:** `Strict` can progress normally, but same-block subset ties stall every timeout quorum in Example 1.2. The shared bridge verifier starts with an empty QC graph and applies `MergeSameBlock` at every height for the target block ([consensus-v2-timeout-qc-merge.md](../runbooks/consensus-v2-timeout-qc-merge.md), Step 2; `C12`, L9), whereas node checks use the chain's configured activation height.
- **Enforced by:** `ConsensusV2TimeoutQcRule::at_height` (`crates/ordering_fast/src/consensus_v2.rs:1722`), `CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS` (`:1733`), `highest_timeout_qc` (`:1735`), `highest_timeout_qc_strict` (`:1747-1766`), `highest_timeout_qc_merge_same_block` (`:1771-1801`), `certify_consensus_v2_timeouts` (`:803`), `verify_consensus_v2_timeout_certificate` (`:905`); `live_consensus_v2_timeout_qc_merge_activation_height` (`crates/node/src/consensus_v2_store.rs:127`); `verify_finalized_ancestry_block`, `verify_finalized_block` (`crates/pfusdc_proofs/src/lib.rs:331-385, 423-461, 494-529`).
- **Verified by:** Rust: `rule_switches_exactly_at_the_activation_height`, `strict_rule_equals_release_and_merge_rule_extends_it_on_random_vote_sets`, `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4`, `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n6`, `certificates_the_release_accepts_are_unchanged_by_activation` (`crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:163, 195, 296, 345, 478`), `timeout_certificate_merges_distinct_signer_subset_prepare_qcs_for_same_block` (`crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs:279`). Lean: `ConsensusV2.bug1_both_prepare_qcs_valid`, `ConsensusV2.bug1_every_quorum_deadlocks_highestTimeoutQc`, `ConsensusV2.bug1_fixed_succeeds_every_quorum`, `ConsensusV2.highestTimeoutQcFixed_perm`, `ConsensusV2.highestTimeoutQcFixed_ok_of_authentic_prepare_qcs`, `ConsensusV2.verifyTimeoutCertificate_ok_of_authentic_votes`.

#### C7. Same-view timeout-then-precommit permission (issue #375)
- **Rule:** Because `require_consensus_v2_monotone_round` checks `round >= highest_timeout_round` and `authorize_consensus_v2_precommit_vote` requires only `round > highest_precommit_round`, a validator that timed out at `(h, v)` holding no QC can still authorize a `Precommit` and lock on block `A` in `(h, v)` (`F10`, `CG5`).
- **Edge cases:** After a QC-less view-`v` timeout, that validator refuses a valid fresh view-`(v + 1)` proposal `B`. Safety holds; the tested `n = 4` schedule (`timeout_then_same_view_precommit_costs_one_view_then_commits_n4`, Example 1.2) loses one view before committing `A` in `v + 2` (illustrative, not a general round bound).
- **Enforced by:** `authorize_consensus_v2_precommit_vote` (`crates/ordering_fast/src/consensus_v2.rs:1134`), `require_consensus_v2_monotone_round` (`:1389`).
- **Verified by:** Rust: `timeout_then_same_view_precommit_costs_one_view_then_commits_n4` (`crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:533`). Lean: `ConsensusV2.bug2_timeout_then_precommit_same_view_allowed`, `ConsensusV2.bug2_timeout_then_precommit_stalls_next_view`.

#### C8. Pre-vote storage guard and separate `validator-signer` process
- **Rule:** From `storage_commitment_activation_height`, before signing any proposal or vote the node runs `require_unambiguous_storage_for_vote` on the active backend: JSONL checks tip height, ordered-history count, replicated state root, and `validator_registry.json`; transactional `redb` checks tip metadata (chain/genesis domain, scheduled activation height, prior full verification, finalized height) and current `ledger`, `governance`, `shielded`, `bridge`, and `validator_registry` state plus non-conflict between cached and durable vote-parent ledgers (`#540`). Separately, the optional `validator-signer` daemon enforces an independent durable double-sign guard over a Unix socket (`0o700` state dir, chain/genesis binding, cross-phase regression check, refillable round-advance allowance, poison-on-write-failure).
- **Edge cases:** The guard branches on the active backend rather than comparing two live stores. In `redb` mode it checks the stored parent block and last ordered batch only when expected parent height exceeds history base. It checks caller-supplied parent hash against finalized metadata (or JSONL tip) when given: v2 proposals pass a hash (`consensus_v2_finality.rs:46`), while Prepare, Precommit, and Timeout pass only height (`:228, 280, 310`). In `validator-signer`, `SignerGuard::reserve` guards consensus rounds, `reserve_fastpay` FastPay, and `reserve_fastswap` FastSwap (`validator_signer.rs:549-572`); transport auth, Task Node binding, and attendance take no consensus round slot (attendance still checks exact chain/genesis/validator format).
- **Enforced by:** `require_unambiguous_storage_for_vote` (`crates/node/src/storage_vote_guard.rs:15-133`; JSONL `:36-61`, `redb` `:64-132`, history base `:88-109`, cached ledger `:110-118`; called at `crates/node/src/consensus_v2_finality.rs:46, 228, 280, 310`); `crates/node/src/validator_signer.rs`, `validator_signer_guard.rs`, `validator_signer_key_for_context` (`crates/node/src/validator_signer.rs:121`), signer dispatch (`:549-572`), `SignerGuard::reserve` (`crates/node/src/validator_signer_guard.rs:700`).
- **Verified by:** Rust: `ambiguous_active_transactional_state_blocks_vote_without_mutation` (`crates/node/src/tests/replicated_state_activation.rs:2433`), `guard_persists_before_signing_and_refuses_conflict_after_restart`, `guard_refuses_a_vote_below_a_round_another_phase_signed`, `guard_poisoned_after_a_failed_durable_write_never_authorizes_a_signature`, `one_far_future_request_is_refused_and_the_allowance_refills`, `a_failed_disk_sync_refuses_and_signs_nothing` (`crates/node/src/validator_signer_guard/tests.rs:75, 592, 206, 716, 791`).

#### C9. Validator loop pacemaker, heartbeat blocks, load backoff, and transport limits (absent from `v0.5.0-devnet2`)
- **Rule:** `transport-validator-node` runs `validator_loop` to share mempool transactions, originate transparent and empty heartbeat batches, and drive view timeouts from `DEFAULT_VIEW_TIMEOUT_MS = 30_000` ms, doubling (`min(base * 2^min(view, 16), max)`) up to `DEFAULT_MAX_VIEW_TIMEOUT_MS = 300_000` ms. Expiry emits a timeout vote while view advance requires a valid timeout certificate; a prepared validator may wait one extra interval. When enabled, heartbeats fire after `DEFAULT_HEARTBEAT_INTERVAL_MS = 300_000` ms without a block; `effective_batch_limits` backs off fresh-batch limits while keeping pending transactions, and `quorum_early_full_propagation` advances once a quorum holds blocks.
- **Edge cases:** Operators originate new governance batches outside the public mempool; `find_reproposal_batch` reproposes stored batches with original `batch_kind` (including `"governance"`) only when fixed by a timeout QC. An idle validator (empty mempool, no required reproposal, no heartbeat due) leaves its local timer idle yet still advances on a valid peer timeout certificate. Running loops accept a fresh heartbeat Prepare vote after `295_000` ms at the default interval (`heartbeat_prepare_min_interval_ms`, subtracting `min(interval / 10, 5_000)` ms on local monotonic time)—local policy only, skipped for precommits, locked reproposals, replay, and catch-up. Timeout-vote memory caps at `MAX_TIMEOUT_VIEWS_HELD = 64` and `MAX_TIMEOUT_VIEW_LOOKAHEAD = 64`. `effective_batch_limits` divides by `2^min(max(view, consecutive_failures), 16)`, rounds down, and floors at `1`. A lagging node is stranded only when nothing applied, `>= f + 1` active peers report a higher tip without its next block, and `<= f` failed with other errors. Since PR #492 (`ed1ec35fb`), the normal transport idle deadline is `min(10 s, request timeout)` with a `1`-millisecond floor, an ending service pass may close idle connections earlier, idle connections hold no in-flight slot, and caps are `256` open connections and `32` lingering refusals.
- **Enforced by:** `DEFAULT_HEARTBEAT_INTERVAL_MS` (`crates/node/src/validator_loop.rs:43`), `DEFAULT_VIEW_TIMEOUT_MS` (`:46`), `DEFAULT_MAX_VIEW_TIMEOUT_MS` (`:47`), `MAX_TIMEOUT_VIEWS_HELD` (`:85`), `MAX_TIMEOUT_VIEW_LOOKAHEAD` (`:87`), `validator_loop_view_timeout_ms` (`:176`), `effective_batch_limits` (`:204`, scaling `:202-215`), `heartbeat_prepare_min_interval_ms` (`:220`), `check_heartbeat_prepare_vote_allowed` (`:362`), prepared extra interval (`validator_loop.rs:1892-1913`), timeout-certificate view advance (`:2123-2135, 2168-2213`), `find_reproposal_batch` (`:2291`, lookup `validator_loop.rs:2291-2346`), `propose` (`:2379`), `quorum_early_full_propagation` (`:3134`); stranded check (`validator_catch_up.rs:1277-1385`); idle close (`transport_runtime.rs:1558-1575`, pass end `:1580-1605`); connection caps (`main_parts/cli_dispatch.rs:356-368, 380-385`).
- **Verified by:** Rust: `validator_loop_skips_a_dead_proposer_on_its_own_timers` (`#[ignore]`; Section 7), `idle_chain_without_heartbeat_activation_never_changes_round`, `round_deadlines_scale_with_view_and_batch_limits_shrink_with_failures`, `voter_rejects_too_early_heartbeat_prepare_vote_and_allows_after_interval`, `dos_hardening_unverified_cert_fair_queue_vote_eviction_and_artifact_pruning` (`crates/node/src/validator_loop_tests.rs:870, 1178, 1763, 2242, 1931`).

#### C10. Block clock, late attendance votes, and operator observation (genesis-only; absent from `v0.5.0-devnet2`)
- **Rule:** From `block_clock_activation_height` (genesis-only, `>= consensus_v2_activation_height`), every block carries `block_time_ms >= 1` strictly greater than its timed parent's timestamp, and voters reject `block_time_ms > local_now + 10_000` ms (`BLOCK_TIME_MAX_FUTURE_DRIFT_MS`, saturating). Any member of the voted block's committee can sign a `LateBlockVote` over `(chain_id, genesis_hash, block_height, block_id, validator)` using `C2`'s attendance domain and context; a carrier at `h > voted_height` may include it once if `1 <= h - voted_height <= 64` (`LATE_VOTE_MAX_SPAN_BLOCKS`) and **either** `h - voted_height <= f + 1` for the **voted** committee (`late_vote_carrier_blocks`) **or** `carrier_time_ms - voted_time_ms <= late_vote_window_ms` (default `30_000` ms, max `600_000` ms). Each carrier holds at most `max(n - q, 1) * 64` late votes (`max_late_votes_per_block`) using the **carrier** committee, ordered strictly by `(voted_height, historical committee index)`, binding `block_time_ms` and `late_votes` in `time_and_late_votes_root` as attendance evidence only (never altering finality or quorum).
- **Edge cases:** `validate_block_clock_presence` rejects `0` with no `< u64::MAX` check; replay ignores wall clock; `status` warns when local time lags tip by `>= 5_000` ms (`CLOCK_BEHIND_WARNING_MS`). Both voted block and carrier must be at or after activation; once historical membership, signature, block identity, window, ordering, and duplicate checks pass, inclusion does not depend on which certificate signers a node saw. Operator tools (non-consensus): `postfiat-node block-attendance --from-height 924 --to-height 924` (syntax example; unset in devnet-2 genesis, Section 4) and RPC `block_attendance` (requiring a starting height) classify each member as `in_certificate`, `late_on_chain`, `pending`, or `absent` (counting certificate signers once, excluding `pending` from the denominator). Proposers write local `block_vote_records`; consensus never reads them and write failures never affect finality.
- **Enforced by:** `BLOCK_TIME_MAX_FUTURE_DRIFT_MS`..`BLOCK_ATTENDANCE_MESSAGE_DOMAIN` (`crates/types/src/block_clock_types.rs:31-47`; signing message `block_clock_types.rs:44-47, 64-79`), `block_attendance_vote_message` (`:64`), `late_vote_carrier_blocks` (`:91`), `max_late_votes_per_block` (`:128`), `block_time_and_late_votes_root` (`:136`); `CLOCK_BEHIND_WARNING_MS` (`crates/node/src/block_clock.rs:49`), `validate_block_clock_presence` (`:64`), `counted_in_certificate` (`:86`), `check_attendance_vote` (`:284`; inclusion `block_clock.rs:284-303, 414-450`, activation `block_clock.rs:422`), `validate_block_clock_rules` (`:350`), `validate_proposal_block_clock` (`:484`), `validate_certified_block_clock` (`:553`), `validate_replayed_block_clock` (`:596`), `block_attendance` (`:1203`; classifier `block_clock.rs:1113-1325`, range `block_clock.rs:1203-1227`); CLI/RPC (`main_parts/cli_dispatch_parts/group_04.rs:2002-2016`, `rpc_dispatch.rs:310-323`); local records (`crates/node/src/block_vote_records.rs:1-13`).
- **Verified by:** Rust: `a_block_time_must_follow_its_parent_and_not_run_ahead_of_the_voter`, `the_block_clock_needs_consensus_v2_and_follows_its_activation_height`, `a_late_vote_counts_in_the_f_plus_one_next_blocks_or_within_the_time_window`, `no_late_vote_is_carried_more_than_64_blocks_after_its_block`, `a_late_vote_is_carried_once_and_only_when_it_is_real`, `the_cap_scales_with_the_validators_outside_a_quorum`, `a_rotation_or_removal_after_a_block_costs_nobody_its_late_vote`, `the_vote_root_binds_the_time_and_every_late_vote`, `the_clock_warning_starts_five_seconds_behind_the_chain` (`crates/node/src/block_clock_tests.rs:178, 211, 246, 287, 325, 417, 490, 572, 613`), `heartbeat_blocks_compose_with_block_clock_pre_and_post_activation_and_reject_tampered_clock` (`crates/node/src/validator_loop_tests.rs:2520`).

#### C11. Committee epoch, validator-update activation boundary, and fast-lane coupling
- **Rule:** A Foundation registry update may be recorded before `activation_height = H`, while a Cobalt update must be included at `H`. In both modes, the old committee certifies `H`, committing `H` applies due updates (`live_validator_registry_after_due_updates`), and updated membership (`governance.active_validators`, via `update.activation_height < block_height`) or replacement keys first certify `H + 1`. Consensus v2 `committee_epoch` is **1-based** (`1 + count(update.activation_height < block_height)`), while Foundation governance uses **0-based** epochs (`F9`).
- **Edge cases:** `rotate_key` skips the `active_validators` list change while its replacement key first certifies `H + 1`. For bridge proofs, the older path expects the 1-based epoch in Foundation authorizations whereas v2 PFTL Uniswap expects one less (`F9`, L9). The active registry supplies vote targets and owned-lane/FastSwap control signers, while a separately installed FastPay recovery committee keeps its own epoch and keys until its next scheduled epoch activates ([governance-bft-quorum-v1-activation.md](../runbooks/governance-bft-quorum-v1-activation.md), [fastpay-committee-next-epoch.md](../runbooks/fastpay-committee-next-epoch.md)).
- **Enforced by:** `live_consensus_v2_context` (`crates/node/src/consensus_v2_store.rs:37`, epoch `:70`), Cobalt same-height check (`cobalt_handoff.rs:454`), `crates/node/src/block_replay_wallet.rs:372-385`, `activate_validator_registry_updates_for_height` (`crates/node/src/block_replay_wallet.rs:1497, 1585-1587`; `rotate_key` skip `block_replay_wallet.rs:1585-1587, 1937-1941`), `live_validator_registry_after_due_updates` (`:1688-1721`), `validator_set_state_for_block` (`:1754`), `activate_due_validator_registry_updates_from` (`:1908, 1931-1957`).
- **Verified by:** Rust: `consensus_v2_genesis_and_topology_share_exact_activation_domain` (`crates/node/src/consensus_v2_store.rs:1007`), `validator_registry_for_committed_block_skips_unreflected_future_and_checkpoint_updates` (`crates/node/src/tests/governance_bft_quorum.rs:1342`), `superseded_registry_rotation_history_continues_to_next_certified_height` (`crates/node/src/tests/validator_registry_continuation_tests.rs:141`).

#### C12. Height-gated compact consensus certificates (`#547`), local QC-graph lookup, and bridge-proof limits
- **Rule:** Genesis can set `compact_vote_activation_height` (positive and `>= consensus_v2_activation_height`, PR #547). From activation, compact sets replace legacy lists across all five slots (timeout certificates carry parallel `vote_high_qcs`; proposals carry `signature_set`), resolving historical committees (`committee_for_vote_height`, `vote_context_at`) and refusing format mismatches (L5–L7). Full block-log replay, activated compact transport checks (`check_transport_certificate_file`), checkpoint checks, and the shared bridge verifier start with an empty QC graph (`ConsensusV2QcGraph::default()`), using only `prior_qcs` (`F12`, L8, L9).
- **Edge cases:** `Genesis::validate` requires `consensus_v2_activation_height = 1` when `compact_vote_activation_height = 1`. Live apply (`verify_consensus_v2_commit_for_block`), alternate-certificate checks (`verify_consensus_v2_already_applied_certificate`), and processed swap finality (`bin/pftl_swapd.rs:996-1009`) can supplement from local QC files via `read_consensus_v2_qc_graph_for_proposal`; bundles relying on local disk QCs fail empty-graph checks (`F12`). For bridge `MergeSameBlock` behavior, see `C6`.
- **Enforced by:** `Genesis::compact_votes_at` (`crates/types/src/core_chain.rs:474, 562-569, 587-596`), `Genesis::validate` (`core_chain.rs:562-569, 587-596`), `compact_vote_set_len` (`crates/types/src/compact_vote.rs:19-22, 82, 191-203, 248-249, 280`), `COMPACT_VOTE_SET_MAX_COMMITTEE` (`compact_vote.rs:22, 195, 280`), `ConsensusV2ValidatorSet::{compact_at, check_compact, resolve_signature, set_proposal_signature}` (`crates/ordering_fast/src/consensus_v2/compact.rs:15, 38, 57, 68`), `block_votes_for_height`, `resolve_block_votes`, `committee_for_vote_height`, `check_transport_certificate`, `check_transport_certificate_file` (`crates/node/src/consensus_artifacts_compact.rs:8, 15-31, 34, 41-54, 131, 240, 247-319`), `verify_consensus_v2_commit_for_block` (`consensus_v2_finality.rs:415-436`), `verify_consensus_v2_already_applied_certificate` (`block_finality.rs:3820, 3892-3906`), `block_replay_wallet.rs:399-409`, `batch_snapshot.rs:1688-1694`, `bin/pftl_swapd.rs:996-1009`, `read_consensus_v2_qc_graph_for_proposal` (`crates/node/src/consensus_v2_store.rs:657-677`), shared bridge verifier (`crates/pfusdc_proofs/src/lib.rs:234-249, 331-385, 423-461, 494-529, 613-655, 685-724`).
- **Verified by:** Rust: `compact_quorum_uses_the_height_and_the_certifying_key`, `compact_qc_and_timeout_ids_match_section_4_6`, `compact_view_change_preserves_the_signed_high_qc` (`crates/ordering_fast/src/consensus_v2/tests.rs:893, 962, 1037`), `block_id_vector_including_a_fastpay_effect` (`crates/node/src/consensus_artifacts_compact.rs:349`), `compact_certificates_cross_activation_and_restore_from_snapshot` (`crates/node/src/validator_loop_tests.rs:5100`, `#[ignore]`), `targeted_qc_graph_loader_ignores_thousands_of_unrelated_history_files`, `targeted_qc_graph_loader_fails_closed_on_tampered_swapped_corrupt_and_invalid_qcs`, `a_timeout_certificate_carries_each_distinct_qc_its_votes_name` (`crates/node/src/consensus_v2_store.rs:1504, 1586, 1431`).

### Part 1 Formal Proof Coverage

Code, Rust tests, and theorem names are listed under `C1–C12`; `formal/lean/consensus-v2` coverage (L10):

| Rules | Lean status |
|---|---|
| C1, C3, C4, C5, C6, C7 | Modeled (theorems listed under each rule and Section 6) |
| C2 | Not modeled (signatures abstracted) |
| C8, C9, C10, C11, C12 | Not modeled |

### Part 1 Worked Examples (computed from the code)

#### Example 1.1 — Quorum, honest overlap, lexicographic leader rotation, and late-vote bounds
Computed from `bft_fault_tolerance`, `bft_quorum_threshold`, `leader_for_view`, `late_vote_carrier_blocks`, and `max_late_votes_per_block` over unpadded IDs `validator-0..validator-(n-1)` sorted lexicographically by UTF-8 (`ConsensusV2ValidatorSet::try_new`, C1):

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

*Lexicographic sort note:* For `n >= 11` with unpadded IDs, `"validator-10"` sorts before `"validator-2"`, giving `validator-6` at index `12` (`n = 16`), `validator-9` at index `24` (`n = 25`), and `validator-21` at index `14` (`n = 35`). On `postfiat-wan-devnet-2` (`n = 6`, `q = 5`), `((924 % 6) + (0 % 6)) % 6 = 0` (`validator-0`), matching `benchmarks/cobalt-adversarial-verification/e5/finality-history.json`, where `validator-0` proposed block `924` at view `0`.

#### Example 1.2 — `Strict` timeout-QC stall vs `MergeSameBlock` (`n = 4`) and issue #375 schedule
- **`Strict` stall (`v0.5.0-devnet2`, `C6`):** At `(h=1, v=0)` with `n = 4, q = 3`, leader `((1 % 4) + (0 % 4)) % 4 = 1` (`validator-1`) proposes block `42`, collects all four Prepare votes, builds two valid Prepare QCs at rank `(1, 0, Prepare)`—`QC_1` by `{0, 1, 2}` and `QC_2` by `{0, 1, 3}` (distinct `certificate_id`s)—sends `QC_1` to `{0, 2}` and `QC_2` to `{3}`, and stops. Honest `{0, 2}` and `{3}` must authorize Precommit on `QC_1` and `QC_2` before those view-0 Prepare QCs become their durable `high_qc`s (`consensus_v2.rs:1134-1187`). On timeout, the sole 3-of-4 quorum `{0, 2, 3}` cites both QCs; `highest_timeout_qc_strict` rejects it, blocking view-1 advance via that certificate. The height stalls if nobody assembles a view-0 commit, though the three honest Precommits can still finalize block `42` if collected (`consensus_v2_finality.rs:285-298`, `consensus_v2.rs:663-687, 1190-1205`). `MergeSameBlock` picks `min(QC_1.certificate_id, QC_2.certificate_id)` for block `42`, letting view `1` (`validator-2`) proceed.
- **Timeout-then-precommit (#375, `timeout_then_same_view_precommit_costs_one_view_then_commits_n4`, `timeout_qc_merge.rs:533-725`):** At `(h=1, v=0)` (`n = 4, q = 3`), all four prepare `A`, `{0, 1, 2}` time out with `high_qc = None` (forming a QC-less view-0 Timeout Certificate), and `{0, 1}` then receive the delayed Prepare QC and lock on `A` at view `0`. In view `1`, `{0, 1}` refuse fresh block `B`, leaving `{2, 3}` short (`2 < q = 3`). View `1` times out with `{0, 1}` citing `QC(A, view 0)`, so every 3-of-4 timeout quorum carries it and all four commit `A` in view `2`. (`BugHunt.lean:219` separately illustrates locked refusal of `B`.)

#### Example 1.3 — Pacemaker backoff and block-certificate versus `CompactVoteSet` sizes
- **Base view timeouts (`validator_loop_view_timeout_ms`, `C9`):** `view 0`: `30,000 ms` -> `view 1`: `60,000 ms` -> `view 2`: `120,000 ms` -> `view 3`: `240,000 ms` -> `view 4+`: `300,000 ms`.
- **Archived height-924 JSON (devnet-2, `n = 6`, `ML-DSA-65`):** `benchmarks/cobalt-adversarial-verification/e5/h924-block-certificate.json` is **`205,323` B (`200.5` KiB)** (three 6-signer sets — `certificate` without keys, `prepare_qc` and `precommit_qc` with keys — plus embedded proposal); `h924-block-proposal.json` is **`11,844` B (`11.6` KiB)**.
- **Raw `CompactVoteSet` sums alone** (`54 + k * (5 + sig_len)` B/set, excluding headers, payloads, timeouts, wrappers, and framing; `1 KiB = 1,024 B`, `1 MiB = 1,048,576 B`; JSON base64 expands ~4/3, L6, L7):

| Committee `(n, q)` | Scheme | 1 QC (`k = q`) raw | 3 QCs + 1 proposal raw (`26e68ab6f` shape) | 3 QCs + 1 proposal base64 (`26e68ab6f` JSON) | 2 QCs + 1 proposal raw (proposed SBK1, dropping `BlockCertificate`) |
|---|---|---:|---:|---:|---:|
| `(6, 5)` | `ML-DSA-65` | `16,624` B (`16.2` KiB) | `53,240` B (`52.0` KiB) | `70,996` B (`69.3` KiB) | `36,616` B (`35.8` KiB) |
| `(6, 5)` | `ML-DSA-87` | `23,214` B (`22.7` KiB) | `74,328` B (`72.6` KiB) | `99,104` B (`96.8` KiB) | `51,114` B (`49.9` KiB) |
| `(6, 5)` | `SLH-DSA-SHA2-256s` | `149,039` B (`145.5` KiB) | `476,968` B (`465.8` KiB) | `635,964` B (`621.1` KiB) | `327,929` B (`320.2` KiB) |
| `(16, 11)` | `ML-DSA-65` | `36,508` B (`35.7` KiB) | `112,892` B (`110.2` KiB) | `150,532` B (`147.0` KiB) | `76,384` B (`74.6` KiB) |
| `(16, 11)` | `ML-DSA-87` | `51,006` B (`49.8` KiB) | `157,704` B (`154.0` KiB) | `210,272` B (`205.3` KiB) | `106,698` B (`104.2` KiB) |
| `(16, 11)` | `SLH-DSA-SHA2-256s` | `327,821` B (`320.1` KiB) | `1,013,314` B (`989.6` KiB) | `1,351,092` B (`1.29` MiB) | `685,493` B (`669.4` KiB) |
| `(25, 17)` | `ML-DSA-65` | `56,392` B (`55.1` KiB) | `172,544` B (`168.5` KiB) | `230,068` B (`224.7` KiB) | `116,152` B (`113.4` KiB) |
| `(25, 17)` | `ML-DSA-87` | `78,798` B (`77.0` KiB) | `241,080` B (`235.4` KiB) | `321,440` B (`313.9` KiB) | `162,282` B (`158.5` KiB) |
| `(25, 17)` | `SLH-DSA-SHA2-256s` | `506,603` B (`494.7` KiB) | `1,549,660` B (`1.48` MiB) | `2,066,220` B (`1.97` MiB) | `1,043,057` B (`0.99` MiB) |

Neither `205,323` B nor a raw `CompactVoteSet` total such as `51,114` B by itself measures a full block, transport frame, or daily disk growth.

---

## 3. Part 2 — Cobalt and on-chain governance

Cobalt is **not** a block-finality protocol: Consensus v2 orders and finalizes blocks, while Cobalt is an optional ratification mode (`authority_mode = 1`) for **formal validator registry updates** (`admit`, `remove`, `suspend`, `reactivate`, `rotate_key`). Chain rules and `validator_set` stay under Foundation authorization in either mode (L3, L4).

### Governance state: on-chain vs advisory-only

| Store / file | Location | Enforced? | Contents |
|---|---|---|---|
| `GovernanceState` | Committed ledger (`redb` / `governance.json`) | **Yes** | `authority_mode` (`0` Foundation, `1` Cobalt), `active_validators`, `active_validator_count`, `amendments`, lifecycle records (`G9`), `validator_registry_updates`, `cobalt_authority_transitions` (`G2`), activation heights, pause flags, bridge/FastPay/FastSwap records |
| `validator_registry.json` | Node data dir (atomic on commit) | **Yes** | `ValidatorRegistryRecord` (`node_id`, `algorithm_id`, `public_key_hex`; `active` lives on `ValidatorRegistryEntry`). `validator_registry_root` hashes `(node_id, algorithm_id, public_key_hex)` (`storage_commit.rs:555`); `ConsensusV2ValidatorSet.committee_root` hashes `(validator_count, quorum, sorted (validator_id, public_key_hex))` (`consensus_v2.rs:91-98`) |
| `CobaltShadowService` (`state.json`, `protocol-history.jsonl`, `signer-private.json`) | Sidecar dir (`postfiat-cobalt-shadow`) | **No** (`G10`) | Advisory peer messages, local transcripts, parent-linked shadow history, beacon drafts (`G7`, `G10`) |

### Governance batch lifecycle

Operators originate governance batches outside the public RPC mempool (`C9`); `apply_amendment` is disabled and always errors.

1. **Draft and sign:** Operators build a `GovernanceActionBatch` carrying amendments, a `CobaltGovernanceAuthorityTransitionV1` (`create_cobalt_authority_transition`, `sign_cobalt_authority_transition`, `assemble_cobalt_authority_transition`, `create_cobalt_authority_transition_batch`; `cobalt_handoff_rehearsal` runs on a disposable clone only), or a `ValidatorRegistryUpdateRecord` (`G5`, `G7`), signing from validator key files or local Cobalt keys (`G12`).
2. **Order and apply:** Batches order in `batch_kind = "governance"` blocks under active certificate rules (`C4`) and apply locally via `apply_governance_batch` / `apply_governance_batch_with_replay` (not a transport vote collector).
3. **Verify on admission/replay:** Proposal, apply, and replay check `verify_rotation_interlock` (`G8`) separately from `verify_signed_governance_batch` (dispatching `verify_governance_authority_batch` and per-action checks on admission, and on replay per `G9`), while `verify_checker_activation` checks due/active scheduled changes before voting, committing, or replaying any batch kind.
4. **Execute and activate:** `execute_governance_batch_with_replay` runs the batch. Committed blocks emit a rejected receipt without mutating state when an ordinary amendment is paused, within `veto_until_height`, early (`block_height < amendment.activation_height`), or already applied; future inclusion height does not auto-queue, though an accepted amendment can set a future rule height. Handoffs activate at `activation_height == proposal_slot` (`G2`); roster updates follow `C11`.

- **Lifecycle code references:** `apply_amendment` (`crates/node/src/governance.rs:332`); transition builders (`governance.rs:340-513`); Consensus v2 block commit checks (`consensus_v2_finality.rs:449-487`, `block_replay_wallet.rs:348-412`); local apply (`governance.rs:2787-2796`); interlock call sites (`mempool_proposals.rs:4599`, `governance.rs:2863`, `block_replay_wallet.rs:3551`; `solana_exit_governance.rs:478-516`, `solana_exit_governance.rs:518-545`); signature dispatch (`crates/node/src/consensus_artifacts.rs:3737`, `crates/node/src/cobalt_handoff.rs:125`, replay `block_replay_wallet.rs:3549-3614`); batch execution (`crates/node/src/execution_actions.rs:1335`, rejected receipts `execution_actions.rs:1394-1500, 2861-2886`).

### Numbered rules (Part 2)

#### G1. Exclusive authority modes and Cobalt's validator-trust scope
- **Rule:** `GovernanceState.authority_mode` is `0` (`GOVERNANCE_AUTHORITY_MODE_FOUNDATION`, genesis default) or `1` (`GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED`); batches cannot mix modes. In mode `1`, formal `validator_registry_updates` authenticate via Cobalt (`authority_scope = "validator_trust_evolution_v1"`), while ordinary rules (plain amendments, parameterized bridge/egress/lane/Solana/PQ rules, FastSwap/FastPay bootstraps, storage commitments) and `validator_set` use Foundation authorization (`SignedGovernanceAuthorizationV2`) in either mode (L3, L4).
- **Edge cases:** The 37-name plain-amendment syntax whitelist includes `authority_mode`, but plain signed amendments cannot change `authority_mode` (mode switches require `G2`).
- **Enforced by:** `GOVERNANCE_AUTHORITY_MODE_FOUNDATION`, `GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED` (`crates/types/src/shielded_bridge_governance.rs:256-257`); `verify_governance_authority_batch` (`crates/node/src/cobalt_handoff.rs:125-205`), `verify_cobalt_scoped_governance_batch` (`:207`).
- **Verified by:** Rust: `authority_modes_are_exclusive_and_cobalt_scope_is_validator_trust_only` (`crates/node/src/cobalt_handoff.rs:1874`), `governance_bft_kind_list_matches_the_cobalt_whitelist` (`crates/node/src/tests/governance_bft_quorum.rs:211`).

#### G2. Authority handoff and forward-only rollback (`CobaltGovernanceAuthorityTransitionV1`)
- **Rule:** Switching modes (`activate_cobalt` or `rollback_to_foundation`) requires a standalone batch carrying one `CobaltGovernanceAuthorityTransitionV1` at `activation_height == proposal_slot`, binding `(chain_id, genesis_hash, from_authority_mode, to_authority_mode, old_registry_root, cobalt_registry_root, trust_graph_root, cobalt_lock_hash, previous_transition_id, amendment_sequence, activation_height, cobalt_protocol_version, authority_scope)`, matching the live registry root, and carrying `>= floor(2n/3) + 1` distinct active ML-DSA-65 approvals under `postfiat-l1-v2/cobalt-authority-transition/v1` (L5). Subsequent handoffs name `previous_transition_id`, strictly increase `activation_height` and `cobalt_protocol_version`, and set `amendment_sequence` to `highest_cobalt_amendment_sequence + 1` across committed handoffs and Cobalt roster updates.
- **Edge cases:** The first handoff requires nonzero `amendment_sequence` and `cobalt_protocol_version` and Foundation-to-Cobalt direction. `parent_lock_hash` and `trust_graph_root` start at the latest handoff and advance with Cobalt roster updates (`current_cobalt_authority_progress`), and `rollback_to_foundation` must match that exact current lock and root (e.g., `benchmarks/cobalt-adversarial-verification/e5/h920-transition.json` at height `920` has sequence `3` after the earlier activation and update).
- **Enforced by:** `COBALT_AUTHORITY_TRANSITION_SIGNATURE_CONTEXT_V1` (`crates/node/src/cobalt_handoff.rs:9`), `verify_cobalt_authority_transition` (`:224`), `verify_cobalt_authority_transition_binding` (`:384-437`), `apply_cobalt_authority_transition` (`:767`), `verify_transition_direction` (`:810-865`), `current_cobalt_authority_progress` (`:889-933`), `highest_cobalt_amendment_sequence` (`:935-949`).
- **Verified by:** Rust: `handoff_requires_distinct_mldsa65_quorum_approvals`, `transition_replay_and_non_forward_rollback_are_rejected`, `handoff_uses_the_consensus_ordered_governance_batch_and_committed_state_path`, `production_operator_lifecycle_emits_an_applicable_cobalt_handoff_batch` (`crates/node/src/cobalt_handoff.rs:1827, 2062, 2286, 2344`).

#### G3. Foundation-mode quorum rules: pre-gate exposure vs `governance_bft_quorum_v1`
- **Rule:** Foundation actions authenticate via `SignedGovernanceAuthorizationV2` (`postfiat-l1-v2/governance-authorization/v2`, ML-DSA-65, L5), binding typed action fields with `old_registry_root`, 0-based `committee_epoch`, `proposal_slot`, `expires_at_height`, `validator`, `vote_id`, `true`, and `algorithm_id`; each signer matches an accepting support vote at `proposal_slot` with `expires_at_height >= proposal_slot`. From `governance_bft_quorum_v1_activation_height` (PR #386; absent from `v0.5.0-devnet2`, L1), both declared `quorum` and distinct valid supporting signatures must reach `floor(2n/3) + 1`, signatures must cover `quorum`, and unsigned `governance_agent_dry_runs` are refused. Below that gate, `L2` applies (`F1`).
- **Edge cases:** There is no literal `action_id` field, and an undersized declared quorum stays invalid post-gate even with enough signatures. Action-specific rules can require more—including unanimity for specified Solana exit actions and elevated `pq_exit_freeze_quorum`. `verify_rotation_interlock` (`G8`) runs separately.
- **Enforced by:** `governance_bft_quorum_v1_active` (`crates/types/src/core_chain.rs:439`); `GOVERNANCE_AUTHORIZATION_SIGNATURE_CONTEXT_V2` (`crates/node/src/consensus_artifacts.rs:3350`), `verify_signed_governance_authorization_set` (`:3434-3518`), `verify_signed_governance_batch` (`:3737-3865`); `verify_rotation_interlock` (`crates/node/src/solana_exit_governance.rs:480`).
- **Verified by:** Rust: `governance_bft_every_plain_kind_needs_the_bft_quorum`, `governance_bft_one_validator_cannot_schedule_or_pull_activation_heights`, `governance_bft_one_validator_cannot_rotate_another_validators_key`, `governance_bft_refuses_unsigned_dry_run_records`, `governance_bft_init_from_genesis_file_enforces_gate_at_block_one` (`crates/node/src/tests/governance_bft_quorum.rs:230, 337, 424, 557, 891`).

#### G4. Single pending validator registry update guard (post-gate)
- **Rule:** From `governance_bft_quorum_v1_activation_height`, a batch carries at most **one** registry update, and none may be recorded while an earlier one has not activated (`activation_height >= block_height`). The node projects the update against the current registry, verifies `previous_registry_root`, the resulting registry, and `new_registry_root` (`gated_registry_update_refusal`), and enforces horizon `GOVERNANCE_BFT_REGISTRY_UPDATE_HORIZON_BLOCKS = 100_000` blocks.
- **Edge cases:** Pending updates cannot be cancelled and hold the slot through activation. Below the gate, Foundation updates may stack (L2); Cobalt updates always stand alone and activate same-block (`G5`).
- **Enforced by:** `verify_one_pending_validator_registry_update` (`crates/node/src/consensus_artifacts.rs:3700`), `GOVERNANCE_BFT_REGISTRY_UPDATE_HORIZON_BLOCKS` (`crates/node/src/execution_actions.rs:2321`), `gated_registry_update_refusal` (`:2329`), `pending_validator_registry_update` (`:2363`), Cobalt rules (`cobalt_handoff.rs:187-201, 449-457`).
- **Verified by:** Rust: `governance_bft_refuses_a_second_registry_update_while_one_is_pending`, `governance_bft_refuses_two_registry_updates_in_one_batch`, `registry_update_pending_rule_is_inactive_below_the_gate`, `governance_bft_refuses_a_registry_update_whose_root_does_not_follow`, `governance_bft_refuses_a_registry_update_beyond_the_horizon` (`crates/node/src/tests/governance_bft_quorum.rs:1594, 1660, 1707, 1730, 1783`).

#### G5. Cobalt-mode validator registry update verification and size bounds
- **Rule:** In mode `1`, a `validator_registry_update` batch carries **one** update, zero `signed_authorizations`, and commits at `activation_height == proposal_slot`, checking:
  1. **State continuity:** `previous_registry_root`, `previous_trust_graph_root`, and each authorization's `parent_cobalt_lock_hash` match `current_cobalt_authority_progress`.
  2. **Compression and caps:** Serialized `cobalt_decision_certificate` (with raw-deflate + base64 `registry_binding` and `protocol_transcript`) fits `MAX_COBALT_AUTHORITY_CERTIFICATE_BYTES = 1,048,576` B (`1.00` MiB); each decompressed field fits `MAX_COBALT_DECOMPRESSED_VALUE_BYTES = 16,777,216` B (`16.00` MiB).
  3. **Binding and transcript:** `validate_registry_binding` checks the current `TrustGraph` and every active validator's ML-DSA-65 key binding (`postfiat-l1-v2/cobalt-shadow/validator-binding/v1`); RBC (`Propose`, `Echo`, `Ready`, `Accept`; `postfiat-l1-v2/cobalt-rbc/v1`), ABBA (`Init`, `Aux`, `Conf`, `Finish(true)`; `postfiat-l1-v2/cobalt-abba/v1`), and DABC (`FullKnowledgeCheck`; `postfiat-l1-v2/cobalt-rbc/v1`) verify under those Cobalt protocol keys with one common sorted stage signer set and strong support under the current `TrustGraph`.
  4. **Outer approvals:** `cobalt_authorizations` carry distinct active-validator ML-DSA-65 signatures (`postfiat-l1-v2/cobalt-validator-update/v1`) matching `support` and `votes` and meeting quorum.
- **Edge cases:** `validate_expanded_transcript_size` bounds expansion of shared `full_knowledge_checks` across checkpoints; outer `cobalt_authorizations` sit outside the `1.00` MiB certificate cap.
- **Enforced by:** `COBALT_VALIDATOR_UPDATE_SIGNATURE_CONTEXT_V1` (`crates/node/src/cobalt_handoff.rs:11`), `verify_cobalt_validator_trust_update` (`:439-574`); `MAX_COBALT_AUTHORITY_CERTIFICATE_BYTES` (`crates/node/src/cobalt_authority_certificate.rs:37`), `MAX_COBALT_DECOMPRESSED_VALUE_BYTES` (`:38`), `validate_expanded_transcript_size` (`:293-314`), `validate_registry_binding` (`:396-482`), `verify_cobalt_validator_update_decision_certificate` (`:485`); `RBC_MESSAGE_SIGNATURE_CONTEXT` (`crates/consensus_cobalt/src/core_types.rs:423`), `ABBA_MESSAGE_SIGNATURE_CONTEXT` (`:664`).
- **Verified by:** Rust: `cobalt_authority_rejects_quorum_only_and_tampered_protocol_decisions`, `cobalt_update_replay_parent_is_rejected_after_first_apply`, `cobalt_validator_update_fits_and_verifies_through_the_live_governance_batch_path`, `twenty_validator_post_quantum_decision_certificate_fits_consensus_batch`, `burn5_cobalt_authority_rejects_replayed_full_knowledge_checkpoint`, `burn5_cobalt_authority_bounds_shared_check_expansion` (`crates/node/src/cobalt_handoff.rs:1971, 2129, 2158, 2198, 1462, 1515`).

#### G6. Trust-graph safety math exists in `crates/consensus_cobalt` but is NOT called on the proposed graph at live admission
- **Rule:** `crates/consensus_cobalt` defines non-uniform `TrustView`s of `EssentialSubset`s `(n_S, q_S, t_S)` enforcing `t_S < 2 * q_S - n_S` and `2 * t_S < q_S`, strong support (`>= q_S` in every essential subset, `all`), weak support (`> t_S` / `> max_active_byzantine` in at least one, `any`), pairwise linkage (`analyze_trust_graph`), cover extraction (`extract_cobalt_safety_cover`), and safety-witness checking (`verify_cobalt_safety_witness`). Live admission checks only the **current** `TrustGraph` and registry binding (`validate_registry_binding` -> `validate_trust_graph`) plus the proposed graph's 96-hex `new_trust_graph_root` (distinct from `previous_trust_graph_root`) and `trust_graph_transition_id` (`validate_validator_registry_update_trust_graph_binding`), without inspecting the **proposed** `TrustGraph` or calling those safety checks (`F3`).
- **Edge cases:** Initial activation checks `cobalt_lock_hash` and `trust_graph_root` as 96-hex digests (`verify_cobalt_authority_transition_binding`), whereas rollback binds the exact current lock and trust graph (`G2`).
- **Enforced by (library only):** `validate_essential_subset` (`crates/consensus_cobalt/src/trust_graph_governance.rs:738`), `has_strong_support` (`:894-905`), `has_weak_support` (`:907-918`), `analyze_trust_graph` (`:920`), `verify_cobalt_safety_witness` (`:314`), `extract_cobalt_safety_cover` (`crates/consensus_cobalt/src/cobalt_cover_extractor.rs:3`); live digest check (`internal_validation.rs:2158-2198`). Live proposed-graph safety wiring: **not built**.
- **Verified by (library tests only):** Rust: `validates_essential_subset_math_from_cobalt_paper`, `evaluates_strong_and_weak_support_against_local_view`, `cobalt_safety_witness_accepts_bounded_single_rotation`, `cobalt_safety_witness_rejects_rotation_without_honest_quorum_overlap`, `cobalt_cover_extractor_derives_complete_cover_and_hash` (`crates/consensus_cobalt/src/tests.rs:1129, 1183, 236, 263, 417`). Live admission safety-witness test: **no test / not built**.

#### G7. Single-shot contributor signing and fail-closed live ABBA common coin
- **Rule:** Each contributor signs all eight stage messages (`RbcEcho`, `RbcReady`, `RbcAccept`, `AbbaInit(true)`, `AbbaAux(true)`, `AbbaConf(true)`, `AbbaFinish(true)`, `DabcFullKnowledgeCheck`) locally in one synchronous call (`create_protocol_contribution_at_activation_height`) with its Cobalt protocol key, and the certificate assembles those contributions (`F4`). Live update verification checks the transcript without calling `abba_common_coin`, which rejects both `DeterministicTest` and `SignedBeacon` in `CobaltRuntimeMode::Live`.
- **Edge cases:** Sidecar ML-DSA-65 commit-reveal beacons (`create_beacon_commitment`, `create_beacon_reveal`) are unwired from `abba_common_coin` and live verification.
- **Enforced by:** `create_protocol_contribution_at_activation_height` (`crates/node/src/cobalt_shadow.rs:1432-1549`), beacon helpers (`cobalt_shadow.rs:2313, 2353`), live verifier (`cobalt_authority_certificate.rs:510-545, 674-715`), `abba_common_coin` (`crates/consensus_cobalt/src/rbc_abba_mvba.rs:1702-1745`), `CobaltRuntimeMode` (`crates/consensus_cobalt/src/core_types.rs:788`).
- **Verified by:** Rust: `signed_protocol_transcript_converges_and_replays_after_restart` (`crates/node/src/cobalt_shadow_tests.rs:982`). Live async ABBA coin fallback: **not built**.

#### G8. Registry updates, missing proof of possession, bridge interlock, and legacy `validator_set` shortcut
- **Rule:** `apply_validator_registry_update_to_registry` mutates the roster in memory, while `apply_verified_validator_registry_update_to_registry_inner` checks the old root before and validates the roster and new root after. `validate_validator_registry` requires unique `node_id`s and decodable ML-DSA-65 keys (`ml_dsa_65_validate_public_key`, L5), but checks **neither** cross-ID key uniqueness **nor** incoming-key proof of possession (`F5`). `GOVERNANCE_KIND_VALIDATOR_SET` (`"validator_set"`) remains active in `GovernanceState::apply` (`F6`, L4).
- **Edge cases:** While a registered Solana exit route is exposed, proposal, apply, and replay check `verify_rotation_interlock` against the parent separately from `verify_signed_governance_batch`, and `verify_checker_activation` checks due scheduled changes; a normal quorum does not satisfy that interlock.
- **Enforced by:** `validate_validator_registry` (`crates/node/src/storage_commit.rs:443-490`), `validator_registry_root` (`:555`), `apply_verified_validator_registry_update_to_registry_inner` (`:645`), `apply_validator_registry_update_to_registry` (`:713`), `ml_dsa_65_validate_public_key` (`crates/crypto_provider/src/lib.rs:235`), `validate_validator_registry_entry` (`crates/consensus_cobalt/src/internal_validation.rs:2243`), `GOVERNANCE_KIND_VALIDATOR_SET` (`crates/types/src/shielded_bridge_governance.rs:7, 1602-1607`); `verify_rotation_interlock` (`crates/node/src/solana_exit_governance.rs:480`), `verify_checker_activation` (`:520`).
- **Verified by:** Rust: `certifies_validator_registry_update_and_rejects_tampering`, `validates_registry_update_lifecycle_shapes` (`crates/consensus_cobalt/src/tests.rs:3683, 4644`). Key PoP and cross-ID uniqueness: **not built / no test**.

#### G9. Governance history, replay verification, and pinned historical committee replay
- **Rule:** `GovernanceState` records amendment activations, supersessions, and rollbacks separately (`amendment_activation_records`, `amendment_supersession_records`, `amendment_rollback_records`, via `apply_governance_amendment_with_lifecycle_records`). Live admission checks action signatures; full historical replay checks `verify_rotation_interlock` (`G8`) and runs `verify_signed_governance_batch` when policy, recorded authorizations, or an active rule requires it; `RegistryReplayPolicy::PinnedOrdered` also checks effective roster changes and handoffs before `execute_governance_batch_with_replay` rebuilds `GovernanceState`.
- **Edge cases:** `verify_checker_activation` (`G8`) runs before voting, committing, or replaying any batch kind when a scheduled change is due or in force. `PinnedOrdered` has a narrow exception for a pinned, superseded legacy record. `activate_validator_registry_updates_for_height` applies updates with `activation_height < block_height`, rewinds superseded drill rotations in `Historical` replay when the certificate's registry root matches an earlier lineage state, and under `PinnedOrdered` checks block hash, signing registry root, and ordered registry root against the pin.
- **Enforced by:** `GovernanceState` (`crates/types/src/shielded_bridge_governance.rs:1544`), `apply_governance_amendment_with_lifecycle_records` (`crates/node/src/execution_actions.rs:2990`, records `:3019-3025`), `execute_governance_batch_with_replay` (`:1335`), `RegistryReplayPolicy::requires_committee_authorization` (`crates/node/src/block_replay_wallet.rs:19-64`), `activate_validator_registry_updates_for_height` (`crates/node/src/block_replay_wallet.rs:1497-1627`), `crates/node/src/block_replay_wallet.rs:3549-3614`, `verify_checker_activation` (`crates/node/src/solana_exit_governance.rs:518-545`).
- **Verified by:** Rust: `live_registry_activation_treats_superseded_rotations_as_applied_history`, `live_registry_activation_fails_closed_on_wrong_root_reordered_or_missing_history`, `superseded_unapplied_rotation_history_replays_for_checkpoint_export`, `recorded_offchain_rollback_history_replays_for_checkpoint_export` (`crates/node/src/tests/validator_registry_continuation_tests.rs:478, 521, 685, 952`).

#### G10. `CobaltShadowService` advisory sidecar and operator inspection tools
- **Rule:** `postfiat-cobalt-shadow` (`crates/node/src/cobalt_shadow.rs`, `cobalt_shadow_runtime.rs`) maintains signed advisory state (`COBALT_SHADOW_AUTHORITY_MODE = "shadow-advisory"`, `live_authority = false`, `controls_block_consensus = false`), parent-linked catch-up, bounded queues, and private-network listener checks. It can sign protocol contributions with its Cobalt protocol key without writing node consensus state or running under `validator_loop` (`F13`, L3).
- **Edge cases:** Catch-up refuses gaps with `catch_up_required`. Read-only tools—Cobalt Python CLI (`python/postfiat_rpc/cobalt.py`) and browser (`python/postfiat_rpc/cobalt_ui.py`)—show checksum-verified rehearsal and recorded live-authority evidence with no governance mutation route ([cobalt-implementation.md](../governance/cobalt-implementation.md)).
- **Enforced by:** `COBALT_SHADOW_AUTHORITY_MODE` (`crates/node/src/cobalt_shadow.rs:52`), `CobaltShadowState` (`:471`).
- **Verified by:** Rust: `adversarial_drill_converges_without_live_authority`, `signed_history_catch_up_refuses_gap_then_converges`, `protocol_journal_recovers_journal_before_state_and_stable_state_restart` (`crates/node/src/cobalt_shadow_tests.rs:70, 1100, 1287`), `sidecar_policy_is_bounded_and_not_coupled_to_validator_lifecycle` (`crates/node/src/cobalt_shadow_runtime.rs:722`).

#### G11. Unwired Cobalt governance and admission modules
- **Rule:** These unit-tested modules have **zero** callers in live node consensus or governance batch execution (`F13`, L3): `crates/cobalt_decision_oracle` (offline UNL split / safe-halt oracle); `crates/consensus_cobalt/src/validator_admission_policy.rs` (operator admission checklist); `crates/consensus_cobalt/src/validator_entry_profile.rs` (shadow-only profile); and `verify_nonuniform_governance_certificate` (`NonUniformGovernanceCertificate`, `crates/consensus_cobalt/src/trust_graph_governance.rs:1339`), `validate_trust_graph_lifecycle_record` (`TrustGraphLifecycleRecord`, `:469`), and `validate_trust_graph_rollback_record` (`TrustGraphRollbackRecord`, `:630`).
- **Enforced by:** **Not built** in live node admission.
- **Verified by (offline unit tests only):** Rust: `compatible_shared_subset_decides`, `missing_shared_subset_halts` (`crates/cobalt_decision_oracle/src/lib.rs:775, 787`), `validator_admission_policy_admits_clean_independent_candidate` (`crates/consensus_cobalt/src/tests.rs:4883`), `validator_entry_profile_decision_is_marked_shadow_only` (`crates/consensus_cobalt/src/validator_entry_profile_tests.rs:235`), `verifies_nonuniform_governance_certificate_against_local_views` (`crates/consensus_cobalt/src/tests.rs:1224`).

#### G12. Separate `validator-signer` daemon excludes governance and Cobalt contexts
- **Rule:** `validator_signer_key_for_context` maps only block-consensus, transport, Task Node binding, attendance, FastPay, and FastSwap contexts to `Vote`/`Proposal` keys and returns `None` for all governance and Cobalt contexts (`postfiat-l1-v2/governance-authorization/v2`, `postfiat-l1-v2/cobalt-authority-transition/v1`, `postfiat-l1-v2/cobalt-validator-update/v1`, `postfiat-l1-v2/cobalt-rbc/v1`, `postfiat-l1-v2/cobalt-abba/v1`, `postfiat-l1-v2/cobalt-shadow/validator-binding/v1`), requiring validator key files or local Cobalt keys (`F7`).
- **Enforced by:** `validator_signer_key_for_context` (`crates/node/src/validator_signer.rs:121-148`).
- **Verified by:** Code inspection (`validator_signer.rs:121-148`); **no test** (unsupported in current code).

### Part 2 Live Consensus Status

Code and test names are listed under `G1–G12`; live wiring at `26e68ab6f`:

| Rules | Live consensus status |
|---|---|
| G1, G2, G5 | Wired; exercised on devnet-2 (`G2`: h916, h920–923; `G5`: h917, h924; `G1`: last verified h924) |
| G3, G4 | Wired at `26e68ab6f`; absent from `v0.5.0-devnet2` |
| G6 | **Library only** — proposed graph not checked at live admission |
| G7 | Single-shot signing wired; live ABBA coin fails closed (not called) |
| G8 | Wired; key PoP & cross-ID uniqueness **not built**; `validator_set` active |
| G9 | Wired in replay and pinned committee checks |
| G10 | Advisory sidecar only; outside `validator_loop` |
| G11 | **Not built** in live consensus |
| G12 | Refused by context whitelist; key files or local Cobalt key required |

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

#### Example 2.2 — Recorded devnet-2 Cobalt artifacts (heights 920–924) and multi-scheme sizing
Measured from archived E5 files in `benchmarks/cobalt-adversarial-verification/e5/`:

- **`h920-transition.json` (`rollback_to_foundation`, 5-of-6 ML-DSA-65):** **`36,328` B (`35.5` KiB)**.
- **`h924-registry-update.json` (Cobalt `rotate_key` of `validator-5`, `n = 6`, `5` stage signers, `5` outer approvals):** **`366,193` B (`357.6` KiB)** total:
  - `cobalt_authorizations`: `5` outer approvals (`35,386` B compact / `35,475` B spaced JSON), outside the 1 MiB cap;
  - `cobalt_decision_certificate`: `319,184` B compact / `319,207` B spaced JSON (against `MAX_COBALT_AUTHORITY_CERTIFICATE_BYTES = 1,048,576` B), holding two raw-deflate + base64 fields:
    - `protocol_transcript`: `310,450` B JSON -> `162,024` B deflated -> `216,032` base64 chars (`41` sigs: `1` `RbcPropose` + `5` x `8` stages `RbcEcho`..`DabcFullKnowledgeCheck`);
    - `registry_binding`: `142,784` B JSON -> `76,925` B deflated -> `102,568` base64 chars (`6` active `validator_bindings`);
  - **Total wire signature records at h924 = `52`** (`41` protocol + `6` bindings + `5` outer). General formula for `s` stage signers, `a` outer approvals, `n` bindings: **`1 + 8s + a + n`** (wire records, not verifier calls).

Raw signature bytes alone for `s = a = q` (`1 + 9q + n` = `52`, `116`, `179`; excluding keys, headers, encoding, framing; `1 KiB = 1,024 B`, `1 MiB = 1,048,576 B`):

| Committee `(n, q)` | Cobalt wire signatures (`1 + 9q + n`) | Cobalt raw sigs (ML-DSA-65) | Cobalt raw sigs (ML-DSA-87) | Cobalt raw sigs (SLH-DSA-SHA2-256s) | Direct `q` SLH-DSA raw sigs | Direct 3-of-5 / 4-of-5 SLH-DSA raw sigs |
|---|---:|---:|---:|---:|---:|---:|
| `(6, 5)` | 52 | `172,068` B (`168.0` KiB) | `240,604` B (`235.0` KiB) | **`1,549,184` B (`1.48` MiB)** | `148,960` B (`145.5` KiB) | `89,376` B (`87.3` KiB) / `119,168` B (`116.4` KiB) |
| `(16, 11)` | 116 | `383,844` B (`374.8` KiB) | `536,732` B (`524.2` KiB) | **`3,455,872` B (`3.30` MiB)** | `327,712` B (`320.0` KiB) | `89,376` B (`87.3` KiB) / `119,168` B (`116.4` KiB) |
| `(25, 17)` | 179 | `592,311` B (`578.4` KiB) | `828,233` B (`808.8` KiB) | **`5,332,768` B (`5.09` MiB)** | `506,464` B (`494.6` KiB) | `89,376` B (`87.3` KiB) / `119,168` B (`116.4` KiB) |

Replacing the `47` inner signatures in `cobalt_decision_certificate` with `SLH-DSA-SHA2-256s` gives `1,400,224` raw bytes (`1.34` MiB) at `n = 6`. Measure the serialized certificate after compressing and base64-encoding both fields (`cobalt_authority_certificate.rs:71-89, 495-512`) against the `1,048,576`-byte cap, and check the complete update against separate batch and frame limits.

---

## 4. What is live on a chain (from repository records)

Dated records committed in this repository only (L1):

| Capability | Recorded state | Chain / height / release | Evidence |
|---|---|---|---|
| Devnet-2 tip, build, Consensus v2 rules | **RPC tip/build (2026-11-30); rules from release source** | Six Foundation validators on `postfiat-wan-devnet-2` reported height `2059`, same state root, `v0.5.0-devnet2` (`9f04bf2a`; `Strict`, 5-of-6, `ML-DSA-65`, three legacy sets; no sig check, L1) | [chain-state-current.md](../status/chain-state-current.md), [network-status.md](../status/network-status.md), [fastpay-committee-next-epoch.md](../runbooks/fastpay-committee-next-epoch.md), [component-observations.json](../status/component-observations.json) |
| Cobalt activation & key rotation (`authority_mode = 1`, `validator_trust_evolution_v1`) | **Last verified h924 (2026-08-26)** | Activation (`cobalt-verifier-92b63f5a`, h916–919); E5 (`8cc7d15e`, live rollback/return h920–923, `validator-5` rotation h924); not rechecked at h2059 | [cobalt-adversarial-verification-results.md](../governance/cobalt-adversarial-verification-results.md), [cobalt-implementation.md](../governance/cobalt-implementation.md), `benchmarks/cobalt-activation-live/packet/activation-status.json`, `benchmarks/cobalt-adversarial-verification/e5/source-pins.json` |
| `MergeSameBlock` (PR #367) | **In `26e68ab6f`; absent from `v0.5.0-devnet2`** | Unset in devnet-2 genesis (`C6`, F2) | [network-status.md](../status/network-status.md#this-weeks-source-and-application-changes) |
| `governance_bft_quorum_v1` & pending guard (PRs #386, #401) | **In `26e68ab6f`; absent from `v0.5.0-devnet2`** | Unset in devnet-2 genesis (`G3`, `G4`, F1) | [network-status.md](../status/network-status.md#this-weeks-source-and-application-changes) |
| `validator_loop` pacemaker/heartbeats (PR #374), block clock (PR #371) | **In `26e68ab6f`; absent from `v0.5.0-devnet2`** | Genesis-only heights unset in devnet-2 (`C9`, `C10`) | [network-status.md](../status/network-status.md#this-weeks-source-and-application-changes) |
| Transport limits (PR #492), read-reuse guard (PR #540), compact certs (PR #547) | **In `26e68ab6f` (introduced PR #547); absent from `v0.5.0-devnet2`** | Needs genesis `compact_vote_activation_height` (L5–L7, `C12`) | `crates/node/src/{consensus_artifacts_compact.rs, storage_vote_guard.rs, transport_runtime.rs}` |
| Keyed state engine (`crates/state_engine`, PR #554) | **In `26e68ab6f`, library only** | Not wired onto running node governance rows | `crates/state_engine/src/` |
| `validator-signer` (`SignerGuard`) | **In `26e68ab6f`; unused on 2026-11-30** | Software key files on six validators (L1); two-user rollout open (`C8`, `G12`) | [network-status.md](../status/network-status.md#other-running-components) |
| `CobaltShadowService` sidecar | **Last observed 2026-08-26 (`G10`)** | All six running in advisory mode at h924; not rechecked 2026-11-30 | `benchmarks/cobalt-adversarial-verification/e5/fleet-after.json`, [cobalt-adversarial-verification-results.md](../governance/cobalt-adversarial-verification-results.md#live-state-after-e5) |
| Independent outside voting validators | **Not established (2026-11-30)** | Six Foundation validators on devnet-2; E4 local, E5 controlled drills (Section 6) | [network-status.md](../status/network-status.md#in-one-paragraph), [cobalt-adversarial-verification-results.md](../governance/cobalt-adversarial-verification-results.md) |
| Multi-scheme `ML-DSA-87`/`SLH-DSA`, key PoP, live safety witness, live ABBA coin | **Not built / not wired** | Zero live consensus callers at `26e68ab6f` | Sections 2–3 |

---

## 5. Cobalt and the new chain

Covers (a) founder decisions (2026-12-05/06) and (b) required port work on `26e68ab6f` versus unbuilt companion-spec proposals (L11). Open choices (`CG1–CG5`, `F3`, pending FastPay ruling) sit under **Choices for the founder**.

### 5.1 What the founder decided (2026-12-05 and 2026-12-06)

- **Frozen devnet-2 and port scope:** `postfiat-wan-devnet-2` is frozen ("the current chain is honestly, not a huge priority, as it has the wrong supply and we need to port it full stop ... the goal is not resetting it twice"). The replacement devnet targets the four network P0s (signature types, latency and jitter, bloat, and performance as validators are added), porting the present node to a new genesis (correct supply, new chain name) with keyed ledger storage, compact consensus votes, and root-key / multi-scheme signatures.
- **Nothing removed or disabled:** "No feature of the chain is removed, disabled or made to need the offline root key because of the signature design. An account with the guard off behaves exactly as today, with the everyday key doing everything. The root key is needed only to appoint or replace the everyday key and to change the guard. The guard is opt-in per account (a vault)." FastPay keeps its fast certification path (2026-12-06 reversed the earlier block-only choice). Every transaction kind, FastSwap, NAVCoins, bridges, order book, NFTs, wallet, Foundation governance, and **Cobalt validator-trust governance** carry over intact (bridges + Cobalt need Section 5.2's bridge-proof work).
- **Signed roster changes:** "Validators join and leave only by signed registry updates that take effect at a stated block; the numbered-count shortcut is dropped."
- **Signatures, voting, and hybrid encryption:**
  - "Every account has a hash-based (SLH-DSA) root key from block one. The address is derived from the root key. The everyday key (ML-DSA-87) is authorised by the root and can be replaced by it."
  - "An account option: moves above a set amount, and any key change, need the root's signature."
  - "Validators vote with ML-DSA-87 now; each validator registers a hash-based fallback key at genesis; the vote format carries a scheme tag so the set can switch by governance without a reset."
  - "Measure stateful hash-based signatures (LMS / XMSS) for validator votes before deciding more." Adoption awaits those measurements.
  - "Every use of ML-KEM stays paired with a classical scheme."
  - `SLH-DSA-SHA2-256s` is selected; `ML-DSA-65` is dropped.
- **Pending FastPay key-change ruling:** Under **Choices for the founder** (NOT YET CONFIRMED BY THE FOUNDER).

### 5.2 What the code at `26e68ab6f` needs and what companion specs propose

**Required port work for the replacement devnet:**

1. **Height-one genesis gates:**
   - Set `governance_bft_quorum_v1_activation_height = 1` (`F1`) and `consensus_v2_timeout_qc_merge_activation_height = 1` (`F2`) in the new genesis. `Genesis::validate` (`crates/types/src/core_chain.rs:387, 393, 565-578`) rejects `0` and accepts any positive height, so `1` activates `governance_bft_quorum_v1` and `MergeSameBlock` (`CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS`, `consensus_v2.rs:1733`; `consensus_v2_timeout_qc_merge_activation_height_sources`, `crates/types/src/tests.rs:4452`) from block one.
   - Set `consensus_v2_activation_height = 1` and `compact_vote_activation_height = 1` ([Consensus Compact Vote Format v1](consensus-compact-vote-v1.md), B10); `26e68ab6f` already supports height-1 compact votes with `ML-DSA-65` (`C12`).
2. **Port off `ML-DSA-65` (nothing removed or postponed):** Replace hardcoded `ML-DSA-65` (`L5`; code indexed under `F11` in Section 7 and `crates/node/src/cobalt_authority_certificate.rs:396-555`) with `ML-DSA-87` voting, genesis fallback-key registration, and governed vote-scheme switching, keeping Foundation governance, all five roster operations (Section 3), Cobalt handoffs, and Cobalt roster updates working without `ML-DSA-65` (per-message governance/Cobalt key choice remains an implementation decision). Measure the compressed/base64 Cobalt certificate and complete update against their limits (`Example 2.2`). `CG1`, `F3`, and `F4` are separate decisions (**Choices for the founder** / **Open workstreams**).
3. **Drop `GOVERNANCE_KIND_VALIDATOR_SET`:** Remove the legacy count shortcut (`F6`, L4, `G8`).
4. **Bridge-proof compatibility:** Finish compact-certificate and new-key support (L8) and cover scheduled Foundation and Cobalt-approved committee changes (L9; `crates/pfusdc_proofs/src/lib.rs:234-249, 331-385, 613-655, 685-724`).

**Companion-spec proposals (L11):**

- **[Part R](ledger-rows-and-execution-v1.md) ([origin and historical authority](ledger-rows-and-execution-v1.md#origin-and-historical-authority)):** Keyed rows on `crates/state_engine` (`validator/<id>`, `validator_roster_meta/<digest>`, `validator_roster_member/<digest>/<ordinal>`, `roster_epoch/<epoch>`, `active_roster_epoch`, `governance_param/<name>`, `governance_pending_roster`, `governance_pending_param`, `governance_nonce`) and activation at `first_effective_height = A` (block `A` first certified by the new committee, vs `H + 1` in `C11`). Because proposed tag 18 ([Part B](block-and-vote-format-v1.md)) and the pending roster row encode admission, removal, and key rotation only, any port using them must still retain suspension, reactivation, signed Cobalt handoff, and Cobalt's certified roster updates via an extended format or equivalent existing path.
- **[Part B](block-and-vote-format-v1.md) (BV3–BV5):** SBK1 omits `BlockCertificate` (`CG3`); proposes `"postfiat.roster.v1"` for `committee_root` and empty-graph verification everywhere (`F12`).
- **[Multi-Scheme Signatures v1](signatures-multischeme-v1.md):** Independent `SLH-DSA-SHA2-256s` governance quorum (`:193-203`, `CG2`, rejecting duplicate keys across members, slots, and governance), three genesis validator key slots with PoPs (`F5`), common 1-based epoch (`F9`), `"postfiat.roster.dual.v2"` (reconcile with `"postfiat.roster.v1"` if both adopted), everyday-key / mode-3 governance relaying (`:65, 199`), tag-18 registration (`:205-215`, subject to the retention rule above), tag-19 `emergency.vote` scheme switching (`:228-236`), and offline restart record (`:238-251`, `postfiat-l1-v2/emergency-checkpoint/v1`). Its FastPay settlement rule (`:161, 257`) rechecks the current epoch at settlement and can reject a certified confirmation after a key or guard change, differing from the manager's pending ruling under **Choices for the founder**.

---

## 6. Formal model (`formal/lean/consensus-v2`) and adversarial harnesses

- **Lean 4 formal model (`formal/lean/consensus-v2`):**
  - `lean-check.toml` pins **136 theorems** (`133` public, `3` private helpers) and **229 transitively referenced definitions** (`executables = ["consensus_v2_check"]`).
  - **Proved:** Safety (`ConsensusV2.bft_commit_agreement`, `ConsensusV2.bft_verifyCommit_agreement`, `ConsensusV2.bft_precommit_qc_agreement`), cross-view lock persistence (`ConsensusV2.cross_view_no_conflicting_prepare_qc`), honest vote uniqueness (`ConsensusV2.honest_prepare_unique`, `ConsensusV2.honest_precommit_unique`, `ConsensusV2.honest_timeout_unique`), monotonicity (`ConsensusV2.HonestStep.preserves`, `ConsensusV2.trace_monotone_le`), quorum intersection (`ConsensusV2.bft_quorum_intersection_honest`), non-vacuous execution (`ConsensusV2.systemExecution_nonvacuous_commit_f0`, `ConsensusV2.systemExecution_nonvacuous_commit_f1`), timeout-QC liveness and conditional view-change progress (`ViewChangeLiveness.lean`: `ConsensusV2.highestTimeoutQcFixed_ok_of_authentic_prepare_qcs`, `ConsensusV2.verifyTimeoutCertificate_ok_of_authentic_votes`, proposer guards), and both bug examples (`ConsensusV2.bug1_every_quorum_deadlocks_highestTimeoutQc` / `ConsensusV2.bug1_fixed_succeeds_every_quorum`, `ConsensusV2.bug2_timeout_then_precommit_stalls_next_view` / `ConsensusV2.bug2_strict_timeout_blocks_post_timeout_precommit`).
  - **Not modeled:** See L10.
- **Offline Cobalt harnesses and E4/E5 artifacts:**
  - Offline crates (`crates/cobalt_adversarial_oracle`, `crates/cobalt_e1_harness`, `crates/cobalt_e2_harness`, `crates/cobalt_e3_harness`, `crates/cobalt_decision_oracle`) test non-uniform UNL, fork-control, and safe-halt splits.
  - E4 (`benchmarks/cobalt-adversarial-verification/e4/{README.md,campaign-manifest.json}`): 500 baseline and 500 stress rounds on an isolated local 6-validator network (`+0.452099%` relative p95 delta, height-dependent absolute times).
  - E5 packet (`benchmarks/cobalt-adversarial-verification/e5/README.md`) records separately authorized live transitions at heights `920–923` and rotation at `924` on `postfiat-wan-devnet-2`; the E5 Rust drill (`crates/node/src/cobalt_e5_live_drill.rs:1-6`) checked adverse cases against recorded state without applying transitions.
  - None of these qualify external operators or live proposed-graph safety-witness enforcement.

---

## 7. How to check this spec

### Finding and choice code locations (`public/main` `26e68ab6f`)

- **F1:** `crates/node/src/consensus_artifacts.rs:3737-3865`; `crates/types/src/core_chain.rs:393, 574-578`
- **F2:** `crates/ordering_fast/src/consensus_v2.rs:1733, 1747-1766`; `crates/types/src/core_chain.rs:387, 565-570`
- **F3:** `crates/node/src/cobalt_handoff.rs:384-574`; `crates/node/src/cobalt_authority_certificate.rs:396-482`; `crates/consensus_cobalt/src/internal_validation.rs:2158-2198`
- **F4:** `crates/node/src/cobalt_shadow.rs:1432-1549, 2313-2360`; `crates/consensus_cobalt/src/rbc_abba_mvba.rs:1702-1745`
- **F5:** `crates/node/src/storage_commit.rs:443-490`; `crates/crypto_provider/src/lib.rs:235`; `crates/consensus_cobalt/src/internal_validation.rs:2243-2257`
- **F6:** `crates/types/src/shielded_bridge_governance.rs:7, 1602-1607`; `crates/node/src/cobalt_handoff.rs:171-186`
- **F7:** `crates/node/src/validator_signer.rs:121-148`
- **F8:** `crates/node/src/cobalt_handoff.rs:125-205`
- **F9:** `crates/node/src/consensus_v2_store.rs:70`; `crates/node/src/consensus_artifacts.rs:3788-3792`; `crates/node/src/governance.rs:273, 1062`; `crates/pfusdc_proofs/src/lib.rs:234-249`
- **F10:** `crates/ordering_fast/src/consensus_v2.rs:1134-1188, 1389`
- **F11:** `crates/ordering_fast/src/consensus_v2.rs:72, 698-704, 729-760, 1424`; `crates/types/src/compact_vote.rs:19-22, 191-203, 248-249, 280`; `crates/node/src/consensus_artifacts_compact.rs:8-319`; `crates/node/src/storage_commit.rs:443`; `crates/node/src/cobalt_handoff.rs:258, 557`
- **F12:** `crates/node/src/consensus_v2_finality.rs:415-436`; `crates/node/src/block_finality.rs:3820, 3892-3906`; `crates/node/src/bin/pftl_swapd.rs:996-1009`; `crates/node/src/consensus_v2_store.rs:657-677`; `crates/node/src/block_replay_wallet.rs:399-409`; `crates/node/src/consensus_artifacts_compact.rs:247-319`; `crates/node/src/batch_snapshot.rs:1688-1694`; `crates/pfusdc_proofs/src/lib.rs:234-249, 331-385, 423-461, 494-529, 613-655, 685-724`
- **F13:** `crates/node/src/cobalt_shadow.rs:52`; `crates/cobalt_decision_oracle/src/lib.rs`; `crates/consensus_cobalt/src/{validator_admission_policy.rs, validator_entry_profile.rs, trust_graph_governance.rs:469, 630, 1339}`
- **CG1 / CG4 references:** `shielded_bridge_governance.rs:1586`, `cobalt_handoff.rs:820-835, 889-902` (CG1); `validator_loop.rs:1398-1413, 1859-1871, 2348-2360, 2394-2405`, `block_clock_types.rs:82-85`, `block_clock.rs:64-80`, `governance.rs:2787-2814` (CG4).

### Verification commands

Manifest and proof-manifest checks on `superstructure/manifests`:

```bash
./scripts/check-superstructure
python3 scripts/test-check-superstructure.py
```

`./scripts/check-superstructure --strict` additionally reports repository-wide assurance gaps and exits nonzero while any component has an open assurance gap.

Focused Rust test suites on `public/main` (`26e68ab6f`) covering the rules in Sections 2 and 3 (proportional scope — does not invoke the Orchard/Halo2 suite):

```bash
cargo test -p postfiat-ordering-fast --locked
cargo test -p postfiat-consensus-cobalt --locked
cargo test -p postfiat-cobalt-decision-oracle --locked
cargo test -p postfiat-node --lib consensus_v2 --locked
cargo test --locked -p postfiat-node --lib consensus_artifacts::compact::tests::block_id_vector_including_a_fastpay_effect -- --exact
cargo test -p postfiat-node --lib block_clock --locked
cargo test -p postfiat-node --lib vote_locks --locked
cargo test -p postfiat-node --lib validator_signer_guard --locked
cargo test -p postfiat-node --lib cobalt_handoff --locked
cargo test -p postfiat-node --lib cobalt_shadow --locked
cargo test -p postfiat-node --lib governance_bft --locked
cargo test -p postfiat-node --lib validator_registry_continuation --locked
cargo test -p postfiat-node --lib ambiguous_active_transactional_state_blocks_vote_without_mutation --locked
cargo test -p postfiat-node --bin postfiat-node validator_loop --locked
```

Explicit commands for the two normally ignored six-validator integration tests cited in C9 and C12:

```bash
cargo test --locked -p postfiat-node --bin postfiat-node validator_loop_skips_a_dead_proposer_on_its_own_timers -- --ignored --test-threads=1
cargo test --locked -p postfiat-node --bin postfiat-node compact_certificates_cross_activation_and_restore_from_snapshot -- --ignored --test-threads=1
```

Lean formal proof check (requires pinned Lean `v4.20.0` and `lean4checker`; run separately so each exit status is preserved):

```bash
# Check only formal/lean/consensus-v2 in an isolated root directory:
(set -e; tmp_root=$(mktemp -d); trap 'rm -rf -- "$tmp_root"' EXIT; cp -r formal/lean/consensus-v2 "$tmp_root/consensus-v2"; ./scripts/check-lean-formal-proofs --root "$tmp_root")
```

```bash
# Check every formal/lean package:
./scripts/check-lean-formal-proofs
```
