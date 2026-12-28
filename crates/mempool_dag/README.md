# `postfiat-mempool-dag`

Mempool batch construction and DAG batch reference verification.

## Responsibilities

- Builds deterministic transaction batches and batch references consumed by `postfiat-ordering-fast` and `postfiat-node`.
- Supports primary and FastLane batch linkage checks.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`.

## Testing

```bash
cargo test --locked -p postfiat-mempool-dag
```
