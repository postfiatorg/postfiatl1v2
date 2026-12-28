# `postfiat-nav-reserve-protocol`

Host-side protocol helpers for NAVCoin reserve packets and composite source roots.

## Responsibilities

- Computes deterministic NAV reserve subscription and source-root commitments shared between `postfiat-execution`, `postfiat-node`, and reserve-proof tooling.

## Internal Dependencies

`postfiat-types`.

## Testing

```bash
cargo test --locked -p postfiat-nav-reserve-protocol
```
