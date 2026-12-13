# What the Lean proofs establish

A theorem in this tree describes a Lean definition under stated hypotheses. To
use it for a Rust transaction, first identify the model, compare its source
pins with the implementation, then check how inputs, errors and persistent
effects correspond. A matching file hash establishes identity of bytes. It
does not prove that the model is a refinement of those bytes.

## Model inventory at `b8794b597`

After [PR #716](https://github.com/postfiatorg/postfiatl1v2/pull/716),
**44/44 source pins match** their SHA-256 digests. There are zero stale
references. The five standalone packages account for 43 pins. The remaining
pin binds PFSH02 to `docs/security/peel-binius-shielded-pq-payments.md`.
Shared files count once per manifest that references them.

The five standalone packages passed kernel replay with `lean4checker v4.20.0`.
Their manifests match **588 theorems and 1,924 definitions**. All five
executables passed, as did **53/53 checker self-test fixtures**. The PFSH02
Mathlib build has a separate job and its declarations are excluded from those
totals. Each row comes from `formal/lean/<suite>/lean-check.toml`.

| Suite | Theorem entries | Definition entries | Matching source pins | Example of the scope |
| --- | ---: | ---: | ---: | --- |
| `account-gov-v1` | 58 | 161 | 9/9 | `AccountGovV1.allBoundsBefore_mono` concerns modeled bounds. |
| `bridge-finality` | 106 | 585 | 15/15 | `BridgeFinality.VerifierV2.v2_inductive_committee_ancestry_soundness` reasons about committee ancestry. |
| `consensus-v2` | 185 | 396 | 3/3 | `ConsensusV2.CompactVoteSet.decode_encode_eq` is a codec property. |
| `fastpay-v3` | 135 | 517 | 7/7 | `FastPayV3.activeProfileCaps_post_activation` concerns a profile after activation. |
| `navcoin-vault` | 104 | 265 | 9/9 | `NavcoinVault.AssocMap.allPosVals_credit` concerns a modeled map update. |
| `PFSH02` | 112 | 122 | 1/1 | `PFSH02.AuthAndPrivacy.mode3_forge_dichotomy` has a security document as its source pin. |

These proofs cover hand-written Lean models. There is **no Rust refinement
proof**. Review changes in the referenced files against the modeled assumptions
before updating a pin. The PFSH02 source check covers its specification alone.

## Reproducing and interpreting the checks

Run from the repository root. The first command checks all six suites without
building Lean. For the other two, use Lean 4.20.0 and the pinned checker from
`formal/lean/lean4checker.sha256` via `LEAN4CHECKER` or `PATH`.

```sh
scripts/check-lean-formal-proofs --check-sources --strict-sources
scripts/check-lean-formal-proofs --self-test
scripts/check-lean-formal-proofs --strict-sources
```

In `scripts/check-lean-formal-proofs`, `check_source_drift` compares file bytes.
`audit_axioms`, `check_manifest`, `kernel_replay` and `run_executables`
address separate questions about dependencies, statement fingerprints, kernel
acceptance and examples. `check_pfsh02` has a separate Mathlib path. See
`.github/workflows/lean-formal-verification.yml` for the actual jobs. A workflow
definition cannot establish branch protection, successful execution or the
results of an independent review.

## Where the model stops

| Rust boundary | Repeatable observation | Obligation left open |
| --- | --- | --- |
| `crates/types/src/compact_vote.rs` · `CompactVoteDecodePolicy::for_profile` | `policies_and_ids` and `profile_cap_changes_only_at_v2` distinguish versions. | Relate every accepted and rejected byte string, including the v2 header, to the modeled decoder. |
| `crates/node/src/consensus_v2_store.rs` · `consensus_v2_timeout_vote_once` | The safety mark precedes signing and a separate file write. `crates/node/tests/validator_loop_crash_restart_recovery.rs` exercises `c3_locked_pre_reproposal_and_c4_timeout_qc_recovery`. | An atomic persist-and-send model omits intermediate crashes. Model retries with only the mark durable, duplicate delivery and recovery of the QC graph. |
| `crates/node/src/keyed_ledger/certified.rs` · `execute` and `crates/state_engine/src/store.rs` · `publish` | `crates/state_engine/tests/durability.rs` exercises `durable_tip_reads_the_published_record_after_reopen_and_at_a_cut`. | Relate the certified parent, ordered effects, rejected fees, journal sync and client-visible result through retries and epoch changes. |
| `crates/execution/src/nav_overlay.rs` · `projected` | `crates/execution/src/nav_overlay_tests.rs` · `n21_same_block_gross_and_exposure` checks a concrete ordering. | A lemma on crediting an abstract map does not bound total liabilities across backing buckets. |
| `crates/privacy_binius/src/lib.rs` · `verify_l1_abortable_classified` | `published_statements_verify_on_this_arithmetic_backend` exercises published inputs. | Neither vectors nor an abstract forgery reduction prove correspondence for optimized arithmetic, transcript parsing and abort paths. |

**SPEC ONLY / NOT YET IMPLEMENTED** — an end-to-end refinement linking
the deployed Rust handlers to the proved transitions, including marshaling,
storage barriers, network faults, epoch handoff and external contracts.
A compiled model oracle would still require agreement on invalid inputs and a
relation between every observable trace and the specification. Liveness also
needs explicit fairness, clock and recovery assumptions. Eventual delivery
alone cannot force a stopped validator to take a step.

## Appendix: Academic Literature & Standards

1. [The Lean 4 Theorem Prover and Programming Language](https://lean-lang.org/papers/lean4.pdf) — Leonardo de Moura, Sebastian Ullrich (2021).
2. [Verdi: A Framework for Implementing and Formally Verifying Distributed Systems](https://homes.cs.washington.edu/~ztatlock/pubs/verdi-wilcox-pldi15.pdf) — James R. Wilcox, Doug Woos, Pavel Panchekha, Zachary Tatlock, Xi Wang, Michael D. Ernst, Thomas Anderson (2015).
3. [IronFleet: Proving Practical Distributed Systems Correct](https://www.microsoft.com/en-us/research/publication/ironfleet-proving-practical-distributed-systems-correct/) — Chris Hawblitzel, Jon Howell, Manos Kapritsos, Jacob R. Lorch, Bryan Parno, Michael L. Roberts, Srinath Setty, Brian Zill (2015).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Kernel checking validates terms against definitions and assumptions. | Manifests record theorem and definition fingerprints. Mathlib uses a separate check. | `scripts/check-lean-formal-proofs` · `audit_axioms`, `kernel_replay`, `check_pfsh02` | A checked term gives no equivalence to a separately compiled Rust handler. |
| 2. Transfer invariants through explicit network semantics and verified transformations. | The node persists authorizations and reconstructs evidence across restarts. | `crates/node/src/consensus_v2_store.rs` · `persist_consensus_v2_prepare_authorization`, `consensus_v2_timeout_vote_once` | No verified transformer carries a model through file I/O, crashes and message loss here. |
| 3. Refinement connects distributed steps to an abstract service, including progress obligations. | Certified replay and durable publication are separately tested. | `crates/node/src/keyed_ledger/certified.rs` · `verify_with_genesis_hash` and `crates/state_engine/src/store.rs` · `publish` | Service linearizability and liveness across the two components remain unproved. |
