# `postfiat-rpc-sdk`

Rust RPC client, strict response validation layer, transaction signing helpers, and standalone client CLIs for Post Fiat L1.

## Responsibilities

- Implements newline-delimited JSON-over-TCP RPC requests and fail-closed schema validation (`response_validation.rs`) so malformed, oversized, or untyped node responses are rejected before reaching callers.
- Provides wallet signing, FastPay/FastSwap committee quorum helpers, and root-account helpers.
- Ships standalone binaries (`src/bin/`): `root_account`, `fastswap_live_driver`, `fastswap_reconcile_session`, `fastswap_wallet_service`, and `fastswap_wan_bench`.

## Feature Flags

- `new-devnet-accounts`: Enables multi-scheme PQ root-account signing and RPC shapes.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`, `postfiat-execution`.

## Testing

```bash
cargo test --locked -p postfiat-rpc-sdk
```
