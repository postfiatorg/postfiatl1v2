# What the Lean proofs establish

A theorem in this tree describes a Lean definition under stated hypotheses. To
use it for a Rust transaction, first identify the model, compare its source
pins with the implementation, then check how inputs, errors and persistent
effects correspond. A matching file hash establishes identity of bytes. It
does not prove that the model is a refinement of those bytes.

## Model inventory

Each `formal/lean/<suite>/lean-check.toml` pins theorem statements, definitions
and source files. A shared file counts once per manifest. PFSH02 uses the
separate Mathlib job. Run `scripts/generate-lean-inventory` to refresh this
table and `scripts/generate-lean-inventory --check` to check it without writing.

<!-- BEGIN generated Lean inventory -->

| Suite | Theorems | Definitions | Source pins | Rust comparison |
| --- | ---: | ---: | ---: | --- |
| `account-gov-v1` | 59 | 184 | 12 | [`lean_account_gov_v1_conformance`](../../crates/execution/tests/lean_account_gov_v1_conformance.rs) |
| `bridge-finality` | 131 | 729 | 33 | [`lean_bridge_finality_conformance`](../../crates/execution/tests/lean_bridge_finality_conformance.rs) |
| `cobalt-not-stuck` | 179 | 158 | 0 | — |
| `cobalt-v2` | 237 | 270 | 1 | — |
| `consensus-v2` | 193 | 453 | 10 | [`lean_consensus_v2_conformance`](../../crates/node/tests/lean_consensus_v2_conformance.rs) |
| `fastpay-epoch` | 147 | 280 | 1 | — |
| `fastpay-v3` | 150 | 615 | 14 | [`lean_fastpay_v3_conformance`](../../crates/execution/tests/lean_fastpay_v3_conformance.rs) |
| `fee-schedule-v1` | 18 | 166 | 6 | [`lean_fee_schedule_v1_conformance`](../../crates/execution/tests/lean_fee_schedule_v1_conformance.rs) |
| `navcoin-vault` | 109 | 362 | 18 | [`lean_navcoin_vault_conformance`](../../crates/execution/tests/lean_navcoin_vault_conformance.rs) |
| `PFSH02` | 120 | 125 | 7 | [`lean_pfsh02_conformance`](../../tools/pft-binius-shielded-pq/rust-prover/tests/lean_pfsh02_conformance.rs) |
| **10 suites** | **1,343** | **3,342** | **102** | |

The fee comparison covers **24** canonical fee and proof-unit pairs.

<!-- END generated Lean inventory -->

### What individual theorems cover

- In account governance, `applyCheckEverydaySpend_ok` requires the next sequence and updates the meter.
- In bridge finality, `solana_no_duplicate_deposit_credit` rules out duplicate credit for a modeled Solana deposit.
- In consensus, `timeout_blocks_signing` excludes fresh signing through the timeout mark.
- In FastPay, `permanent_redemption` assumes a live funded claim and inclusion.
- In the fee schedule, `canonical_vectors_exact` checks the expected fees and proof units.
- In NAVCoin, `strict_price_split_bound` bounds split payouts at one price.
- In PFSH02, `draw_in_domain` bounds each decoded Round 34 index.

Review changes in the referenced files against the modeled assumptions before
updating a pin. A passing source check alone says nothing about kernel replay
or trace results.

## Reproducing and interpreting the checks

Run from the repository root. The first command checks all suites without
building Lean. For proof checks, use Lean 4.20.0 and the pinned checker from
`formal/lean/lean4checker.sha256` via `LEAN4CHECKER` or `PATH`.

```sh
scripts/check-lean-formal-proofs --check-sources --strict-sources
scripts/check-lean-formal-proofs --self-test
scripts/check-lean-formal-proofs --strict-sources
(cd formal/lean && lake exe cache get)
scripts/check-lean-formal-proofs --pfsh02 --strict-sources
```

