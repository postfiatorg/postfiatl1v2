# What the Lean proofs establish

A theorem in this tree describes a Lean definition under stated hypotheses. To
use it for a Rust transaction, first identify the model, compare its source
pins with the implementation, then check how inputs, errors and persistent
effects correspond. A matching file hash establishes identity of bytes. It
does not prove that the model is a refinement of those bytes.

## Model inventory

The source check covers **56 SHA-256 pins**. The five standalone packages
account for 55 pins. The remaining pin binds PFSH02 to
`docs/security/peel-binius-shielded-pq-payments.md`.
Shared files count once per manifest that references them.

The five standalone packages passed kernel replay with `lean4checker v4.20.0`.
Their manifests match **600 theorems and 2,098 definitions**. All five
executables passed, as did **53/53 checker self-test fixtures**. The PFSH02
Mathlib build has a separate job and its declarations are excluded from those
totals. Each row comes from `formal/lean/<suite>/lean-check.toml`.

| Suite | Theorem entries | Definition entries | Matching source pins | Example of the scope |
| --- | ---: | ---: | ---: | --- |
| `account-gov-v1` | 59 | 182 | 10/10 | `AccountGovV1.allBoundsBefore_mono` concerns modeled bounds. |
| `bridge-finality` | 106 | 585 | 15/15 | `BridgeFinality.VerifierV2.v2_inductive_committee_ancestry_soundness` reasons about committee ancestry. |
| `consensus-v2` | 191 | 452 | 8/8 | `ConsensusV2.CompactVoteSet.decode_encode_eq` is a codec property. |
| `fastpay-v3` | 135 | 517 | 7/7 | `FastPayV3.activeProfileCaps_post_activation` concerns a profile after activation. |
| `navcoin-vault` | 109 | 362 | 15/15 | `NavcoinVault.AssocMap.allPosVals_credit` concerns a modeled map update. |
| `PFSH02` | 112 | 122 | 1/1 | `PFSH02.AuthAndPrivacy.mode3_forge_dichotomy` has a security document as its source pin. |

These proofs cover hand-written Lean models. Review changes in the referenced
files against the modeled assumptions before updating a pin. The PFSH02
source check covers its specification alone.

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

## Executable consensus conformance

The node test job in `.github/workflows/rust-ci.yml` runs
`crates/node/tests/lean_consensus_v2_conformance.rs` with Lean 4.20.0.
To export and replay the same trace locally, run

```sh
CONSENSUS_V2_TRACE=/tmp/consensus.trace cargo test -p postfiat-node --test lean_consensus_v2_conformance
(cd formal/lean/consensus-v2 && lake exe consensus_v2_check --trace /tmp/consensus.trace)
```

For one validator at height 1 in a four-member committee, the test records
`pre_state|action|decision|post_state`. It reads the three round floors,
lock, high QC, signer marks and stored timeout votes from disk. The compiled
`ConsensusV2/Conformance.lean` starts from `initialSafetyState` and computes
the entire expected sequence independently. Missing, extra or unequal rows
fail the check. Two negative runs change one decision to allow equivocation
or erase one recovered lock. Each must fail at the edited row.

The test kills and reopens the socket signer backed by `validator_signer_guard.rs`.
Consensus marks live in `state.json`. The separate `lanes.wal` covers other lanes.
The test calls `create_consensus_v2_prepare_vote`, `create_consensus_v2_precommit_vote`
and `create_consensus_v2_timeout_vote` in `consensus_v2_finality.rs`. It covers
retries, conflicting votes, a stale view and two next-view proposals. A verified
timeout quorum that excludes the lone lock permits a vote for the other block.
The durable round floor then rejects a second prepare for the original block
in that view. With a stored timeout, recovery returns
the identical signed vote without accessing a signing key. If signing
fails after the safety write, the mark alone prevents signing on retry.

The 33 rows include a signed compact QC checked on both sides of activation
and 13 codec cases comparing wire bytes, profile limits, decoding and slot checks.
The trace trusts the Rust exporter, signature verification, the compilers and
the filesystem. It maps verified blocks and QCs to symbolic IDs and uses fixed
signature bytes for codec cases. Lean does not verify cryptography or disk barriers.

