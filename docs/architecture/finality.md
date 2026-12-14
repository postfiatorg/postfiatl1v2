# Finality

A custodian verifying a payment must answer three questions in order. **Who could sign at this height? Which block did they
commit? Did execution accept the payment?** A block can be final even when the payment failed.

This specification follows `postfiatl1v2` at `4c467cf3f`. Source locations are relative to that tree. “Active” below means
enforced when the indicated chain state selects the rule. A source revision alone cannot establish which binary, height or
authority mode a particular network has reached.

| Decision | Authority | Evidence the verifier needs |
| --- | --- | --- |
| Order a block after v2 activation | Consensus v2, one equal vote per active validator | Signed proposal, any required view-change evidence, matching Prepare and Precommit quorum certificates (QCs) |
| Change validator trust under Cobalt-ratified authority | Current registry and its bound Cobalt trust graph | Decision certificate, signed update authorizations and inclusion under the current block rules |
| Confirm a payment | Execution of the certified history | Pinned chain and committee lineage, verified block and accepted receipt for the intended transaction |

## Verify a payment

1. **Identify the signers.** Pin chain ID, genesis and initial registry. The roster is the ordered list of validators and
   keys. Its epoch identifies which revision applies. Follow the [handoff rules](#which-keys-verify-the-boundary-block) in
   height order. Where historical pins are necessary, bind the block hash and both ordered and signing registry roots. Stop
   on missing lineage (`crates/node/src/block_finality.rs:186-256`).
2. **Verify the block.** Check [both QCs and their ancestry](#proposal-to-commit) under that height's roster. Replay
   execution before deriving the next roster. A Cobalt decision can authorize a change of signers. It cannot finish a block
   for an unavailable committee (`crates/node/src/block_replay_wallet.rs:572-651`).
3. **Check the outcome.** Match the intended transaction and require `receipt.accepted` and `code == "accepted"`. A rejected
   receipt ends the payment check even if every validator signed the block (`crates/node/src/block_finality.rs:256-302`,
   `crates/node/src/tests/consensus_history.rs:38-163`).

[FastPay and FastSwap](settlement-lanes.md) certify separate owned-object operations. Neither certificate substitutes for the
block commit (`crates/node/src/consensus_artifacts.rs:5829-5867`, `crates/node/src/fastswap_service.rs:1196-1222`).

## Authority and fault model

**Block plane.** For height `h`, v2 applies exactly when genesis specifies `consensus_v2_activation_height <= h`. Below it,
or with the field absent, the legacy block certificate path remains and a v2 commit is refused. From activation a direct
certificate alone is insufficient. Compact votes and timeout-QC merging have separate gates. See
`crates/node/src/consensus_v2_finality.rs:108-112`, `crates/node/src/consensus_v2_finality.rs:681-703` and
`crates/node/src/consensus_artifacts.rs:856-922`.

**Governance plane.** First inspect genesis. There are two distinct roster paths.

- **Root-key profile** (`validator_profile` present). Governance batch validation rejects ordinary registry updates, Cobalt
  authority transitions and validator-set amendments. Roster changes use `ValidatorChange` and the configured governance
  council threshold, with ordered, distinct SLH-DSA approvals. The profile block loop has no dependency on Cobalt transcript
  size, coin or availability (`crates/node/src/consensus_artifacts.rs:3184-3193`,
  `crates/types/src/validator_profile/changes.rs:489-515`, `crates/types/src/validator_profile/changes.rs:552-578`,
  `crates/types/src/validator_profile.rs:224-225`).
- **Ordinary registry** (profile absent). Foundation authority rejects Cobalt evidence on registry updates. Cobalt-ratified
  authority requires it for that scope. The shadow service collects and persists signed evidence. Only the ordered admission
  path can give it authority (`crates/node/src/cobalt_handoff.rs` · `verify_governance_authority_batch`,
  `crates/node/src/consensus_artifacts.rs:4388-4405`, `crates/node/src/cobalt_shadow.rs:1570-1618`).

**Safety assumption.** Fix the committee, chain, height and committee epoch. Assume authentic signatures, collision-resistant
commitments, deterministic execution and correct signers whose safety records survive crashes without rollback or key
cloning. Count a compromised signer as Byzantine even if several signers share one operator. For `n > 0` take
`f = floor((n−1)/3)`. Then `n ≥ 3f+1` and the implemented threshold is **`q = floor(2n/3)+1 = n−f`**. Only at `n = 3f+1` does
this reduce to `2f+1` (`crates/ordering_fast/src/lib.rs:343-351`, `formal/lean/consensus-v2/ConsensusV2/Quorum.lean:24-48`).

| Validators n | Fault budget f | Required q | Minimum overlap 2q−n | Unavailable signers that stop a fresh QC |
| ---: | ---: | ---: | ---: | ---: |
| 6 | 1 | 5 | 4 | 2 |
| 7 | 2 | 5 | 3 | 3 |
| 25 | 8 | 17 | 9 | 9 |
| 35 | 11 | 24 | 13 | 12 |

These are arithmetic examples. With six validators, two outages suffice to halt progress without any equivocation. Exceeding
the Byzantine budget voids the stated guarantee. It does not imply that a fork has occurred. Governance can remove or suspend
a validator. The equal-weight vote rule assumes no stake slashing or economic penalty for safety
(`crates/consensus_cobalt/src/internal_validation.rs:2131-2153`, `crates/ordering_fast/src/consensus_v2.rs:102-143`).

**Progress assumption.** The block protocol targets partial synchrony. A correct proposer must reach a quorum in a common
view, obtain any required payload and prior QCs, and finish before those voters abandon the view. Clocks affect progress.
They never substitute for signatures. Eventual delivery alone gives no finite confirmation bound.

## One Consensus v2 height

### Signed objects

A round is a pair of unsigned 64-bit integers `(height, view)`. Proposal and Timeout are distinct messages. The only values
of `ConsensusV2Phase` are `Prepare` and `Precommit`. The signing domain contains schema, chain ID, genesis hash, protocol
version, `committee_epoch` and `committee_root`. The ordinary root commits to the sorted, unique IDs and keys, their count
and quorum. A validator profile uses its roster digest (`crates/types/src/consensus_v2_types.rs:22-34`,
`crates/ordering_fast/src/consensus_v2.rs:85-143`, `crates/ordering_fast/src/consensus_v2.rs:224-239`).

| Object | Fields that matter for verification |
| --- | --- |
| `ConsensusV2BlockRef` | Height, block ID, parent block ID, payload hash, resulting state root and optional bridge-exit, Uniswap-receipt, external-export and time/late-vote roots |
| `ConsensusV2QcRef` | Certificate ID, round, phase and complete block reference |
| Proposal | Domain, round, block, optional `valid_qc`, optional timeout certificate ID, proposer and signature |
| Vote / timeout vote | Domain, round, phase, validator and signature. A vote names an optional block. A timeout reports an optional `high_qc` |
| QC / timeout certificate (TC) | Domain, round, phase, validator list, quorum, votes and certificate ID. A QC names the target block. A TC records the selected high QC |

See `crates/types/src/consensus_v2_types.rs:37-155`. The signature contexts are `postfiat-l1-v2/consensus-proposal/v2`,
`postfiat-l1-v2/consensus-vote/v2` and `postfiat-l1-v2/consensus-timeout-vote/v2`. Each signs its own canonical fields
(`crates/ordering_fast/src/consensus_v2.rs:27-29`, `crates/ordering_fast/src/consensus_v2.rs:1766-1812`). In particular a
timeout with no high QC makes no assertion about a block's state root.

### Proposal to commit

1. **Proposal.** Start at view zero. Select index `((h mod n) + (v mod n)) mod n` in the ordered validator list. Recompute
   the block ID, check domain, proposer, signature format and signature, then verify view evidence. The voter rebuilds the
   ordered batch against local state and compares the proposal, checking proposer-selected time and late votes separately
   (`crates/ordering_fast/src/lib.rs:353-362`, `crates/ordering_fast/src/consensus_v2.rs:555-620`,
   `crates/node/src/block_finality.rs:4844-4955`).
2. **Prepare.** Check the proposal and [view evidence](#timeout-and-recovery) before consulting the lock. A signer
   may prepare the locked block again. A different block needs a newer Prepare QC for that block or the narrowly defined
   [lone-lock exception](#recovering-a-lone-lock). Record the Prepare round and digest. Raise the high QC only
   on a higher rank. Prepare never clears or replaces the lock.
3. **Prepare QC.** Verify schema, domain, exact committee and threshold, at least `q` signatures in strictly increasing
   validator order, identical round, phase and block, and the recomputed certificate ID. Apply the same checks to a Precommit
   QC. Duplicate votes never add weight (`crates/ordering_fast/src/consensus_v2.rs:765-839`).
4. **Precommit.** Require a verified, non-nil Prepare QC in the current domain and height. Reject an older lock replacement
   or an equal-round different block. Set `locked_qc` to its reference, advance the precommit mark and digest and raise
   `high_qc` by rank. A signer can learn this QC without having prepared locally
   (`crates/ordering_fast/src/consensus_v2.rs:1266-1324`).
5. **Commit.** `ConsensusV2Commit` carries the proposal, any TC, the required prior QCs and both voting QCs.
   Reject more than `n` prior QCs before signature work. A bounded TC requires exactly the elected QC in the commit,
   even on a warm cache. Require distinct prior IDs, same height, earlier rounds and Prepare
   phase. Verify the ancestry and proposal, then require both QCs to certify the exact proposal round and block in their
   respective phases. Return the non-nil block certified by Precommit. No child block is needed
   (`crates/types/src/consensus_v2_types.rs:157-169`, `crates/ordering_fast/src/consensus_v2.rs:1343-1410`).

The node independently compares the signed proposal to the block being applied, including parent, payload and all applicable
roots. A correct signature over a different execution result fails this check
(`crates/node/src/consensus_v2_finality.rs:631-663`, `crates/node/src/consensus_v2_finality.rs:811-837`).

### What survives a crash

For each domain and height, `ConsensusV2SafetyState` holds three optional round marks `P, C, T`, the lock, high QC and
separate vote and timeout digests. Treat an absent mark as below every round. The following tests are cumulative with the
block and evidence checks above.

| Fresh authorization at r | Required comparisons | Consequence |
| --- | --- | --- |
| Prepare | `r > P`, `r > C`, `r > T` | Cannot prepare twice or go back after Precommit |
| Precommit | `r ≥ P`, `r > C`, `r > T` | May follow Prepare at the same round |
| Timeout | `r ≥ P`, `r ≥ C`, `r > T` | May follow either vote and closes the round |

This is the **atomic view abort** of #666. A delayed Prepare QC after a timeout cannot authorize a new same-view Precommit.
The separate signer guard allows exact retries of already authorized slots (`crates/types/src/consensus_v2_types.rs:174-192`,
`crates/ordering_fast/src/consensus_v2.rs:1542-1588`, `crates/node/src/validator_signer_guard.rs:939-998`).

The store takes a per-height file lock around read, authorization, durable write and the signing callback. Precommit writes
the verified QC before the state that references it. Timeout reads the stored high QC under the guard, writes safety state,
signs, then saves the vote. A retry rechecks a saved vote. A crash between writes can consume an authorization without
returning a vote. Never clear the mark to regain availability (`crates/node/src/consensus_v2_store.rs:267-287`,
`crates/node/src/consensus_v2_store.rs:318-336`, `crates/node/src/consensus_v2_store.rs:810-867`,
`crates/node/src/consensus_v2_store.rs:916-987`).

A separate proposal-hash reservation covers one validator and height, adding the view under v2. Once storage commitments
apply, missing or inconsistent parent state blocks signing. The timeout path supplies the height without an expected parent
hash. Snapshots preserve safety and QC artifacts (`crates/node/src/vote_locks.rs:613-714`,
`crates/node/src/storage_vote_guard.rs:15-183`, `crates/node/src/consensus_v2_finality.rs:513-524`,
`crates/node/src/batch_snapshot.rs:3910-4089`).

### Timeout and recovery

A proposal in view zero carries neither a timeout certificate (TC) nor a valid-round QC. At view `v+1`,
`verify_consensus_v2_proposal_evidence` requires the exact ID of a verified Precommit TC for height `h`, view `v`.
The proposal copies its elected `high_qc` into `valid_qc`, including absence. If present, the reference must resolve
to a Prepare QC for the exact proposed block at this height in an earlier view. Otherwise the proposer can
choose a fresh block.

**What a timeout attests.** In `crates/ordering_fast/src/consensus_v2.rs`,
`authorize_consensus_v2_timeout_vote` refuses a report below the durable precommit, lock or high-QC round.
At equal rank it must preserve the block of the known QC. Omitting a required QC also fails. The signer
resolves the reported Prepare QC before signing and closes this and all earlier views to new phase votes.

**How the TC elects a QC.** Require at least `q` distinct signatures in committee order for the same
domain, round and phase. The aggregator verifies every referenced Prepare QC at height `h` and view at
most `v`. The verifier recomputes the selection from the included reports and checks the TC ID.

- **Strict** scans in order. Two unequal references tied at the running maximum rank cause rejection, even for the same
  block. A later higher report cannot undo an earlier rejection.
- **MergeSameBlock** first finds the maximum `(height, view, phase)`. At that rank, reject different blocks and take the
  lexicographically smallest certificate ID for one block. With no reports return no QC. For example, signer sets ABC and BCD
  can both certify X at the same round in a committee of four. Merging selects one verifiable QC without combining their
  votes.

Use Strict unless `consensus_v2_timeout_qc_merge_activation_height` has been reached at the **certificate height**. Genesis
takes precedence over the minimum positive, unpaused governance value. Replay keeps the historical rule
(`crates/node/src/consensus_v2_store.rs:122-137`, `crates/types/src/shielded_bridge_governance.rs:2229-2239`,
`crates/ordering_fast/src/consensus_v2.rs:1911-2012`). See the
[activation runbook](../runbooks/consensus-v2-timeout-qc-merge.md).

### Recovering a lone lock

[HotStuff, pp. 9–10 and §7.2](https://arxiv.org/pdf/1803.05069) describes the problem with a two-phase
protocol. A leader can deliver a Prepare QC to just one voter. The next leader can miss it even after
collecting a quorum of reports. Waiting for the network delay bound is one response. Post Fiat uses
a signed timeout quorum to decide **which specific Prepare** is safe
([#738](https://github.com/postfiatorg/postfiatl1v2/pull/738), C1).

Suppose A alone precommits X at view 2. B, C and D time out at view 2 without a QC.
In view 3 their verified TC lets A prepare a fresh Y with B and C, even if D now withholds.
A still records the lock on X until a subsequent Precommit changes it. Rebooting A preserves both rules.

For a different block, `apply_consensus_v2_prepare_vote_to_safety` checks the following cases after
proposal verification and the durable round checks. Let `L` be the lock round.

| Evidence at the locked height | Decision |
| --- | --- |
| Elected Prepare QC strictly above L | Prepare its block under the ordinary higher-QC rule. |
| TC round at least L and elected QC absent or strictly below L | Permit this Prepare only. A lower elected QC still dictates the block. Retain the lock and high watermark. |
| Equal-round QC for another block, stale or missing justification, or local timer alone | Refuse. |

The second case excludes a commit at L. Any such precommit quorum intersects the TC in an honest signer.
That signer had to precommit before timing out and report at least L. A TC maximum below L contradicts
that requirement. The node regression `lone_lock_recovers_on_timeout_quorum_and_commits_after_restart`
in `crates/node/src/consensus_v2_delayed_certificate_tests.rs` exercises the omitted-lock case.
The Lean example `restored_lone_lock_accepts_verified_timeout` in `ConsensusV2/BugHunt.lean`
checks the next Prepare. Neither example guarantees delivery of the proposal or TC.

### Bounded timeout ancestry

The merge rule chooses a winner. The wire schema determines what travels with it.
`certify_consensus_v2_timeouts` emits `postfiat-consensus-tc-v3` when compact votes are active and
some nonempty report differs from the winner. Otherwise it retains the historical v2 encoding.

| Check | Historical v2 | Bounded v3 |
| --- | --- | --- |
| Aggregation | Resolve every reported QC | Same |
| Verification | Resolve every report against the QC graph | Verify every signed report, its round, phase, ID shape and recomputed block reference. Resolve the elected QC in full. |
| Prior certificates for replay | Supply each distinct dependency, up to n | Supply exactly one matching elected QC. Missing, extra or substituted ancestry fails. |

An unelected v3 report is evidence of what a signer said. It cannot justify a proposal on its own.
The TC still carries the individual timeout signatures and references. One full prior QC bounds the
additional signature count by `n` instead of `n²` per recipient. See `verify_consensus_v2_timeout_certificate`,
`verify_consensus_v2_commit` and `bounded_tc_replays_with_one_qc_and_preserves_historical_resolution`
in `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs` for the regression.
The node test `compact_timeout_relay_only_needs_the_elected_qc` in `crates/node/src/consensus_v2_store.rs`
checks relay independently of commit verification.

### View timers and missing data

The loop expects a block for pending work, a required reproposal or an enabled heartbeat when due.
The five-minute heartbeat interval is independent of the view timeout.
At the default 30-second base, **views 0 through 4 wait 30, 60, 120, 240 and 480 seconds**, respectively.
View 4 therefore waits eight minutes. View 5 waits sixteen. `validator_loop_view_timeout_ms` doubles the base for each view, saturating
at `u64::MAX` milliseconds. There is no lower default ceiling. An explicit `--max-view-timeout-ms`
can limit growth. `scaled_round_deadlines_ms` doubles the transport and vote budgets from their own
bases, each with a ceiling at least its base. See `crates/node/src/validator_loop.rs` and
`wc1_view_growth_and_isolated_timeout_queue` in `crates/node/src/validator_loop_tests.rs`.

A local Prepare can extend the wait once. Expiry triggers timeout transmission and batch sharing.
A common view must last long enough for delivery, execution, durable writes and both votes.
An operator cap below that budget can prevent progress even after the network stabilizes.
The loop can shrink fresh batches as failures accumulate. Required reproposals retain their contents.

The loop tries the highest eligible timeout view first, including all verified votes it holds for that round. If a TC
requires a batch that the new proposer cannot find, it records `reproposal_batch_missing`. Substituting another batch would
violate the proposal rule (`crates/node/src/validator_loop.rs:2210-2252`, `crates/node/src/validator_loop.rs:2559-2582`).

Verified peer or locally assembled TCs advance the view. A new height resets the view, discards stale loop entries and checks
saved certificates. A lagging validator pulls certified history on startup or after observing a gap and uses the follower
replay path. Pruning transient requests gives no permission to discard durable signer evidence
(`crates/node/src/validator_loop.rs:1801-1831`, `crates/node/src/validator_loop.rs:2110-2154`,
`crates/node/src/validator_loop.rs:2202-2350`, `crates/node/src/validator_catch_up.rs:1-16`,
`crates/node/src/validator_catch_up.rs:1373-1391`).

### When the committee cannot recover

On timeout resend with fewer verified reports than the quorum, the loop emits `block_quorum_unavailable`.
A partition can produce the same signal as permanent key loss. Preserve signing state, reconcile the last
commit and try to restore the original quorum. Neither a TC nor Cobalt can order a replacement committee
without the required block votes.

For permanent loss, `crates/node/src/halt_rescue.rs` provides **offline governance for a successor chain**.

1. Independently pin the old chain ID, genesis, positive finalized height, block ID and state root.
   Pin a positive recovery epoch and an ordered council of 4–128 distinct valid ML-DSA-65 keys.
2. Review the proposed genesis and migration. `RescuePlan::signing_bytes` binds the council digest,
   checkpoint, epoch, new chain ID and successor genesis hash. Sign under `postfiat.governance.halt-rescue.v1`.
3. `RescuePlan::verify` compares the local pins and successor genesis, requires a different nonempty chain
   ID and verifies more than two thirds of the council in strictly increasing member positions.
   Without authorization, remain halted.

Verification grants no old-chain commit, lock reset, state import or automatic client migration.
Clients must explicitly adopt a new anchor. A partitioned old chain might continue. Council independence,
checkpoint selection and migration correctness require separate review.
See `wc1_halt_rescue_requires_independent_quorum_and_new_domain`.

## Compact votes and the cost of a quorum

PR #547 wired the [compact format](../specs/consensus-compact-vote-v1.md) into certificate verification. Its original design
status predates this change. A configured `compact_vote_activation_height` must be positive and at or after v2 activation.
Use the certified height, including for delayed evidence. The verifier rejects the wrong representation on either side of the
gate. Profile construction selects compact votes from height one (`crates/types/src/compact_vote/tests.rs:617-632`,
`crates/ordering_fast/src/consensus_v2/compact.rs:15-18`, `crates/ordering_fast/src/consensus_v2.rs:85-99`,
`crates/ordering_fast/src/consensus_v2.rs:782-815`).

`CompactVoteSet` v1 uses big-endian integers. The 54-byte header contains version (1 byte), kind (1), committee root (48),
committee size (2) and vote count (2). Kinds 1–5 denote block certificate, Prepare, Precommit, TC and proposal signature.
Each record is position (2), scheme (1), length (2) and signature bytes. JSON carries canonical padded standard Base64.
Certificate IDs use framed raw bytes. A compact TC also needs a parallel `vote_high_qcs` entry per vote
(`crates/types/src/compact_vote.rs:15-172`, `crates/types/src/compact_vote.rs:352-542`,
`crates/types/src/compact_vote.rs:633-660`, `crates/ordering_fast/src/consensus_v2.rs:1018-1058`).

For version 1, before signature verification reject bad version, kind, lengths or trailing bytes, unknown tags, size outside 1–1,024, count
outside 1–n, repeated, descending or out-of-range positions, wrong root, roster, suite or slot, and subquorum sets. A
proposal requires exactly one signer. Resolve keys by position and verify each reconstructed vote. #579 exercises these
refusals (`crates/types/src/compact_vote.rs:297-338`, `crates/types/src/compact_vote.rs:599-631`,
`crates/ordering_fast/src/consensus_v2/compact.rs:38-60`, `crates/types/src/compact_vote/tests.rs:145-327`).

For version 1 with `k` votes of signature length `s` the binary set costs `54 + k(5+s)`. The ordinary suite is ML-DSA-65 (3,309 bytes). The
root-key profile starts with ML-DSA-87 (4,627 bytes) and defines SLH-DSA-SHA2-256s for retirement. The profile suites require
the `new-devnet-accounts` verifier feature (`crates/ordering_fast/src/consensus_v2.rs:1605-1615`,
`crates/types/src/validator_profile.rs:13-227`, `crates/types/src/compact_vote/tests.rs:443-481`).

| n | q | ML-DSA-65 bytes, q / all | ML-DSA-87 bytes, q / all |
| ---: | ---: | ---: | ---: |
| 6 | 5 | 16,624 / 19,938 | 23,214 / 27,846 |
| 25 | 17 | 56,392 / 82,904 | 78,798 / 115,854 |
| 35 | 24 | 79,590 / 116,044 | 111,222 / 162,174 |

These figures exclude envelopes, Base64, TC references and ancestors. The profile block certificate references the signed
precommit by ID and positions, avoiding a second copy (`crates/node/src/consensus_artifacts_compact.rs:39-84`). The 35-member
row illustrates the v2 root decoder limit using v1 byte counts. Profile genesis at height one and subsequent admissions at `first_effective`
check a tighter cap, seven before compact FastPay recovery and 25 from that separate activation
(`crates/types/src/validator_profile.rs:319-330`, `crates/types/src/validator_profile.rs:443-459`,
`crates/types/src/validator_profile/changes.rs:434-444`, `crates/types/src/fastpay_recovery_types.rs:58-82`,
`crates/types/src/fastpay_recovery_types.rs:98-126`).

## Cobalt governance and the handoff between committees

### Graph validation, transition analysis and enforcement

**1. Validate the declared graph.** A trust view lists essential subsets. Their union gives the validator's unique node list
(UNL). The graph binds ordered views to a chain, genesis, protocol, version, registry and graph lineage. A transition
identifies both registry and graph roots and a nonzero activation height
(`crates/consensus_cobalt/src/trust_graph_governance.rs:205-308`,
`crates/consensus_cobalt/src/trust_graph_governance.rs:726-894`).

For each nonempty subset S, `n_S` counts members, `t_S` is the declared active Byzantine budget and `q_S` the support
threshold. Structural checks require `0 ≤ t_S, q_S ≤ n_S`, `t_S < 2q_S − n_S` and `2t_S < q_S`. Thus two local quorums
overlap beyond the budget and a quorum has more than twice that budget. Strong support reaches `q_S` in **every** subset.
Weak support exceeds `t_S` in **some** subset (`crates/consensus_cobalt/src/trust_graph_governance.rs:739-767`,
`crates/consensus_cobalt/src/trust_graph_governance.rs:895-919`).

For a pair of views, linkage needs a common subset ID with actual modeled faults `b_S ≤ t_S`. Full linkage additionally
requires `n_S − b_S ≥ q_S` and **`t_S ≤ n_S − q_S`**. A 4-of-4 subset with budget one can be structurally valid yet fail full
linkage even with zero current faults. #666 added regressions for this distinction. The lifecycle verifier rejects unsafe
pairs. A visited set terminates cyclic UNL traversal and a missing view fails traversal. Neither property proves progress for
a cyclic deployment (`crates/consensus_cobalt/src/internal_validation.rs:2434-2500`,
`crates/consensus_cobalt/src/trust_graph_governance.rs:502-521`, `crates/consensus_cobalt/src/tests.rs:5266-5352`).

**2. Evaluate a proposed transition.** The cover extractor visits every declared subset, deduplicates identical rows by ID
and rejects conflicting or inactive rows. It requires nonempty covers, a matching parent, increasing activation height,
combined row count within positive `max_cover_subsets` and budget `B` no greater than the weakest covered `t_S`. The limit is
a profile input (16 in the test fixture), enforced after extraction
(`crates/consensus_cobalt/src/cobalt_cover_extractor.rs:3-52`,
`crates/consensus_cobalt/src/cobalt_cover_extractor.rs:136-196`, `crates/consensus_cobalt/src/tests.rs:178`).

`verify_cobalt_safety_witness` checks all four roots, height and, when required, a cleared challenge. For **each** old row A
and new row B′ require `max(0, q_A + q_B′ − size(A ∪ B′)) > B`. The report retains failing pairs. Two 3-of-4 rows sharing
only three members have union size five and minimum overlap one. They fail at budget one. This exhaustive product of the two
covers is a sufficient overlap test for those rows.

**Admission requires this check.** For Cobalt activation, rollback and every ratified registry update, the node recomputes
the report and rejects a missing witness, an uncleared challenge, a negative report or a digest mismatch. The canonical
profile fixes one full-roster subset per graph, a two-row cover and `B = max(t_old, t_new)`. The weakest-subset check
therefore also rejects a change in fault budget. Clearance is a signed attestation. See
[Consensus v2 and Cobalt admission](../specs/consensus-v2.md) for graph construction, signatures and historical replay
(`crates/consensus_cobalt/src/trust_graph_governance.rs:314-406`, `crates/node/src/cobalt_handoff.rs` · `safety_witness`).

**3. Enforce authority in an ordered batch.** Changing the mode string alone is forbidden. A
`CobaltGovernanceAuthorityTransitionV1` must stand alone at its exact positive activation slot. Check chain, scope, current
validator list, both registry bindings against the current root, transition ID and between `q` and `n` sorted unique
current-member approvals. Check each signature's scheme, registry, slot and expiry. The first transition goes from Foundation
to Cobalt-ratified. Later transitions extend the parent, advance height and protocol version and take the next amendment
sequence. Returning from Cobalt binds the current lock and graph. Application rejects replay before appending the transition
and changing mode (`crates/node/src/cobalt_handoff.rs` · `verify_cobalt_authority_transition` and
`apply_cobalt_authority_transition`).

### What a ratified update proves

A Cobalt registry update must be the sole action at its exact slot. Reject old-rule authorizations. Match the previous
roster, registry root, threshold and graph lineage. Require the protocol decision **and** at least `q` sorted distinct
current registry signatures, one per accepting support vote, bound to the transition ID, parent lock, next sequence, slot and
expiry. Candidate validity alone cannot authorize a change (`crates/node/src/cobalt_handoff.rs` · `verify_cobalt_validator_trust_update`).

The registry binding builder constructs a canonical graph with one common all-validator subset per view and `t = n−q`
(`crates/node/src/cobalt_shadow.rs:2919-2928`, `crates/consensus_cobalt/src/trust_graph_governance.rs:130-154`). For that
graph at the block threshold, a single set of `q` contributors satisfies every view. The verifier still checks each view.
With different subsets, the required common set may be larger. Never infer a universal availability bound from this example.

1. **Binding.** Require at least three active IDs. Match the registry, peer IDs and graph view owners exactly. Verify each
   validator's binding to its Cobalt key. Match payload, graph, round and activation height. The graph must already have been
   active. The first expected decision round is activation height minus one. Later rounds use the previous amendment slot
   plus one (`crates/node/src/cobalt_authority_certificate.rs:396-546`,
   `crates/node/src/cobalt_authority_certificate.rs:895-908`).
2. **Reliable broadcast (RBC).** Verify signed PROPOSE, ECHO, READY and ACCEPT. Require strong READY support in every view.
   Library predicates allow READY from strong ECHO or weak READY, and ACCEPT from strong READY
   (`crates/node/src/cobalt_authority_certificate.rs:546-599`, `crates/consensus_cobalt/src/rbc_abba_mvba.rs:672-682`).
3. **Asynchronous binary Byzantine agreement (ABBA).** Check signed INIT, AUX, CONF and FINISH. All four sender lists and the
   RBC READY and ACCEPT lists must equal the sorted unique ECHO senders. Require strong FINISH support for true in every view
   at this agreement ID and round (`crates/node/src/cobalt_authority_certificate.rs:601-712`).
4. **Multi-valued agreement (MVBA).** Rebuild a singleton input from the first RBC ACCEPT and compare it to the supplied set.
   The general builder sorts by candidate ID and takes the first. This deterministic selection supplies no unpredictable
   round index (`crates/node/src/cobalt_authority_certificate.rs:713-734`,
   `crates/consensus_cobalt/src/rbc_abba_mvba.rs:1770-1801`).
5. **Democratic atomic broadcast (DABC) ratification.** Recompute the candidate, parent-linked sequence and ratification ID.
   Require one full-knowledge checkpoint per active validator, covering the activation height. Signed checks must bind the
   slot and candidate, match the common sender list and agree across views. Each covered height needs strong support
   (`crates/consensus_cobalt/src/dabc_registry.rs:1-45`, `crates/consensus_cobalt/src/dabc_registry.rs:407-455`,
   `crates/node/src/cobalt_authority_certificate.rs:736-819`).

These checks establish what was signed. They cannot establish the chronology of a network run. The shadow contribution
builder persists a round-to-payload lock before signing multiple stages together
(`crates/node/src/cobalt_shadow.rs:1389-1416`, `crates/node/src/cobalt_shadow.rs:1451-1558`). With `k` common senders the
verifier counts `1 + 8k` signed messages, counting shared checks once. At `k = 17` that is 137 messages before outer
approvals. Repeated per-view checks can cost more than this count suggests
(`crates/node/src/cobalt_authority_certificate.rs:848-865`).

**How many signers are needed?** The encoder tries removing contributors in reverse ID order, dropping a contributor only if
strong support survives in every view. It filters every stage consistently, recomputes checkpoint IDs and stores shared
checks once (`crates/node/src/cobalt_authority_certificate.rs:197-266`). This preserves an auditable common set across
stages. It can reject evidence assembled from different stage quorums, and the greedy order gives no minimum-size guarantee.

### Which keys verify the boundary block?

| Path | Last block with prior keys | First block with changed keys |
| --- | --- | --- |
| Registry update ordered at activation height H | H itself, even if the on-disk registry has advanced during commit | H+1. The ordinary epoch is one plus the count of updates with `activation_height < h` |
| Profile `ValidatorChange` included at I, effective at E | E−1, with E strictly greater than I | E. Apply effective journal rows through E, increasing the epoch number per applied change |

For the first path, reconstruct the signing registry from ordered history. For the second, check the next nonce, prior roster
digest, approvals and key proofs. Rotation requires a fresh vote key and proofs under the replacement and emergency keys.
This journal has its own admission branch (`crates/node/src/block_replay_wallet.rs:2048-2058`,
`crates/node/src/consensus_artifacts_compact.rs:193-236`, `crates/node/src/consensus_artifacts.rs:4324-4354`,
`crates/types/src/validator_profile/changes.rs:64-104`, `crates/types/src/validator_profile/changes.rs:161-199`,
`crates/types/src/validator_profile/changes.rs:320-444`).

The certificate's `registry_root` authenticates the signing registry. The v2 validator-set epoch field is named
`committee_epoch`. Verify it and `committee_root` against the derived context. Begin the next height from the finalized
parent. A delayed vote, TC or lock from an old height or domain cannot be retargeted. This is logical separation, with no
requirement to drain every network queue before a handoff (`crates/node/src/consensus_v2_store.rs:37-119`,
`crates/node/src/consensus_artifacts_compact.rs:288-359`, `crates/node/src/consensus_artifacts.rs:699-754`).

For example, let height 100 order the first ordinary registry rotation. A validator restarting with the replacement key on
disk must still verify 100 in epoch 1. At 101, epoch 2 starts at view zero. A timeout from (100, 4) cannot justify (101, 1).
Replay starts with an empty QC graph for each commit, so missing ancestry cannot be rescued by a local cache
(`crates/node/src/block_replay_wallet.rs:572-651`).

**Checkpoint recovery.** A node can verify a finalized checkpoint against its durable tip, recomputed state root, archived
payload, signing registry and v2 commit. Snapshot verification supports full history or this checkpoint basis. A valid tip
alone does not prove a particular earlier payment (`crates/node/src/batch_snapshot.rs:1659-1713`,
`crates/node/src/batch_snapshot.rs:1787-1922`, `crates/node/src/batch_snapshot.rs:1945-1978`).

## Safety argument and verification boundary

Two Prepare quorums in one view share an honest signer because `2q−n−f > 0`. That signer cannot
prepare different blocks. Now assume X commits at view v and consider the earliest later conflicting
Prepare QC. An honest preparer needed a TC for the preceding view. The TC and the commit share an honest signer.
Atomic abort forces that signer to precommit before timing out. The timeout floor therefore
ensures the TC elected a QC at least as high as v. At v it certifies X by
same-view uniqueness. Above v it certifies X by minimality of the proposed conflict. Either way the
proposal must carry X. This rules out the conflict even when individual locks can be absent from a TC.
See [signing rounds](consensus-signing-rounds.md).

The hand-written Lean 4 model in `formal/lean/consensus-v2/ConsensusV2/` uses abstract IDs. `SystemExecution` assumes valid
honest traces, strictly ordered local steps, `2q > n+f`, QCs backed by earlier votes and authentic timeout reports
from honest signers (`Safety.lean:111-156`). The following locations are relative to that directory.

| Result | Scope |
| --- | --- |
| `Quorum.lean` and `Safety.lean` · `bft_quorum_intersection_honest`, `timeout_covers_precommit`, `cross_view_no_conflicting_prepare_qc`, `bft_verifyCommit_agreement` | Honest intersection, timeout floor and agreement within one committee |
| `TimeoutQc.lean` · `highestTimeoutQcFixed_perm`, `highestTimeoutQcFixed_extends_strict` | Merge is permutation invariant and preserves successful Strict results |
| `BugHunt.lean` · `timeout_blocks_signing`, `bug2_timeout_blocks_precommit_and_allows_next_view`, `restored_lone_lock_accepts_verified_timeout` | Concrete examples of atomic abort and a restored lone lock accepting a justified Prepare |
| `ViewChangeLiveness.lean` · `prepare_vote_ok_if_tc_reports_lock`, `verifyTimeoutCertificate_ok_of_authentic_votes` | Conditional local progress and TC formation given authentic evidence. A TC can omit a local lock. |
| `CompactVotes.lean` · `compact_activation_equivalence`, `bft_precommit_agreement_compact`, `bft_commit_agreement_compact` | Duplicate rejection, codec round trip and agreement for a well-formed committee, matching encoding and aligned targets |

The model abstracts wire schemas and checks on unelected reports. Its timeout floor models precommit.
Rust additionally checks the highest known QC. Check the current pins with
`scripts/check-lean-formal-proofs --check-sources --strict-sources`. The [model inventory](../specs/formal-proofs-v1.md)
distinguishes pin checks from executable comparisons. Matching hashes alone cannot establish equivalence.

Rust #666 closes Bug 2. Test the refusal, retained state and restart behavior at
`crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:523-605`, `crates/node/src/consensus_v2_store.rs:1823` and
`crates/node/src/validator_signer_guard/tests.rs:723`. The model does not mechanically verify Rust, cryptography, storage,
execution, network progress, Cobalt or changing committees. The E1 harness compares graph classifications, E2 searches
partition schedules and checks signed evidence, and E3 exercises history tampering, forgery and recovery
(`crates/cobalt_e1_harness/src/main.rs:399-445`, `crates/cobalt_e2_harness/src/main.rs:889-925`,
`crates/cobalt_e2_harness/src/main.rs:1410`, `crates/cobalt_e3_harness/src/main.rs:432-617`).

To reproduce the focused checks from the repository root, run the commands below. The Rust filters cover signing, encoding,
handoff and delayed evidence. The E1–E3 campaigns require their own inputs.

```bash
cargo test --locked -p postfiat-ordering-fast --lib consensus_v2
cargo test --locked -p postfiat-types --lib compact_vote
cargo test --locked -p postfiat-consensus-cobalt --lib
cargo test --locked -p postfiat-node --lib -- cobalt_handoff consensus_v2_store guard_enforces_atomic_view_abort consensus_v2_delayed_certificate
(cd formal/lean/consensus-v2 && lake build && lake exe consensus_v2_check)
```

## Academic conformance and intentional design divergences

**[Cobalt, MacBrough, Appendix A](https://arxiv.org/pdf/1802.07240).** The price of keeping slow governance off the
institutional payment path is delegated committee safety. Checking each block again through Cobalt RBC and CHECK would add a
second communication and verification barrier. Post Fiat accepts the less-than-one-third block fault assumption. No Cobalt
confirmation protects clients against a compromised block quorum. A view change rotates proposers within one roster. Without
`q` reachable signers, an uncommitted replacement cannot reach its activation block. Distinguish a missed slot from a stopped
chain. If the slot passes, the stale authorization fails. If height stops, no later slot helps. Operators must reconcile the
last verified commit, preserve signer locks and restore a consistent quorum out of band. Conflicting finality evidence
requires human resolution before resuming.

**[HotStuff, Yin et al., §§4–7](https://arxiv.org/pdf/1803.05069).** Two phases save one collector round
trip over serial Basic HotStuff. The [lone-lock rule](#recovering-a-lone-lock) relies on authenticated
timeouts and durable local state. It gives no optimistic responsiveness guarantee. Compact votes retain
individual signatures for attribution. Even with bounded ancestry, distributing a linear-size TC to all
validators can still cost quadratic traffic.

**[SCP, Mazières, sections 5–7](https://www.stellar.org/papers/stellar-consensus-protocol.pdf).** A fixed voting registry
avoids choosing federated slices during a block. Pairwise old/new covers do not prove Theorem 13's aggregate intersection
across configurations used in one slot. The theorem distinguishes nodes sending illegal messages from those that merely
crash. Key rotation cannot disavow poisoned state. A blocking minority can withhold signatures or narrow the candidates that
reach voters. Without a quorum it cannot force activation, even with a cleared challenge. Safety for well-behaved but blocked
(“befouled”) nodes under arbitrary slice changes remains unproved.

The reason to finalize the predecessor first is that two correct replayers starting with the same genesis can derive the same
next voting domain without mixing votes from different eras. Inductively, if they agree through H and apply the same
validated governance journal, they compute the same signers at H+1. Fixed-domain agreement then applies again **provided the
new set itself meets the fault bound**. This argument cannot protect against a quorum approving a captured successor. Review
control independence and challenge clearance before signing. The mandatory witness checks identities and bounds, while
operators remain responsible for verifying independent custody.

SCP section 7 identifies the federated public-coin problem. [ML-DSA](https://csrc.nist.gov/pubs/fips/204/final) provides
individual signatures, with no unique threshold output for that purpose. Pairing-based BLS relies on discrete-log hardness
vulnerable to [Shor's algorithm](https://arxiv.org/abs/quant-ph/9508027). Both deterministic test and signed-beacon coin
sources fail in `Live` mode. The shadow service checks signed commitments and threshold reveals. This leaves agreement on the
contributor set and resistance to selective withholding unresolved. Determinism makes a singleton update reproducible. It
would let a proposer predict the winner in an open contest. Neither block progress nor decision verification calls for that
coin (`crates/consensus_cobalt/src/rbc_abba_mvba.rs:1705-1752`, `crates/node/src/cobalt_shadow.rs:2405-2506`).

**[PBFT, Castro and Liskov, §4.4](https://www.usenix.org/conference/osdi-99/practical-byzantine-fault-tolerance).**
PBFT carries prepared evidence across a change of primary for a range of sequence numbers.
Here one TC covers one height. Replicas recompute the election from signed reports and require the
proposal to match it. The block payload remains a separate availability requirement. Neither a QC
reference nor a change of leader reconstructs missing transactions.

The [WAN measurement record](../handoffs/2026-12-10___dravlic__round_time_measured_on_6_and_25_machines_and_the_checks_on_main_sorted.md)
(lines 33–65) reports empty blocks. Six validators across New York, London and Singapore at `84a71dad5` produced 118 blocks
in 20 minutes. Round median was **2.75 s**, p90 **4.27 s**, with Prepare and Precommit medians of 0.93 and 1.07 s. Median
block spacing was 8.8 s with a five-second heartbeat. At 25 validators, the #604 branch measured 16.0 s median and 31.4 s
p90. With PRs #630 and #677 enabled the experiment measured 3.1 and 4.8 s over 117 blocks. These empty-block runs provide no
payment or Cobalt latency estimate for `4c467cf3f`.

A local run at `db159c4e1` measured the ordinary registry path separately. With 14 signers out of 20, a 3,967,726-byte
expanded transcript produced a 937,668-byte authority certificate and a 590,247-byte sidecar request. The certificate had
only 110,908 bytes of headroom. Check actual encoded size before adding members. Compression and keys vary. This test
establishes no 25-member Cobalt capacity. The profile path excludes this certificate. Reproduce with the fixture at
`crates/node/src/cobalt_handoff.rs` · `twenty_validator_post_quantum_decision_certificate_fits_consensus_batch`.

```bash
cargo test --locked -p postfiat-node --lib twenty_validator_post_quantum_decision_certificate_fits_consensus_batch -- --nocapture
```

### Resource and transport boundaries

- Authority verification caps encoded certificates at 1 MiB and decompressed values at 16 MiB, checking expansion of shared
  checks before cloning (`crates/node/src/cobalt_authority_certificate.rs:37-38`,
  `crates/node/src/cobalt_authority_certificate.rs:293-314`, `crates/node/src/cobalt_authority_certificate.rs:504-514`).
- Limits are 1,024 MVBA candidates, 4,096 DABC intervals, 65,536 checks and 1,024 pending pairs per check
  (`crates/consensus_cobalt/src/core_types.rs:41-45`, `crates/consensus_cobalt/src/internal_validation.rs:1251-1297`,
  `crates/consensus_cobalt/src/dabc_registry.rs:407`). The shadow RPC frame limit is 2 MiB
  (`crates/node/src/cobalt_shadow_runtime.rs:28`). Shadow defaults allow 64 peers, 256 queued messages and 64 KiB per
  message. A full queue returns `WouldBlock` after signature work (`crates/node/src/cobalt_shadow.rs:108-126`,
  `crates/node/src/cobalt_shadow.rs:2598-2666`).
- Profile sessions authenticate ML-KEM exchange with the link key by default or vote key in v2 (#630). The longer idle limit
  requires a sealed request (#676). Authentication supplies no reserved Cobalt service capacity. The block loop separately
  limits each peer to 64 timeout votes and four TCs in its inbox (`crates/node/src/transport_session.rs:1-14`,
  `crates/node/src/transport_runtime.rs:1830-1844`, `crates/node/src/validator_loop.rs:88-93`,
  `crates/node/src/validator_loop.rs:609-640`).

## Open Code Gaps & Activation Prerequisites

These are limits on stronger claims about deployment, recovery and progress.

| Boundary | What must be established before relying on a stronger guarantee |
| --- | --- |
| Rollout and proof drift | Check actual genesis, governance history and signer builds before relying on MergeSameBlock or atomic abort. Check support for bounded TCs and lone-lock recovery. The Lean transition includes atomic abort. Refinement through crash recovery remains open. |
| Committee loss | No Appendix A CHANGE/CONFIRM/LOCK/NEWVIEW or emergency block ordering. Rehearse quorum restoration from a common checkpoint. Permanent loss of keys needs human agreement on a new trust anchor. |
| Asynchronous Cobalt | A production common random source needs consistency, termination, unpredictability, bias and compromise recovery analysis across nonuniform subsets. Prove ABBA strong validity along unblocked UNL chains and continuous step execution before claiming asynchronous termination. |
| Democratic broadcast and timing | Democratic reliable broadcast (DRBC) needs prior-slot ratification and local policy support before ECHO while preserving READY relay. A signature alone proves neither. DABC checkpoint checks do not implement cooperative CHECK/ACCEPT timestamp selection. Withholding can exhaust the fixed slot. Renew evidence for a new slot and test persistent inclusion of nonconflicting amendments. |
| Reconfiguration | Prove cross-epoch agreement including rollback, test blocked-node recovery and establish aggregate intersection before allowing mixed-era votes. Pinned history replay has no slice-independent externalization shortcut. |
| Delivery and cost | Demonstrate crash-atomic broadcast, retry under saturation and reserved peer and verification budgets under partitions. Do not assume a proposal bond or guaranteed service for essential peers. Measure signed governance rounds, bandwidth and CPU separately from block rounds. |
| Correlated control | Review common hosts, operators, releases and custody at admission and rotation. Manifest hash validation cannot establish independence (`crates/node/src/consensus_artifacts.rs:5164-5218`). |

## Which evidence survives a view change?

For a payment, verify both phases for the exact block. The regression
`four_nodes_require_prepare_and_precommit_qcs_for_exact_block` in
`crates/node/src/consensus_v2_finality.rs` exercises `verify_consensus_v2_commit_for_block`.
A governance certificate cannot replace a missing block quorum.

**Wire version and roster size.** The byte counts above describe version 1.
`CompactVoteDecodePolicy::for_profile` in `crates/types/src/compact_vote.rs`
selects v1 before the v2 gate. V2 inserts one profile byte, giving
`55 + k × (5 + s)` bytes and decoder ceilings of 35 on the root profile and
64 on legacy. A 17-vote ML-DSA-87 set thus occupies 78,799 bytes.
`ValidatorProfileLimits::resolve_from_schedule` in `crates/types/src/validator_profile.rs`
checks gate dependencies. The root active roster still has a seven or 25 member limit.
See `profile_cap_changes_only_at_v2`, `codec_size_delta` and `independent_roster_and_council_limits`.
Both encodings preserve individual signatures and QC ancestry. The ordering adapter in `crates/ordering_fast/src/consensus_v2/compact.rs` calls `from_signatures`. Automatic v2 selection on that path is **SPEC ONLY / NOT YET IMPLEMENTED**.

**Crash evidence.** In `crates/node/src/consensus_v2_store.rs`,
`consensus_v2_timeout_vote_once` authenticates a saved vote against the safety record
and QC graph. On a fresh vote it writes the mark, signs, then writes the vote file.
The same-view exclusion survives an interruption between writes, but the mark alone
cannot be retransmitted. `crates/node/tests/validator_loop_crash_restart_recovery.rs`
includes `c3_locked_pre_reproposal_and_c4_timeout_qc_recovery` and
`c7_simultaneous_f_kills_quorum_loss_and_full_restore`. These are particular schedules.
They do not prove termination after arbitrary crashes, permanent committee loss or
unavailable proposal data.

## Appendix: Academic Literature & Standards

1. [Cobalt: BFT Governance in Open Networks](https://arxiv.org/pdf/1802.07240) — Ethan MacBrough (2018).
2. [Practical Byzantine Fault Tolerance (PBFT)](https://www.usenix.org/conference/osdi-99/practical-byzantine-fault-tolerance) — Miguel Castro, Barbara Liskov (1999).
3. [HotStuff: BFT Consensus with Linearity and Responsiveness](https://arxiv.org/pdf/1803.05069) — Maofan Yin, Dahlia Malkhi, Michael K. Reiter, Guy Golan Gueta, Ittai Abraham (2019).
4. [The Stellar Consensus Protocol: A Federated Model for Internet-level Consensus](https://www.stellar.org/papers/stellar-consensus-protocol.pdf) — David Mazieres (2015).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Reliable broadcast and randomized agreement depend on support and coin assumptions. | Governance checks staged evidence and ratifies at designated heights. | `crates/consensus_cobalt/src/trust_graph_governance.rs` · `verify_nonuniform_governance_certificate` | No live common coin. Independent rescue authorizes a successor domain only. |
| 2. Replicas carry prepared evidence across leader changes. | A new view uses signed timeouts and referenced Prepare QCs. | `crates/node/src/consensus_v2_store.rs` · `consensus_v2_timeout_certificate_high_qcs` | Bounded v3 carries one elected QC. Payload availability remains separate. |
| 3. Safe voting respects a lock and a justified higher view. | An intersecting timeout quorum protects a commit while permitting recovery of an isolated lock. | `crates/ordering_fast/src/consensus_v2.rs` · `verify_consensus_v2_proposal_evidence`, `apply_consensus_v2_prepare_vote_to_safety` | Progress still requires a reachable quorum and a sufficiently long common view. |
| 4. Quorum intersection depends on the actual trust sets. | Cobalt admission requires a recomputed overlap witness for the canonical cover. | `crates/consensus_cobalt/src/trust_graph_governance.rs` · `verify_cobalt_safety_witness` and `crates/consensus_cobalt/src/tests.rs` · `cobalt_safety_witness_rejects_rotation_without_honest_quorum_overlap` | Pairwise overlap cannot establish recovery of befouled nodes or safety across an arbitrary sequence of rollbacks. |
