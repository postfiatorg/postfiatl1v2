# `postfiat-bench`

Workspace benchmark and storage-corpus generator binary.

## Binaries

- `postfiat-bench` (`src/main.rs`): End-to-end execution, ordering, and storage microbenchmarks.
- `postfiat_storage_corpus_batches`: Generates deterministic batch corpora for storage scaling evaluation.

## Testing

```bash
cargo test --locked -p postfiat-bench
```
