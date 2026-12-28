# `postfiat-node`

The primary validator node binary, CLI, JSON-over-TCP RPC server, peer transport service, local wallet workflows, and operational tooling for Post Fiat L1.

## Responsibilities

- **Validator runtime:** Peer-certified block production (`transport-validator-node`), vote/QC exchange, timeout/view-change handling, catch-up sync, and separate validator signer socket client (`validator_signer.rs`).
- **Storage & finality integration:** Commits finalized blocks to transactional `redb` (`postfiat-storage`) and the keyed state engine (`postfiat-state-engine`), maintains FastPay WAL sidecars and `rpc_read_summary.v1`, and serves signed snapshot export/import.
- **RPC & CLI:** Read/write RPC dispatch (`rpc_dispatch.rs`, `rpc_cli.rs`), CLI command groups (`main_parts/`), deployment manifest verification, and upgrade/doctor checks.
- **Ancillary binaries (`src/bin/`):** `pftl_pq_walletd`, `pftl_swapd`, `pftl_swapctl`, `asset_orchard_local_service`, `validator_profile_action`, and Cobalt/FastSwap simulation runners.

## Feature Flags

- `keyed-ledger`: Enables keyed state-engine publication and reads.
- `new-devnet-accounts`: Enables multi-scheme PQ root accounts and session-authenticated validator transport.
- `pq-wallet`, `pq-wallet-browser-test`: Builds the PFSH02/PFSH03 PQ wallet daemon and browser test harness.
- `engine-growth-fixture`: Enables large synthetic state-engine growth fixtures.

## Testing

```bash
cargo test --locked -p postfiat-node --lib
cargo clippy --locked -p postfiat-node --all-targets -- -D warnings
```
