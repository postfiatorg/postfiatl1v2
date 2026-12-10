# `postfiat-ordering-fast`

Quorum-certified fast ordering and block certificate verification for Consensus v2.

## Responsibilities

- Validates validator proposals, prepare/precommit votes, commit quorum certificates (`q = floor(2n/3) + 1`), timeout certificates, and equivocation evidence.
- Enforces active validator-registry bindings and committee quorum thresholds.

## Feature Flags

- `new-devnet-accounts`: Enables compact multi-scheme validator certificate rules.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`, `postfiat-mempool-dag`.

## Testing

```bash
cargo test --locked -p postfiat-ordering-fast
```