In `scripts/check-lean-formal-proofs`, `check_source_drift` compares file bytes.
`audit_axioms`, `check_manifest`, `kernel_replay` and `run_executables`
address separate questions about dependencies, statement fingerprints, kernel
acceptance and examples. `check_pfsh02` has a separate Mathlib path. See
`.github/workflows/lean-formal-verification.yml` for the actual jobs. A workflow
definition cannot establish branch protection, successful execution or the
results of an independent review.

## Executable comparisons

### Five state and transaction traces

Each Rust test exports observations for a fixed scenario. The matching
`Conformance.lean` computes `expected` independently. Its `accepts` requires
a nonempty list equal to the entire expected list. Each suite pins
`accepted_trace_exact`. A missing row, extra row or changed intermediate
decision fails even if the last balances agree. The tests first require a
match, then require each deliberate error to fail at its edited row.

| Suite | What crosses the Rust–Lean boundary | Negative checks |
| --- | --- | --- |
| Account governance | Guard edits after appointment, spending limits and deposit authority | 4 edits including accepting an over-limit debit and changing the post-deposit counter |
| Bridge finality | Solana mint amounts and cap, Beacon node checks, Arc proof and sync decisions, ledger consumption | 8 edits including accepting a capped mint and doubling a consumed amount |
| Consensus | Durable votes, signer decisions, lock recovery and compact vote encoding | 2 edits allowing a double vote or erasing a recovered lock |
| FastPay | The same actions with activation at 120, 121 and 122, including recovery reveals, fences and object state | 4 edits including treating a refused reveal as confirmed |
| NAVCoin | Reserve source binding, amounts and pledge exclusion | 3 edits including accepting a duplicate binding and a double pledge |

The five trace commands in `.github/workflows/lean-formal-verification.yml` run
the Rust producers and compiled Lean checkers. CI also checks each suite's
success message, so selecting zero tests is insufficient. The account and
NAVCoin harnesses use `crates/execution/tests/lean/mod.rs` to invoke the
specific ignored library producer with `new-devnet-accounts` enabled.

```sh
cargo test --locked -p postfiat-execution --features new-devnet-accounts --test lean_account_gov_v1_conformance -- --nocapture
cargo test --locked -p postfiat-execution --test lean_bridge_finality_conformance -- --nocapture
cargo test --locked -p postfiat-node --test lean_consensus_v2_conformance -- --nocapture
cargo test --locked -p postfiat-execution --test lean_fastpay_v3_conformance -- --nocapture
cargo test --locked -p postfiat-execution --features new-devnet-accounts --test lean_navcoin_vault_conformance -- --nocapture
```

For example, the account trace starts **after** appointment. Its spending
window covers heights 1–5 with a limit of 100. A debit of 60 at height 3
leaves 40. The attempt to debit 41 at height 4 fails, so 40 still succeeds
at height 5. Height 6 admits 100 in a new window. This checks the decision
and the state left by a refusal. The trace cannot establish that a real
appointment signature is valid. See `crates/execution/tests/lean/account_trace.rs`.

### Reading the consensus trace

To inspect the rows, set `CONSENSUS_V2_TRACE=/tmp/consensus.trace` for the
node command above. From `formal/lean/consensus-v2` run
`lake exe consensus_v2_check --trace /tmp/consensus.trace` to replay them.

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

The node job in `.github/workflows/rust-ci.yml` also includes this test.
The 33 rows include a signed compact QC checked on both sides of activation
and 13 codec cases comparing wire bytes, profile limits, decoding and slot checks.
The trace trusts the Rust exporter, signature verification, the compilers and
the filesystem. It maps verified blocks and QCs to symbolic IDs and uses fixed
signature bytes for codec cases. Lean does not verify cryptography or disk barriers.

A restart illustrates the abstraction. Rust reopens saved state. Lean's
`.restart` returns the same durable state. Agreement tests what survived
these chosen restarts. It assumes the exporter reads the right fields and
cannot show what happens during a torn write. The tests never generate a new
Lean schedule and drive Rust peers with it. Mutating output rows checks the
comparator, without exploring new network schedules.

### Fee schedule

