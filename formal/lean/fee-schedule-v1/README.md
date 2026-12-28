# `formal/lean/fee-schedule-v1`

Standalone Mathlib-free Lean 4.20.0 formalization of [`docs/specs/fee-schedule-v1.md`](../../../docs/specs/fee-schedule-v1.md) (`FeeScheduleV1`).

## Scope

Machine-checks the deterministic fee arithmetic, activation-height replay safety, zero-fee DoS elimination, CPU work-ratio coverage, monotonicity, 100% fee-burn conservation, pre-verification admission ordering, and unified per-block proof compute budget (`BLOCK_PROOF_COMPUTE_UNITS_MAX = 4,000`).

## Calibration

The [13-fixture study](../../../docs/status/fee-schedule-v1-provisional-measurements-20261215.md)
sets FastPay at 16 atoms per vote. Native Orchard uses
`max (6000 * actions) 14000` atoms and `max (125 * actions) 325` units per bundle.
AssetOrchard uses 42,000 atoms and 1,050 units per proof (84,000 and 2,100
for private primary and split swaps under v2). PQ Binius retains 4,500 base atoms and 250 units.

`v1_proof_fee_covers_cpu_work` proves a bound of at least `626 * 22` atoms for
every positive native action count, including the one-action case (`496 * 22`).
`v1_calibrated_fixtures` checks the follow-up payloads separately from the
24 canonical vectors. These are arithmetic checks. Timing and signed payload
size still require release measurements.

## Modules

- `FeeScheduleV1/Types.lean` — Transaction families, `FeeParams`, `v1Params`, `TxMetrics`, `ActivationConfig`, `BlockBudgetState`.
- `FeeScheduleV1/Schedule.lean` — `ceilDiv`, `minimumFee`, `effectiveActivationHeight`, `effectiveMinimumFee`, `txProofUnits`, `admitBlockTx`, `admitBlockSeq`, `applyFeeBurn`.
- `FeeScheduleV1/Safety.lean` — Machine-checked safety, proportionality, replay, burn, and block-budget theorems.
- `FeeScheduleV1/Conformance.lean` — Canonical 24-vector conformance checker and `--trace FILE` differential oracle interface.
- `FeeScheduleV1/Verify.lean` — `#print axioms` audit for every theorem.
- `Main.lean` — Executable `fee_schedule_v1_check` entrypoint.

## Build & Verify (Offline)

```bash
export PATH="$HOME/.elan/bin:$PATH"
(cd formal/lean/fee-schedule-v1 && lake build --wfail)
(cd formal/lean/fee-schedule-v1 && lake env lean FeeScheduleV1/Verify.lean)
(cd formal/lean/fee-schedule-v1 && lake exe fee_schedule_v1_check)
```
