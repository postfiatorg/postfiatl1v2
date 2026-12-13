# Consensus v2 Lean model

A Lean 4 (`v4.20.0`, no Mathlib) model of parts of Consensus v2 (`crates/ordering_fast/src/consensus_v2.rs`) and proofs about it.

## What this is, and what it is not

- **The model is written by hand.** The original model used `cade001b2` plus PR #367. The signing guard and compact vote codec were updated against `db159c4e1`. The node integration test compares a bounded production trace against the compiled model. The general proofs remain about Lean definitions.
- **Ids are free numbers.** Block, certificate and validator ids are natural numbers, not hashes. The model does not compute `consensus_v2_qc_id` or block ids. Two certificates for the same block from different signer subsets are modelled by giving them different ids.
- **Signatures are not modelled.** In the system-level safety proofs, ML-DSA unforgeability is replaced by hypotheses in `SystemExecution` (`Safety.lean`): each honest vote in an authentic QC and each honest timeout report used by an honest preparer comes from that signer’s trace.
- **`verifyTimeoutCertificate` models the merged rule** (`ConsensusV2TimeoutQcRule::MergeSameBlock`, from the activation height). The released rule is kept as `highestTimeoutQc` for the counterexamples and for the extension theorem.

## What is proved in general

These hold for every input, with the hypotheses stated in each theorem:

- **Quorum intersection** (`Quorum.lean`): for every `n ≥ 1`, with `q = 2n/3 + 1` and `f = (n-1)/3`, two quorums share at least `f + 1` validators, so at least one honest one (`bft_quorum_intersection_honest`).
- **Per-validator invariants** (`Invariants.lean`): the timeout, prepare and precommit steps keep the safety-state invariant, never move rounds or locks backwards, and an honest validator signs at most one prepare, one precommit and one timeout per view.
- **Agreement with up to `f` Byzantine validators** (`Safety.lean`): two different blocks cannot both commit at one height, for any views and any committee size (`bft_commit_agreement` for `commitFromPrecommitQC`, and `bft_verifyCommit_agreement` via `verifyCommit_implies_commitFromPrecommitQC` for `verifyCommit`). This is under the authenticity hypotheses above. A later prepare requires a TC. Its quorum intersects the precommit quorum in an honest signer. Atomic abort and the durable precommit floor force that signer to report at least the committed round (`timeout_covers_precommit`). The elected prepare QC therefore matches the commit by same-view uniqueness or induction on the later view.
- **Non-vacuity of `SystemExecution`** (`Safety.lean`): `systemExecution_nonvacuous_commit_f0` (`f = 0`, `Byz = []`) and `systemExecution_nonvacuous_commit_f1` (`f = 1`, `Byz = [3]`, with validator `3` participating in the commit quorum without an honest trace) build concrete executions that reach an authentic commit passing `verifyCommit` and `commitFromPrecommitQC`.
- **The timeout-QC rules** (`TimeoutQc.lean`), for every list of timeout votes:
  - `highestTimeoutQcFixed_some_spec`: the result is a reported QC of top rank, with the smallest certificate id at that rank; all QCs at that rank name its block.
  - `highestTimeoutQcFixed_none_iff`: no high QC exactly when no vote reports one.
  - `highestTimeoutQcFixed_error_iff`: refused exactly when the top rank holds two blocks; `highestTimeoutQcFixed_ok_of_single_block`: never refused when it holds one.
  - `highestTimeoutQcFixed_perm`, `highestTimeoutQcFixed_eq_of_same_reported`: vote order does not matter; only the set of reported QCs does.
  - `highestTimeoutQcFixed_extends_strict`: whenever the released rule accepts, the merged rule accepts with the same result.
  - `tc_high_qc_dominates_reported`: a verified certificate's high QC ranks at or above every QC its votes report.
- **General timeout-QC liveness** (`ViewChangeLiveness.lean`): for any committee size `n`, quorum `q`, and fault bound `f` with `2q > n + f` and `|Byz| ≤ f`:
  - `highestTimeoutQcFixed_ok_of_authentic_prepare_qcs`: when every reported QC is backed by an authentic prepare QC, the merged rule never refuses the timeout votes.
  - `verifyTimeoutCertificate_ok_of_authentic_votes`: when a QC graph resolves only authentic QCs and a canonical quorum of timeout votes passes `verifyTimeoutVote` for one `(round, phase)`, a valid timeout certificate exists under `verifyTimeoutCertificate`.
