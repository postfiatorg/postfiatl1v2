# Consensus v2 Lean model

A Lean 4 (`v4.20.0`, no Mathlib) model of parts of Consensus v2 (`crates/ordering_fast/src/consensus_v2.rs`) and proofs about it.

## What this is, and what it is not

- **The model is written by hand.** Each Lean definition was written by reading the Rust function of the same name at commit `cade001b2` plus PR #367. Nothing links the two mechanically: a Rust change does not break a proof here. Function names are cited, not line numbers.
- **Ids are free numbers.** Block, certificate and validator ids are natural numbers, not hashes. The model does not compute `consensus_v2_qc_id` or block ids. Two certificates for the same block from different signer subsets are modelled by giving them different ids.
- **Signatures are not modelled.** In the system-level safety proofs, ML-DSA unforgeability is replaced by hypotheses in `SystemExecution` (`Safety.lean`): every honest vote inside an authentic QC was really signed by that validator, earlier, in its own trace.
- **`verifyTimeoutCertificate` models the merged rule** (`ConsensusV2TimeoutQcRule::MergeSameBlock`, from the activation height). The released rule is kept as `highestTimeoutQc` for the counterexamples and for the extension theorem.

## What is proved in general

These hold for every input, with the hypotheses stated in each theorem:

- **Quorum intersection** (`Quorum.lean`): for every `n ≥ 1`, with `q = 2n/3 + 1` and `f = (n-1)/3`, two quorums share at least `f + 1` validators, so at least one honest one (`bft_quorum_intersection_honest`).
- **Per-validator invariants** (`Invariants.lean`): the timeout, prepare and precommit steps keep the safety-state invariant, never move rounds or locks backwards, and an honest validator signs at most one prepare, one precommit and one timeout per view.
- **Agreement with up to `f` Byzantine validators** (`Safety.lean`): two different blocks cannot both pass `verifyCommit` at one height, for any views and any committee size (`bft_commit_agreement`). This is under the authenticity hypotheses above.
- **The timeout-QC rules** (`TimeoutQc.lean`), for every list of timeout votes:
  - `highestTimeoutQcFixed_some_spec`: the result is a reported QC of top rank, with the smallest certificate id at that rank; all QCs at that rank name its block.
  - `highestTimeoutQcFixed_none_iff`: no high QC exactly when no vote reports one.
  - `highestTimeoutQcFixed_error_iff`: refused exactly when the top rank holds two blocks; `highestTimeoutQcFixed_ok_of_single_block`: never refused when it holds one.
  - `highestTimeoutQcFixed_perm`, `highestTimeoutQcFixed_eq_of_same_reported`: vote order does not matter; only the set of reported QCs does.
  - `highestTimeoutQcFixed_extends_strict`: whenever the released rule accepts, the merged rule accepts with the same result.
  - `tc_high_qc_dominates_reported`: a verified certificate's high QC ranks at or above every QC its votes report.
- **Proposer guards** (`ViewChangeLiveness.lean`): the guarded proposer refuses a wrong or spent view without touching its vote lock.

## What is only shown by example

`decide` on fixed small inputs (four validators, specific ids):

- `bug1_*` in `BugHunt.lean`: the released rule refuses every timeout quorum when the validators hold two QCs for one block, the merged rule accepts them, and the released rule depends on vote order.
- `bug2_*`: a validator may time out with no QC and then precommit in the same view; the next view's fresh proposal is then refused by that validator. Rust keeps this behaviour; it costs one extra view (Rust test `timeout_then_same_view_precommit_costs_one_view_then_commits_n4`, issue #375).
- `pre_fix_reproposal_burns_vote_lock`: the proposer pipeline before commits `eb0981e71` and `f684e216a`.

## What is assumed or not covered

- **Liveness is not proved.** `prepare_vote_ok_if_lock_dominated`, `prepare_vote_ok_if_unlocked` and `precommit_vote_ok_after_prepare` are single-validator lemmas: one validator's state accepts one proposal. They say nothing about how many validators accept. The first one assumes `hlock_dom` (the validator's lock is no higher than the certificate's QC).
- `prepare_vote_ok_if_tc_reports_lock` replaces `hlock_dom` by "some vote in the certificate reports a QC at least as high as the lock". That holds when an honest validator in the certificate locked before it timed out. By quorum intersection that covers a lock backed by a precommit quorum at an earlier view. It is not proved from the model, and it can fail for a lock taken after a timeout in the same view (finding 2) or for a lock that no precommit quorum backs.
- Not modelled: networking, timers, message delivery, the validator loop, storage and restarts, block contents and execution, hashing, signature checks, committee changes, the activation-height gate itself (the Rust tests cover it), the SP1 guests.

## Counts

`130` theorem declarations (`127` public, `3` private helpers) and `221` transitively referenced package-local definitions. All `130` theorem statements and `221` definitions are pinned by SHA-256 fingerprint in `lean-check.toml`, and the checker requires an exact match.

## Check it

```bash
scripts/check-lean-formal-proofs   # from the repository root; CI job lean-models
```

It reads `formal/lean/consensus-v2/lean-check.toml` and runs every gate: allowed `lakefile.toml` keys, the pinned toolchain, a source scan for forbidden tokens, `lake build --wfail`, an axiom audit of every declaration, a kernel replay with `lean4checker`, exact theorem-statement and definition fingerprint checks, and the `consensus_v2_check` executable. Allowed axioms: `propext`, `Quot.sound`, `Classical.choice`.

By hand: `lake build`, `lake env lean ConsensusV2/Verify.lean` (one `#print axioms` result per public theorem), `lake exe consensus_v2_check`.