Rust computes the minimum fee and proof units for each distinct label.
The Lean checker looks up the corresponding canonical vector and recomputes
both values. The test also changes individual fees or proof units and requires
the checker to reject each altered trace.

```sh
cargo test --locked -p postfiat-execution --test lean_fee_schedule_v1_conformance -- --nocapture
```

### PFSH02 Round 34 sampler

This comparison runs in the Mathlib job. Rust supplies three SHA-512
outputs to the Lean decoder. The test compares the PFSH03 parameters, prefix
decision and all 52 ordered draws for a winning nonce and a one-bit mutation.
A failed prefix must return 52 zeros. The test leaves hash computation in Rust.
General verifier correspondence and the proposed PFSH04 relation remain open.

```sh
cargo test --locked --manifest-path tools/pft-binius-shielded-pq/rust-prover/Cargo.toml --test lean_pfsh02_conformance -- --nocapture
```

## What PFSH02 proves about proximity

`formal/lean/PFSH02/Proximity.lean` models the two Round 34 column equations
for fixed challenges and 163 embedded rows. Over 2,097,152 points, distinct
polynomials of degree below 565 differ on at least 2,096,588 points
(`masked_rs_distance`). Two candidate pairs each passing on more than
1,048,858 columns must coincide (`unique_pair`).

The sampling bounds have different premises. With one winning 20-bit prefix
and 52 independent ideal draws with replacement, a fixed agreement set of
at most 1,048,858 points gives a joint probability below 2⁻⁷¹ per trial.
Under the stronger assumption `|good|² ≤ 2 × 565 × 2,097,152`,
`round34_grind_bound` gives less than 2⁻²⁷⁵ across 2²⁷ trials by a union
bound. This budget does not cap an adversary. `fixed_challenge_list` rules
out 87 distinct pairs all exceeding that agreement threshold. It does
not prove the assumption for the selected pair, correlated agreement,
SHA-512 behavior or soundness of the full Rust verifier.

## Where the model stops

| Rust boundary | Repeatable observation | Obligation left open |
| --- | --- | --- |
| `crates/types/src/compact_vote.rs` · `CompactVoteDecodePolicy::for_profile` | Trace checks include V1, both V2 caps, malformed headers, positions, lengths and committee binding. | Relate every accepted and rejected byte string to the modeled decoder. |
| `crates/node/src/consensus_v2_store.rs` · `consensus_v2_timeout_vote_once` | The trace distinguishes a mark alone from a stored vote and reopens the referenced prepare QC. | Cover every crash point, arbitrary QC graphs and network delivery. |
| `crates/node/src/keyed_ledger/certified.rs` · `execute` and `crates/state_engine/src/store.rs` · `publish` | `crates/state_engine/tests/durability.rs` exercises `durable_tip_reads_the_published_record_after_reopen_and_at_a_cut`. | Relate the certified parent, ordered effects, rejected fees, journal sync and client-visible result through retries and epoch changes. |
| `crates/execution/src/nav_overlay.rs` · `projected` | `crates/execution/src/nav_overlay_tests.rs` · `n21_same_block_gross_and_exposure` checks a concrete ordering. | A lemma on crediting an abstract map does not bound total liabilities across backing buckets. |
| `crates/privacy_binius/src/lib.rs` · `verify_l1_abortable_classified` | `published_statements_verify_on_this_arithmetic_backend` exercises published inputs. | Neither vectors nor an abstract forgery reduction prove correspondence for optimized arithmetic, transcript parsing and abort paths. |

**Full static Rust-to-Lean refinement remains future work.** A successful replay
establishes agreement only on that suite's projected observations. Proof-producing extraction and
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
| 3. Generate traces from each side and check the other side against them, including intermediate states. | Five suites require fixed Rust traces to match Lean and 21 targeted mutations to fail. | `crates/node/tests/lean_consensus_v2_conformance.rs` · `export` and `ConsensusV2/Conformance.lean` · `accepts` | No systematic exploration in both directions. Matching the corpus leaves untested schedules and crash points open. |
