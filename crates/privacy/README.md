# `postfiat-privacy`

Protocol-level shielded state semantics and pool abstractions shared across execution and node components.

## Responsibilities

- Defines shielded note/nullifier state transitions and pool commitment checks independent of a specific proving backend.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`, `postfiat-proofs`.

## Testing

```bash
cargo test --locked -p postfiat-privacy
```