- **Compact consensus vote sets & height-gated verification** (`CompactVotes.lean`), modeling `crates/types/src/compact_vote.rs` and `crates/ordering_fast/src/consensus_v2/compact.rs`:
  - `CompactVoteSet.decodeV2_encodeV2` and `decodeV2_cap` cover the extra profile byte and 35/64 member bounds. The other codec and activation theorems cover V1. The trace exercises profile selection. Base64 limits remain external.
  - `CompactVoteSet.decode_encode_eq`, `CompactVoteSet.encode_decode_eq`, `CompactVoteSet.encodedLen_eq`: exact byte-level canonical codec roundtrip and uniqueness for `CompactVoteSet`.
  - `compact_roundtrip_eq`: packing canonical signed votes, encoding to wire bytes, decoding back, and unpacking under the committee recovers the exact vote list.
  - `compact_rejects_wrong_committee_root`, `compact_rejects_duplicate_or_oob_position`, `compact_rejects_duplicate_position`, `compact_rejects_mismatched_scheme`, `compact_rejects_wrong_kind`, `compact_rejects_wrong_committee_size`, `compact_rejects_below_quorum`, `compact_rejects_wrong_signature_len`, `compact_rejects_proposal_wrong_count`: pre-verification refusals before key lookup or signature verification (`#579`).
  - `compact_activation_equivalence`, `compact_activation_pre_gate`, `compact_activation_rejects_legacy_after_gate`: at `h ≥ compact_vote_activation_height`, height-gated compact QC verification accepts iff legacy `verifyQC` accepts; wrong-format certificates are refused on both sides of the activation boundary.
  - `bft_commit_agreement_compact`, `bft_precommit_agreement_compact`: composes with `Safety.bft_precommit_qc_agreement` to prove BFT commit agreement holds under compact votes for arbitrary committee size `n ≥ 1` and up to `f` Byzantine validators (`2 * q > n + f`).
- **Proposer guards** (`ViewChangeLiveness.lean`): the guarded proposer refuses a wrong or spent view without touching its vote lock.

## What is only shown by example

`decide` on fixed small inputs (four validators, specific ids):

- `bug1_*` in `BugHunt.lean`: concrete four-validator examples showing how the released rule refuses every timeout quorum when validators hold two QCs for one block and depends on vote order, while the merged rule accepts them. The general merged-rule liveness result for arbitrary `n`, `q`, and `f` is proved in `ViewChangeLiveness.lean` (`highestTimeoutQcFixed_ok_of_authentic_prepare_qcs`, `verifyTimeoutCertificate_ok_of_authentic_votes`).
- `bug2_*` covers issue #375. Timeout closes the view. A delayed prepare QC can verify but cannot authorize a precommit, and the unlocked validator accepts a fresh proposal in the next view. The example `restored_lone_lock_accepts_verified_timeout` shows that a restored lone lock permits the fresh prepare while keeping its durable lock record.
- `pre_fix_reproposal_burns_vote_lock`: the proposer pipeline before commits `eb0981e71` and `f684e216a`.

## What is assumed or not covered

- The TC model checks committee membership, round, phase, canonical order and maximum selection. Proposal validation resolves the elected QC. It abstracts away wire versions and additional Rust checks on unselected references. Timeout authorization models the precommit floor. Rust also checks the highest known QC.
- **End-to-end network liveness is not proved.** `prepare_vote_ok_if_lock_dominated`, `prepare_vote_ok_if_unlocked` and `precommit_vote_ok_after_prepare` are single-validator lemmas: one validator's state accepts one proposal. They say nothing about how many validators accept. The first one assumes `hlock_dom` (the validator's lock is no higher than the certificate's QC).
- `prepare_vote_ok_if_tc_reports_lock` replaces `hlock_dom` by "some vote in the certificate reports a QC at least as high as the lock". That holds when an honest validator in the certificate locked before it timed out. By quorum intersection that covers a lock backed by a precommit quorum at an earlier view. A lock without a backing precommit quorum may still be absent.
- Not modelled: networking, timers, message delivery, the validator loop, arbitrary storage failures, block contents and execution, hashing, signature checks, committee changes, selection of activation heights from genesis, the SP1 guests.

## Counts

The manifest pins 191 theorem statements and 452 transitively referenced definitions.

## Check it

```bash
scripts/check-lean-formal-proofs   # from the repository root; CI job lean-models
cargo test -p postfiat-node --test lean_consensus_v2_conformance
```

The proof checker reads `formal/lean/consensus-v2/lean-check.toml` and runs every gate: allowed `lakefile.toml` keys, the pinned toolchain, a source scan for forbidden tokens, `lake build --wfail`, an axiom audit of every declaration, a kernel replay with `lean4checker`, exact theorem-statement and definition fingerprint checks, and the `consensus_v2_check` executable. Allowed axioms: `propext`, `Quot.sound`, `Classical.choice`.

The Rust test starts the socket signer, reopens durable state and passes canonical rows to `consensus_v2_check --trace FILE`. Set `CONSENSUS_V2_TRACE` to retain a copy. See [the tested boundary](../../../docs/specs/formal-proofs-v1.md#executable-consensus-conformance).

By hand: `lake build`, `lake env lean ConsensusV2/Verify.lean` (one `#print axioms` result per public theorem), `lake exe consensus_v2_check`.
