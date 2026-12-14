# Option D Account Governance (`AccountGovV1`): Lean 4 Model and Proofs

This package is a zero-dependency Lean 4 (`v4.20.0`) formal model and proof
suite for Post Fiat's Option D dual-scheme root/everyday account governance
architecture (`SLH-DSA-SHA2-256s` offline root authority + `ML-DSA-87` /
`SLH-DSA-SHAKE-256s` everyday key appointments, epoch monotonicity,
revocation/rotation exclusivity, `SpendingMeter`, `FastPayGuardEdit`,
`DepositWitness` R1 wrap-boundary guard, direct-deposit recovery exclusivity,
and replay impossibility from `#556/#567/#568/#616`).

**Model scope.** The pinned model covers the original first appointment with
ML-DSA-87. The Rust implementation also permits an effective successor at
first appointment after retirement and a countersigned replacement of the
signing root. These transitions are outside the existing proofs. Source
digests track the reviewed Rust files separately from theorem and definition pins.

Run it with Lean 4.20.0:

```bash
cd formal/lean/account-gov-v1
lake build --wfail                         # warnings are errors
lake env lean AccountGovV1/Verify.lean     # prints axioms of every listed theorem
lake exe account_gov_v1_check              # executable lifecycle & boundary checks
```

From the repository root, run the full verification suite across all 5 model packages:

```bash
scripts/check-lean-formal-proofs
```

To compare Rust and Lean, run
`cargo test --locked -p postfiat-execution --features new-devnet-accounts --test lean_account_gov_v1_conformance -- --nocapture`.
The test builds the opt-in account profile and starts with one appointed key.
`account_gov_v1_check --trace FILE` compares guard edits, spending windows,
epoch intervals, root sequences and signed direct deposits across retirement
with `AccountGovV1/Conformance.lean`. Guard and meter operations begin after
envelope authentication. The outer everyday sequence commit is outside this
projection. Rust verifies the direct deposit witness and commits its root sequence.

## Package Layout

- `AccountGovV1/Types.lean` — `SignatureScheme`, `ChainHash`, `RootAddress`
  (`pf<64-hex>` canonical validator), `KeyEpoch`, `SpendingMeter` (`afterDebit`),
  `FastPayGuardConfig`, `FastPayGuardEdit` (`effectiveLimit`),
  `EverydayKeyAppointment`, `SignedEnvelope`, `DepositWitness`,
  `DirectDepositWitness`, `RootAuthority`, `AccountState`, and
  `AccountGovernanceAction`.
- `AccountGovV1/StateMachine.lean` — deterministic transition semantics for
  `AppointEverydayKey` (initial `epoch = 0 -> 1` and rotations
  `epoch -> epoch + 1`), `RevokeEverydayKey`, `EditFastPayGuard`,
  `CheckEverydaySpend`, `VerifyDepositWitness` (R1 wrap-boundary guard), and
  `VerifyDirectDeposit`, plus the structural invariant `AccountState.Valid`.
- `AccountGovV1/Safety.lean` — machine-checked proofs of all safety invariants.
- `AccountGovV1/Verify.lean` — `#print axioms` audit for all 59 pinned theorems.
- `Main.lean` — executable checks (`account_gov_v1_check`) exercising the full
  lifecycle, failure matrix, and invariant checker.

## Transparent envelope correspondence