## Where the model stops

| Rust boundary | Repeatable observation | Obligation left open |
| --- | --- | --- |
| `crates/types/src/compact_vote.rs` · `CompactVoteDecodePolicy::for_profile` | Trace checks include V1, both V2 caps, malformed headers, positions, lengths and committee binding. | Relate every accepted and rejected byte string to the modeled decoder. |
| `crates/node/src/consensus_v2_store.rs` · `consensus_v2_timeout_vote_once` | The trace distinguishes a mark alone from a stored vote and reopens the referenced prepare QC. | Cover every crash point, arbitrary QC graphs and network delivery. |
| `crates/node/src/keyed_ledger/certified.rs` · `execute` and `crates/state_engine/src/store.rs` · `publish` | `crates/state_engine/tests/durability.rs` exercises `durable_tip_reads_the_published_record_after_reopen_and_at_a_cut`. | Relate the certified parent, ordered effects, rejected fees, journal sync and client-visible result through retries and epoch changes. |
| `crates/execution/src/nav_overlay.rs` · `projected` | `crates/execution/src/nav_overlay_tests.rs` · `n21_same_block_gross_and_exposure` checks a concrete ordering. | A lemma on crediting an abstract map does not bound total liabilities across backing buckets. |
| `crates/privacy_binius/src/lib.rs` · `verify_l1_abortable_classified` | `published_statements_verify_on_this_arithmetic_backend` exercises published inputs. | Neither vectors nor an abstract forgery reduction prove correspondence for optimized arithmetic, transcript parsing and abort paths. |

**Full static Rust-to-Lean refinement remains future work.** The executable
check establishes agreement on this corpus. Proof-producing extraction and
a relation covering all inputs, storage faults, epoch handoffs and external
contracts are still open. Liveness also needs explicit fairness, clock and
recovery assumptions. Eventual delivery alone cannot force a stopped validator
to take a step.

[IronFleet](https://www.microsoft.com/en-us/research/publication/ironfleet-proving-practical-distributed-systems-correct/)
illustrates the stronger refinement and progress obligations. Separate tests
of certified replay and durable publication do not establish service
linearizability or liveness across those components.

## Appendix: Academic Literature & Standards

1. [The Lean 4 Theorem Prover and Programming Language](https://lean-lang.org/papers/lean4.pdf) — Leonardo de Moura, Sebastian Ullrich (2021).
2. [Verdi: A Framework for Implementing and Formally Verifying Distributed Systems](https://homes.cs.washington.edu/~ztatlock/pubs/verdi-wilcox-pldi15.pdf) — James R. Wilcox, Doug Woos, Pavel Panchekha, Zachary Tatlock, Xi Wang, Michael D. Ernst, Thomas Anderson (2015).
3. [Formal Model Guided Conformance Testing for Blockchains](https://arxiv.org/pdf/2501.08550) — Filip Drobnjaković, Matija Kuprešanin, Pavle Subotić, Amir Kashapov, Bernhard Scholz (2025).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Kernel checking validates terms against definitions and assumptions. | Manifests record theorem and definition fingerprints. Mathlib uses a separate check. | `scripts/check-lean-formal-proofs` · `audit_axioms`, `kernel_replay`, `check_pfsh02` | A checked term gives no equivalence to a separately compiled Rust handler. |
| 2. Transfer invariants through explicit network semantics and verified transformations. | The node persists authorizations and reconstructs evidence across restarts. | `crates/node/src/consensus_v2_store.rs` · `persist_consensus_v2_prepare_authorization`, `consensus_v2_timeout_vote_once` | No verified transformer carries a model through file I/O, crashes and message loss here. |
| 3. Generate traces from each side and check the other side against them, including intermediate states. | Lean computes expected rows for a fixed Rust trace. Two mutations must fail. | `crates/node/tests/lean_consensus_v2_conformance.rs` · `export` and `ConsensusV2/Conformance.lean` · `accepts` | No systematic exploration in both directions. Matching the corpus leaves untested schedules and crash points open. |
