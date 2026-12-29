# FastPay v3 recovery: a hand-written Lean 4 model

This package models FastPay v3 settlement, ordered recovery and record pruning in
`crates/execution/src/owned_transfer_recovery.rs`. Lean proves properties of the
hand-written model. A differential test compares the model with signed Rust executions
on fixed traces. The original model helped find three bugs in the Rust code (PR #366).

- 159 theorem statements including private lemmas, kernel-checked, standard axioms only (`propext`, `Classical.choice`,
  `Quot.sound`). No `sorry`, `admit`, `native_decide` or custom axiom.
- 43 executable model checks (`lake exe fastpay_v3_check`).
- Lean `v4.20.0`, no Mathlib. Every warning is an error (`lakefile.toml`).

## What is modelled

Two versions of the two recovery functions:

| Model | Rust function | Rule set |
| --- | --- | --- |
| `recordRecoveryRevealLive`, `executeRecoveryDecisionLive` | `record_fastpay_recovery_reveal_v1`, `execute_fastpay_recovery_decision_v1` | historical rules, `main` at commit `cade001b2`; still run before recovery v2 activates |
| `recordRecoveryRevealFixed`, `executeRecoveryDecisionFixed` | `record_fastpay_recovery_reveal_v2`, `execute_fastpay_recovery_decision_v2` | recovery v2 (PR #366), from `fastpay_recovery_v2_activation_height` |

With pruning and vote pricing off, the fixed model follows the Rust v2 checks. A reveal is looked up by
`(lock_id, order_digest)` before the capacity check, and a duplicate is still verified; a
decision authenticates the owner before an idempotent replay, answers a replay only for the
fence's owner, deduplicates reveals by `order_digest`, and cancels only with no overlapping
reveal and a quorum of cancel attestations.

At `db159c4e1`, `recordRecoveryRevealWithRules` adds current-input checks when pruning is active and rejects duplicate orders when vote pricing is active. The batch liveness result uses the original v2 admission rules. It does not promise admission of duplicate paid filings.

`mintVersion` uses version 1 before activation. Afterwards it takes the maximum of the global floor and the successor of each retained input version for the same ID. `mintVersion_above_retired` assumes the floor was raised over the retired inputs. The arithmetic covers successful non-overflowing mints.

## Permanent redemption and pruning

[Redemption.lean](FastPayV3/Redemption.lean) verifies the certificate at expiry and records the
actual L1 decision height. `permanent_redemption` requires a funded, verified, live claim and
fence capacity. Its conclusion holds at every included height from activation and close onward.
The model uses the existing single-committee and native-value abstractions. The caller supplies
the applicable authority and fee policy. The new decision replay rule covers confirmations
without cancel evidence. The historical cancellation proofs below concern recovery v2.

[Pruning.lean](FastPayV3/Pruning.lean) models the active collector and the busy-block pre-pass
on ledgers with unique object IDs and fence locks. It proves preservation of live claims and
unresolved live reveals, protection of current effects and exclusion of previously fenced versions.
The mint floor rises above retired inputs, including when their IDs can be reused.

[Conformance.lean](FastPayV3/Conformance.lean) runs 60 transitions independently of Rust.
Rust verifies ML-DSA signatures and binds symbolic IDs to keys, output hashes and complete
certificate bodies. Each row compares the action, outcome, receipt fees where applicable,
and both FastPay states (account balance, objects by ID, ordered reveals and fences, mint
floor and cumulative burn). Four mutations must fail at the changed row. These fixtures
exercise native transfers on the legacy account profile. They do not test unwrap or rotation.

## The signer's record and pruning it

[SignerRecord.lean](FastPayV3/SignerRecord.lean) models the validator signer's lane record
(`reserve_fastpay`): one lock for each input version. `HonestSingleLock` and
`HonestVoteAttestLock` assume its effect. `tombstones_give_both_locks` derives both from it.

Issue #384 proposes pruning by recovery-close height. It tags each input entry with its lock, so
the model lets the entry go when that lock closes. `close_pruning_signs_again` shows that the key
then signs a second order for the same input, whatever margin is added to the pruned height. Once
permanent redemption is active the first certificate stays payable, so
`close_pruning_two_certificates` has two complete certificates from signers that all pruned this
way, and settling one voids the other. The ledger still pays the input once. An honest node
refuses the second order from its own lock table, so this takes a compromised node at each
signer, the case the separate signer exists for.

| What may be dropped | Result |
| --- | --- |
| Everything about a closed order | `HonestSingleLock` fails (`close_pruning_breaks_single_lock`) |
| Everything except the input reference | Both hold (`tombstones_give_both_locks`) |
| Also inputs the finalized ledger has retired | No complete certificate conflicts with a payment that is still redeemable (`dropping_retired_keeps_live_claims`) |

Keeping the whole input entry, as the Rust signer test does, comes to the same as the second row:
the key signs the same claims either way (`tombstones_sign_as_kept_entries`). That needs step 2 of
the issue, which refuses every order that closes at or below the pruned height. Without it, a kept
entry would let the key sign the closed order again. The model applies step 2 to cancel attestations
too, but a real one names only its lock id. There a kept entry repeats an attestation for the closed
lock and a tombstone refuses it. Neither signs for a second lock.

The last rule needs the signer to know which inputs are retired, which it cannot learn from its
own record. The model covers votes and cancel attestations. It leaves out acknowledgements,
fence statuses, v2 orders, disk writes and crashes.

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
  table that `owned_sign_v3` and `owned_cancel_attest_v3` share. The settlement model assumes
  its effect; `SignerRecord.lean` derives it for the signer's own record.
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
- Compact recovery, Option D epoch authority & guards, and minimum fee floor (`CompactRecovery.lean`,
  27 public theorems):
  - Height-gated activation (`fastpay_compact_recovery_activation_height`), root-key profile gating,
    profile cap switch `(7, 16) -> (25, 64)`, and exact ML-DSA-87 wire-size arithmetic verifying
    compact reveal (`116,398` B) and compact cancel (`116,425` B) fit within `131,072` B while `N = 30`
    exceeds it (`compact_size_bound_25v_64inputs_le_131072`, `compact_reveal_exact_25v_64inputs`,
    `compact_cancel_exact_25v_64inputs`, `compact_cancel_30v_exceeds_131072`,
    `activeProfileCaps_pre_activation`, `activeProfileCaps_post_activation`).
  - Compact binary reveal/cancel round-trip, canonical uniqueness (refusing non-minimal lock IDs and
    explicit attestations), signed preimage preservation, identical ledger step equivalence, and refusal
    below activation or outside the root-key profile (`compact_expand_roundtrip`,
    `expand_compact_roundtrip`, `compact_expand_injective_on_canonical`,
    `compact_expand_preserves_signed_preimage`, `compact_and_legacy_produce_identical_ledger_step`,
    `compact_rejected_below_activation_or_non_root_profile`).
  - Option D epoch-bound FastPay authority across everyday key rotation (R3), rejection of uncertified
    votes on superseded epochs, spending-meter guard enforcement, guarded deposit root approval, and
    unwrap change-object root-owner preservation (`certified_fastpay_settles_across_everyday_key_rotation`,
    `uncertified_vote_rejected_after_epoch_supersede`, `fastpay_guard_blocks_everyday_spend_above_limit`,
    `fastpay_guard_enabled_requires_root_approval`, `change_object_preserves_root_owner`).
  - Sui-inspired minimum fee floor `25 + ceil(bytes/512) + max(0, outputs - inputs)*1000 + inputs`:
    strict positivity, monotonicity in bytes and outputs, net new-object surcharge, and exact match
    with all five Rust `train_a_regression_tests.rs` vectors (`fastpayMinimumFeeAtoms_pos`,
    `fastpayMinimumFeeAtoms_mono_bytes`, `fastpayMinimumFeeAtoms_mono_outputs`,
    `fastpayMinimumFeeAtoms_mono_bytes_outputs`, `fastpayMinimumFeeAtoms_net_new_object_surcharge`,
    `fastpayMinimumFeeAtoms_regression_vectors`).
- Helper and outcome lemmas: the rest (`FixedSpec.lean` and the list lemmas).

## What the model omits

- Hashes are modelled as identity: `lock_id` is the order preimage, `order_digest` the order,
  `certificate_digest` a structure. Collisions are impossible by construction.
- Signatures are abstract predicates in the context (`verifyOwnerSig`, `verifyValidatorSig`,
  `verifyAttestationSig`); the fixtures use simple arithmetic, not ML-DSA.
- The signer's record is modelled in `SignerRecord.lean` only. The other files assume its effect
  through `HonestSingleLock` and `HonestVoteAttestLock`. The node's own lock table is not modelled.
- `HonestVoteAttestLock` is the rule from before redemption v1: it excludes only a different lock.
  Under redemption v1 a cancel attestation is signed under `fastpay_cancel_reservation_id(lock)`,
  so a vote also excludes the cancellation of the same order. `tombstones_give_both_locks` covers
  the older rule only. Keeping the input entry gives the right answer for both.
- One committee. The Rust rule that picks the one committee whose orders can still be
  certified or revealed at the decision height (`fastpay_cancel_relevant_committees`, and the
  wait while two are relevant after a rotation) is not modelled, nor are attestation domain and
  epoch fields, committee rotation, or cross-epoch certificates.
- Memos validation, per-account owned-object soft cap (`MAX_OWNED_OBJECTS_PER_ACCOUNT_SOFT_CAP`),
  and wire-level byte parsing of hex/base64 strings (the compact codec is modeled structurally with
  explicit minimal/non-minimal encoding forms alongside exact ML-DSA-87 byte-size arithmetic).
- Block anchoring, the consensusless fast path's checkpoints, mempool and replay order, and the
  recovery v2 activation gate itself (`StateMachine.lean` keeps the v1/v2 rule sets side by side;
  `CompactRecovery.lean` models the compact recovery activation gate and `(7,16) -> (25,64)` cap switch).
- Verification work budgets, block inclusion and the atomic staging of both pruning passes.
- The Rust decision keeps the reveal with the smallest certificate digest after deduplication;
  the model keeps the last one. Both apply the same order.

## Reproduce

```bash
# From the repository root. Set FASTPAY_V3_TRACE to save the Rust rows.
cargo test -p postfiat-execution --test lean_fastpay_v3_conformance -- --nocapture
cd formal/lean/fastpay-v3
lake build                               # warnings are errors
lake env lean FastPayV3/Verify.lean      # prints the axioms of the headline theorems
lake exe fastpay_v3_check                # 43 executable model checks
```

`lean-check.toml` pins the SHA-256 fingerprint of every theorem statement (150, including private
lemmas) and every transitively referenced package-local definition (615) for
`scripts/check-lean-formal-proofs` (PR #369). The checker builds with `--wfail`, audits the axioms
of every declaration, replays every module with lean4checker `v4.20.0`, verifies every theorem and
definition fingerprint as an exact match, and runs `fastpay_v3_check`. Refresh the manifest tables
with `scripts/check-lean-formal-proofs --print-theorems formal/lean/fastpay-v3`.
