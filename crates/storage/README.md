# `postfiat-storage`

Embedded transactional persistence, integrity authentication, snapshots, and crash recovery for Post Fiat L1 nodes.

## Responsibilities

- Wraps `redb` (`=4.2.0`) with per-node keyed integrity MACs (`integrity.rs`), single-writer process leases (`transactional/lease.rs`), and generation-based atomic publication (`transactional/generation.rs`).
- Persists finalized blocks, receipts, archived batches, current state, account history indexes, and ordered-history commitments in a single write transaction per finalized height.
- Supports offline transactional rebuild and non-mutating `--verify-only` checks, plus optional `postfiat-state-engine` keyed publication under the `ledger-engine` feature.

## Binaries

- `postfiat-storage-verify`: Offline integrity and logical consistency verifier.
- `transactional_crash_fixture`: Process-crash test fixture for durability tests.

## Feature Flags

- `ledger-engine`: Integrates the keyed `postfiat-state-engine` store alongside transactional `redb`.
- `new-devnet-accounts`: Enables multi-scheme PQ root-account state serialization.
- `admission-work-counts`, `block-work-counts`: Optional instrumentation counters.
- `test-ledger-faults`: Test-only fault-injection hooks.

## Testing

```bash
cargo test --locked -p postfiat-storage
cargo test --locked -p postfiat-storage --features ledger-engine
```
