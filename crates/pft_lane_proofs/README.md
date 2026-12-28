# `postfiat-pft-lane-proofs`

External lane export proof statements for native PFT bridge exports (e.g., Base lane).

## Responsibilities

- Verifies external lane export witnesses on top of pfUSDC finality and checkpoint proofs.

## Feature Flags

- `mldsa-guest-acceleration`, `mldsa-cycle-tracking`: Guest zkVM acceleration and cycle instrumentation.

## Internal Dependencies

`postfiat-types`, `postfiat-ordering-fast`, `postfiat-pfusdc-proofs`.

## Testing

```bash
cargo test --locked -p postfiat-pft-lane-proofs
```
