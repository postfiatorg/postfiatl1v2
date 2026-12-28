# `postfiat-privacy-binius`

Deterministic, bounded verification for PFSH02/PFSH03 post-quantum shielded payment proofs.

## Responsibilities

- Verifies hash-based post-quantum shielded action proofs and public input bindings while delegating ledger accounting rules to the caller (`postfiat-execution` / `postfiat-node`).

## Feature Flags

- `portable`: Selects portable non-SIMD verification paths.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`.

## Testing

```bash
cargo test --locked -p postfiat-privacy-binius
```
