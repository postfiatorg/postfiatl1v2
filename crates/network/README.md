# `postfiat-network`

Authenticated validator transport primitives and deterministic fault-injection helpers.

## Responsibilities

- Provides transport framing, peer identity checks, and fault-plan simulation used by validator networking tests and harnesses.

## Internal Dependencies

`postfiat-crypto-provider`.

## Testing

```bash
cargo test --locked -p postfiat-network
```
