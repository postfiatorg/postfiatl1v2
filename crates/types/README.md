# `postfiat-types`

Canonical protocol data structures, identifiers, transaction envelopes, receipts, block headers, certificates, and deterministic serialization for Post Fiat L1.

## Responsibilities

- Defines accounts, addresses, asset IDs, transaction payloads, mempool batches, execution receipts, block headers, quorum certificates, timeout certificates, governance actions, FastPay/FastSwap objects, and bridge packets.
- Provides canonical byte encodings and domain-separated signing/commitment digests used across `execution`, `ordering_fast`, `storage`, `node`, `rpc_sdk`, and `wallet_wasm`.

## Feature Flags

- `keyed-ledger`: Enables keyed state-engine representation helpers.
- `new-devnet-accounts`: Enables multi-scheme PQ root-account address and signature types.
- `test-second-release`: Test-only feature for release-transition compatibility tests.

## Internal Dependencies

`postfiat-crypto-provider`.

## Testing

```bash
cargo test --locked -p postfiat-types
```
