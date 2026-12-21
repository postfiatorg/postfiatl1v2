# Ledger transition language

Research only. The [specification](../../specs/ledger-transitions-v1.md) asks when a program can safely reuse prior ledger checks. No validator change is proposed for release.

## Research record

- [x] Lock the specification on 21 December 2026 at the first passing full TIH result, 86.44/100 against a minimum of 86. SHA-256 `65e02568fdddd9f333262c2ef95a48b344672680ce5f54ddde02a921cefef803`.
- [x] Measure the [signed handler](../../../benchmarks/ledger-transitions/signed.rs), isolate the scan, reverse the order of the checks and [count archived payments](../../../benchmarks/ledger-transitions/archive_mix.py).
- [x] Run the [single-instruction translator](../../../benchmarks/ledger-transitions/batch_probe.py) twice. All 96 measured pairs passed final ledger equality. See [inputs and reproduction commands](../../../benchmarks/ledger-transitions/README.md).
- [x] Check the [abstract Lean rules](../../../benchmarks/ledger-transitions/Effect.lean). The proofs assume unchanged structure and a valid parent.

| TIH model | Three scores |
| --- | --- |
| Claude Fable 5.2 | 84, 82, 85 |
| Claude Opus 5.5 | 84, 85, 84 |
| Gemini 4 Neon | 91, 92, 91 |

## Future work subject to the decision in the spec

- [ ] Profile 1,000 consecutive archived blocks. Defer implementation if eligible scans account for less than 10% of execution time or attribution is incomplete.
- [ ] If justified, compare a shared Rust function with the full validator on accepted and rejected requests. Verify all intermediate outcomes, roots and error ordering. Measure the replay and rejection thresholds.
- [ ] Test reuse across ordinary and memo-bearing payments. Extend the language only if the shared function cannot keep policy synchronized. Bind reviewed dependencies and proofs to executable semantics.
- [ ] Before retiring this plan, deliver the tested Python interface and user-facing view for the chosen implementation, then update its documentation.