[Transparent Transaction Envelope v1](../../../docs/specs/transparent-transaction-envelope.md#which-key-signs)
§2 defines root and everyday signing roles. Its [§7 proof table](../../../docs/specs/transparent-transaction-envelope.md#lean-4-and-executable-checks)
relies on the appointment, spend, validity and revocation results below.
The model starts with a decoded envelope. It does not establish the byte
encoding, signature algorithm, ordered fee claim or ledger commitment.

## Theorem index

[Verify.lean](AccountGovV1/Verify.lean) audits the following declarations
in the `AccountGovV1` namespace. [Safety.lean](AccountGovV1/Safety.lean)
contains the transition proofs. [Conformance.lean](AccountGovV1/Conformance.lean)
proves `Conformance.accepted_trace_exact` for the finite trace.

- **Root and action postconditions** (§2 and §7) include
  `verifyRootEnvelope_ok_iff`, `applyAppointEverydayKey_ok`,
  `applyRevokeEverydayKey_ok`, `applyEditFastPayGuard_ok`,
  `applyCheckEverydaySpend_ok` (authority, exact next sequence and updated meter),
  `applyVerifyDepositWitness_ok` and `applyVerifyDirectDeposit_ok`.
- **Meter updates** use `spending_afterDebit_ok` and
  `spending_afterDebit_preserves_limit`.
- **History helpers** cover interval closure and ordering
  (`closeTail_length`, `closeTail_append_singleton`, `closeTail_of_allClosed`,
  `closeTail_allClosed_of_valid`, `allClosedBefore_mono`, `allBoundsBefore_mono`,
  `allBoundsBefore_closeTail_append`, `epochNumbers_closeTail`,
  `epochNumbers_append_singleton`, `keyEpoch_contains_shrink`, `mem_closeTail_cases`)
  and uniqueness (`disjoint_closeTail`, `disjoint_append_singleton`,
  `filter_eq_nil_of_all_false`, `disjoint_activeEpochsAt_le_one`,
  `allClosed_openEpochs_nil`, `openEpochs_append_singleton_open`).
- **State invariant preservation**: `initAccount_valid`, `step_preserves_valid`,
  `steps_preserves_valid`.
- **Epoch monotonicity**: `epoch_monotone_step`, `epoch_monotone_steps`,
  `epoch_strictly_monotone` (every appointment/rotation strictly increments
  `epoch` by 1 and no subsequent trace ever rolls it back),
  `guard_edit_epoch_strictly_monotone`.
- **Revoked/superseded epoch impossibility & exclusivity**:
  `revoked_epoch_cannot_authorize_tx`, `superseded_epoch_permanently_invalid`,
  `revocation_and_rotation_mutually_exclusive`.
- **Single active everyday key**: `single_active_everyday_key_per_account`
  (at every block height `h`, at most one epoch in `authority.epochs` contains
  `h`, and at most one epoch is open).
- **Root-only governance authority**:
  `appoint_requires_valid_root_signature_and_consent`,
  `everyday_key_cannot_self_appoint`,
  `fastpay_guard_edit_requires_root_authority`,
  `everyday_key_cannot_edit_fastpay_guard`,
  `revoke_requires_root_authority`,
  `fastpay_guard_edit_effective_limit_spec`.
- **`SpendingMeter` window accounting & cap enforcement**:
  `spending_meter_enforces_window_cap`, `spending_meter_window_monotone`,
  `spending_meter_rejects_invalid_height_or_rollback`,
  `spending_meter_resets_on_new_window`, `spending_meter_zero_debit_allowed`,
  `checkEverydaySpend_enforces_window_cap`.
- **R1 wrap-boundary & direct-deposit witness safety**:
  `guarded_deposit_requires_root_witness`,
  `guarded_deposit_without_root_fails_closed`,
  `unguarded_deposit_rejects_spurious_root_tail`,
  `deposit_witness_dual_vs_recovery_exclusive`.
- **Sequence monotonicity, replay impossibility & address immutability**:
  `sequences_monotone_step`, `sequences_monotone_steps`,
  `sequence_monotonicity_prevents_replay`,
  `root_address_binding_immutable_step`, `root_address_binding_immutable`.

## Scope & Modeling Assumptions

- **Hand-written model of Rust sources**: models the pinned Rust files in
  `[sources]`, alongside the envelope spec and `crates/execution/src/verification.rs`
  for verification reuse. These include `crates/types/src/root_accounts.rs`,
  `crates/types/src/root_accounts/address.rs`,
  `crates/types/src/root_accounts/deposit.rs`,
  `crates/types/src/account_owned_asset_types.rs`,
  `crates/types/src/market_nav_asset_types.rs`,
  `crates/types/src/transactions_mempool_receipts.rs`,
  `crates/execution/src/root_accounts.rs`,
  `crates/execution/src/deposit_authority.rs`,
  `crates/execution/src/entrypoints.rs`, and the R1 wrap-boundary check in
  `crates/execution/src/owned_transfer.rs`. Gate 12 (`[sources]`) detects drift
  whenever any of these pinned Rust files change.
- The `db159c4e1` review found no change to key appointment, revocation,
  spending windows or deposit witness rules. FastPay object versions and
  verification work budgets are outside this account model. The Orchard
  funding binding applies to a separate transfer path.
- **Cryptographic abstraction**: `SLH-DSA-SHA2-256s`, `ML-DSA-87`, and
  `SLH-DSA-SHAKE-256s` signature verification and consent verification are
  modeled as boolean validity predicates bound to signer scheme, key hex, epoch,
  and sequence; unforgeability of the underlying NIST FIPS 204/205 primitives is
  assumed.
- **Unbounded `Nat` arithmetic**: `SpendingMeter` and sequence/epoch counters
  use Lean `Nat` rather than `u64`/`u128` overflow bounds; checked overflow
  rejection in Rust is strictly more restrictive than `Nat`.
