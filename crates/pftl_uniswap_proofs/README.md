# `postfiat-pftl-uniswap-proofs`

Proof statements for Uniswap receipt transitions and mint verification.

## Responsibilities

- Verifies receipt witnesses shared between host tooling and `programs/pftl-uniswap-receipt`.

## Feature Flags

- `mldsa-guest-acceleration`, `mldsa-cycle-tracking`: Guest zkVM acceleration and cycle instrumentation.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`, `postfiat-pfusdc-proofs`.

## Testing

```bash
cargo test --locked -p postfiat-pftl-uniswap-proofs
```
