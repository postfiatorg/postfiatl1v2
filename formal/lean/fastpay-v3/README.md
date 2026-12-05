# FastPay v3 recovery: a hand-written Lean 4 model

This package is a hand-written Lean 4 model of FastPay v3 ordered recovery: the reveal and
decision rules in `crates/execution/src/owned_transfer_recovery.rs`. It is not mechanically
linked to the Rust code. Lean checks the theorems about the model; it does not check that the
model matches the Rust. The model was written by reading the Rust, and it helped find three
bugs in it (PR #366).

- 82 public theorems (95 with private lemmas), kernel-checked, standard axioms only (`propext`, `Classical.choice`,
  `Quot.sound`). No `sorry`, `admit`, `native_decide` or custom axiom.
- 27 executable model checks (`lake exe fastpay_v3_check`).
- Lean `v4.20.0`, no Mathlib. Every warning is an error (`lakefile.toml`).

## What is modelled

Two versions of the two recovery functions:

| Model | Rust function | Rule set |
| --- | --- | --- |
| `recordRecoveryRevealLive`, `executeRecoveryDecisionLive` | `record_fastpay_recovery_reveal_v1`, `execute_fastpay_recovery_decision_v1` | historical rules, `main` at commit `cade001b2`; still run before recovery v2 activates |
| `recordRecoveryRevealFixed`, `executeRecoveryDecisionFixed` | `record_fastpay_recovery_reveal_v2`, `execute_fastpay_recovery_decision_v2` | recovery v2 (PR #366), from `fastpay_recovery_v2_activation_height` |

The fixed model mirrors the Rust v2 order of checks: a reveal is looked up by
`(lock_id, order_digest)` before the capacity check, and a duplicate is still verified; a
decision authenticates the owner before an idempotent replay, answers a replay only for the
fence's owner, deduplicates reveals by `order_digest`, and cancels only with no overlapping
reveal and a quorum of cancel attestations.

## The bugs

| Bug | Historical rule | Counter-example (historical model) | Fixed-model result |
| --- | --- | --- | --- |
| 1. Cross-lock cancellation | A cancel needed no validator evidence, and ignored other locks' certificates. | `live_cross_lock_cancellation_exploit` (A revealed, then cancelled by shadow B); `live_cross_lock_cancel_before_reveal_window` (B cancelled at 102, before A can be revealed at 111) | `certified_payment_cannot_be_cancelled`, `traceFixed_certified_payment_never_cancelled`, `fixed_refuses_reviewer_cross_lock_cancel`, `fixed_blocks_cross_lock_cancellation` |
| 2. Two quorum subsets deadlock recovery | Reveals deduplicated by certificate digest; two subsets of one order gave two reveals and the decision refused forever. | `live_multisubset_reveal_deadlock_general`, `live_multisubset_reveal_deadlock_6v` | `fixed_reveal_batch_multisubset_invariant`, `fixed_recovery_confirm_liveness`, `fixed_6v_multisubset_succeeds` |
| 3. Duplicate reveal refused at a full table | Capacity was checked before deduplication. | `live_capacity_check_before_dedup_bug` | `fixed_reveal_idempotent_multisubset` |

A first version of the Bug 1 fix only refused a cancel when a conflicting certificate was
already revealed. The reviewer's counter-example `fixed_model_still_allows_cross_lock_cancel`
showed that a shadow order whose recovery window closes before the certificate can be revealed
still cancelled it. In the current model that statement is false:
`fixed_refuses_reviewer_cross_lock_cancel` proves that no list of cancel attestations lets the
shadow cancel succeed when `certA_subset1` is a valid certificate and honest quorum
intersection holds, and `fixed_refuses_unattested_shadow_cancel` shows the concrete refusal.

## The main property and its assumption

`certified_payment_cannot_be_cancelled`: if a quorum certificate for order A verifies, then any
decision that creates a new cancelled fence over one of A's inputs cancels A's own lock. A's own
lock is cancelled only after its reveal window closed with no reveal; a revealed A is confirmed
instead (`fixed_recovery_confirm_liveness`). `traceFixed_certified_payment_never_cancelled`
extends this to every trace of the fixed state machine.

Assumptions, all explicit hypotheses:

- `2 * quorum > committee size + f`, at most `f` faulty validators (with Rust's quorum
  formula this is `n ≥ 3f + 1`, see `certified_payment_cannot_be_cancelled_bft`).
- `HonestVoteAttestLock`: an honest validator never signs both a vote for an order and a cancel
  attestation for a different lock on an overlapping input. In Rust this is the durable lock
  table that `owned_sign_v3` and `owned_cancel_attest_v3` share; the model does not contain
  that table, it assumes its effect.
- Signatures are unforgeable: a signature that verifies is treated as signed by that validator.

`honest_vote_attest_lock_is_satisfiable` shows the assumptions hold together with a valid
certificate and a successful attested cancel, so the theorems are not vacuous.

## Theorem classes

- Counter-examples on the historical model: `live_multisubset_reveal_deadlock_general`,
  `live_multisubset_reveal_deadlock_6v`, `live_cross_lock_cancellation_exploit`,
  `live_cross_lock_cancel_before_reveal_window`, `live_capacity_check_before_dedup_bug`.
- Invariants that hold for the old code too, so they are not evidence for the fix: value
  conservation (`Conservation.lean`, including `recordRecoveryRevealLive_conserves` and
  `executeRecoveryDecisionLive_conserves` for the historical rules) and the fence invariants
  (`Safety.lean`: `stepFixed_safety`, `traceFixed_safety`, `fenced_persistent_step`,
  `no_conflicting_fences_for_ref`, `fenced_blocks_transfer_cert`, `fenced_blocks_unwrap_cert`,
  `confirmed_transfer_blocks_replay`, `cancelled_fence_advances_version`), and the quorum
  lemmas (`Quorum.lean`).
- Theorems that restate the fix's own check as a hypothesis, so they say little beyond the
  code: `fixed_blocks_cross_lock_cancellation` (assumes an overlapping reveal),
  `fixed_reveal_idempotent_multisubset` (assumes the lookup finds the reveal),
  `fenced_blocks_new_decision` (assumes a fenced input), `fixed_recovery_cancel_liveness`
  (assumes the attestation check passes).
- Theorems about the fix with real content: `certified_payment_cannot_be_cancelled`,
  `certified_payment_cannot_be_cancelled_bft`, `traceFixed_certified_payment_never_cancelled`,
  `cancel_attestations_exclude_conflicting_certificate`, `fixed_refuses_reviewer_cross_lock_cancel`,
  `fixed_reveal_batch_multisubset_invariant`, `fixed_recovery_confirm_liveness`.
- Helper and outcome lemmas: the rest (`FixedSpec.lean` and the list lemmas).

## What the model omits

- Hashes are modelled as identity: `lock_id` is the order preimage, `order_digest` the order,
  `certificate_digest` a structure. Collisions are impossible by construction.
- Signatures are abstract predicates in the context (`verifyOwnerSig`, `verifyValidatorSig`,
  `verifyAttestationSig`); the fixtures use simple arithmetic, not ML-DSA.
- Validator lock tables are not modelled; `HonestVoteAttestLock` assumes their effect.
- One committee. The Rust rule that picks the one committee whose orders can still be
  certified or revealed at the decision height (`fastpay_cancel_relevant_committees`, and the
  wait while two are relevant after a rotation) is not modelled, nor are attestation domain and
  epoch fields, committee rotation, or cross-epoch certificates.
- Fee v1 (`fastpay_fee_v1_activation_height`), the input-count cap, memos and the owned-object
  per-account cap.
- Block anchoring, the consensusless fast path's checkpoints, mempool and replay order, and the
  activation gate itself: the model has the two rule sets side by side, not the height switch.
- Reveal pruning (there is none in Rust either; the table is capped at 4096 for ever).
- The Rust decision keeps the reveal with the smallest certificate digest after deduplication;
  the model keeps the last one. Both apply the same order.

## Reproduce

```bash
cd formal/lean/fastpay-v3
lake build                               # warnings are errors
lake env lean FastPayV3/Verify.lean      # prints the axioms of the headline theorems
lake exe fastpay_v3_check                # 27 executable model checks
```

`lean-check.toml` pins the SHA-256 fingerprint of every theorem statement (95, including private
lemmas) and every transitively referenced package-local definition (359) for
`scripts/check-lean-formal-proofs` (PR #369). The checker builds with `--wfail`, audits the axioms
of every declaration, replays every module with lean4checker `v4.20.0`, verifies every theorem and
definition fingerprint as an exact match, and runs `fastpay_v3_check`. Refresh the manifest tables
with `scripts/check-lean-formal-proofs --print-theorems formal/lean/fastpay-v3`.

## Compare recovery fence history with Rust

Run `scripts/check-fastpay-fence-parity` from the checkout with the pinned Lean and Rust toolchains. The Rust test starts the Lean fixture as a separate process and executes the same three decisions through the activated Rust transaction path. Six validators, quorum five, epoch seven: reveal A at height 111, confirm A at 120, replay A at 121, then cancel the separate input of order C with five attestations at 122. Both inputs belong to Alice. The inputs are distinct.

The test compares the ordered list after each decision, including order identity, operation, origin, epoch, decision, decision height, input references and next versions. It also compares the live version of C’s input. Fixture labels map the two lock identities and object identifiers across representations. Each side verifies the confirmed order and certificate against its own fixture. The test checks a separate reversed final history with the same comparator and requires the first mismatch at index zero.

**Maintainer review question.** If multiple certificates represent one order, does protocol compatibility require both implementations to retain the same certificate? Rust selects the smallest certificate digest during decision deduplication; Lean keeps the last representative. This fixture supplies exactly one certificate. It tests the covered decisions while leaving that policy question open.
