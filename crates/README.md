# Rust Workspace Crates

This directory holds the 31 Rust workspace crates for Post Fiat L1 (`postfiatl1v2`), plus three Foundry Solidity contract directories (`ethereum-contracts/`, `pft-token-contracts/`, `arc-sp1-contracts/`) that are built separately with Forge rather than Cargo.

All 31 Rust workspace crates inherit the shared `[workspace.lints]` table from the repository root `Cargo.toml` and follow `rustfmt.toml` (Rust 2021, 100-column width).

## Core Protocol Crates

| Crate | Package | Role |
| --- | --- | --- |
| [`types`](types/README.md) | `postfiat-types` | Protocol data types, transactions, receipts, headers, and canonical encodings |
| [`crypto_provider`](crypto_provider/README.md) | `postfiat-crypto-provider` | Post-quantum signing and verification boundary (ML-DSA-65, SLH-DSA, hashing) |
| [`execution`](execution/README.md) | `postfiat-execution` | Deterministic state transition for accounts, assets, swaps, bridges, and governance |
| [`ordering_fast`](ordering_fast/README.md) | `postfiat-ordering-fast` | Quorum-certified ordering and block/batch certificate rules |
| [`mempool_dag`](mempool_dag/README.md) | `postfiat-mempool-dag` | Mempool batching and DAG batch references |
| [`consensus_cobalt`](consensus_cobalt/README.md) | `postfiat-consensus-cobalt` | Cobalt validator-registry and trust-graph ratification lane |
| [`state_engine`](state_engine/README.md) | `postfiat-state-engine` | Keyed authenticated state store, SHA3-384 folding tree, WAL, and checkpoints |
| [`storage`](storage/README.md) | `postfiat-storage` | Embedded transactional `redb` persistence, snapshots, and integrity verification |
| [`network`](network/README.md) | `postfiat-network` | Authenticated validator transport and fault-injection primitives |
| [`node`](node/README.md) | `postfiat-node` | Validator node daemon, CLI, RPC server, wallet flows, and operator tooling |

## Privacy, Bridge & Proof Crates

| Crate | Package | Role |
| --- | --- | --- |
| [`privacy`](privacy/README.md) | `postfiat-privacy` | Shielded state semantics and note commitment abstractions |
| [`privacy_orchard`](privacy_orchard/README.md) | `postfiat-privacy-orchard` | Asset-Orchard / Halo2 shielded circuit adapter and pinned verifying keys |
| [`privacy_binius`](privacy_binius/README.md) | `postfiat-privacy-binius` | Bounded PFSH02/PFSH03 post-quantum shielded proof verification |
| [`privacy_binius_wallet`](privacy_binius_wallet/README.md) | `postfiat-privacy-binius-wallet` | User-owned post-quantum shielded wallet and key derivation |
| [`proofs`](proofs/README.md) | `postfiat-proofs` | Shared proof statement and verification abstractions |
| [`bridge`](bridge/README.md) | `postfiat-bridge` | External chain checkpoint and receipt-proof verification |
| [`pfusdc_proofs`](pfusdc_proofs/README.md) | `postfiat-pfusdc-proofs` | pfUSDC ingress/egress SP1 proof statements (shared with `programs/`) |
| [`pft_lane_proofs`](pft_lane_proofs/README.md) | `postfiat-pft-lane-proofs` | External lane export proof statements for native PFT |
| [`pftl_uniswap_proofs`](pftl_uniswap_proofs/README.md) | `postfiat-pftl-uniswap-proofs` | Uniswap receipt transition proof statements |
| [`nav_reserve_protocol`](nav_reserve_protocol/README.md) | `postfiat-nav-reserve-protocol` | Host-side NAVCoin reserve packet and source-root helpers |

## SDK & Wallet Crates

| Crate | Package | Role |
| --- | --- | --- |
| [`rpc_sdk`](rpc_sdk/README.md) | `postfiat-rpc-sdk` | Rust RPC client, strict response validators, and FastSwap/root-account CLIs |
| [`wallet_wasm`](wallet_wasm/README.md) | `postfiat-wallet-wasm` | Browser/extension WASM wallet core (keygen, signing, address derivation) |

## Verification Harnesses, Oracles & Models

| Crate | Package | Role |
| --- | --- | --- |
| [`bench_harness`](bench_harness/README.md) | `postfiat-bench` | Throughput and storage corpus benchmark runner |
| [`fuzz_harness`](fuzz_harness/README.md) | `postfiat-fuzz` | Seeded fuzzing harness for protocol invariants |
| [`fastpay-prototype`](fastpay-prototype/README.md) | `postfiat-fastpay-prototype` | Standalone FastPay owned-value safety and cancellation model |
| [`fastswap_model`](fastswap_model/README.md) | `postfiat-fastswap-model` | Explicit-state FastSwapV1 model |
| [`cobalt_decision_oracle`](cobalt_decision_oracle/README.md) | `postfiat-cobalt-decision-oracle` | Independent Cobalt decision oracle (zero dependency on `consensus_cobalt`) |
| [`cobalt_adversarial_oracle`](cobalt_adversarial_oracle/README.md) | `postfiat-cobalt-adversarial-oracle` | Independent Cobalt E1 adversarial oracle and deterministic corpus |
| [`cobalt_e1_harness`](cobalt_e1_harness/README.md) | `postfiat-cobalt-e1-harness` | Cobalt E1 verification campaign runner |
| [`cobalt_e2_harness`](cobalt_e2_harness/README.md) | `postfiat-cobalt-e2-harness` | Cobalt E2 adversarial evidence campaign runner |
| [`cobalt_e3_harness`](cobalt_e3_harness/README.md) | `postfiat-cobalt-e3-harness` | Cobalt E3 multi-node campaign runner |

## Non-Rust Foundry Contract Directories

These three directories under `crates/` are Solidity/Foundry projects and are not Cargo workspace members:

- `crates/ethereum-contracts/` contains NAVCoin contracts and [legacy vaults](../deployments/README.md#legacy-evm-vaults-and-a651). The deployed [A651 controller](../docs/navcoins/uniswap-pool.md#related-contracts) source is absent from this repository.
- `crates/pft-token-contracts/` contains the PFT ERC-20 token and Base lock contracts.
- `crates/arc-sp1-contracts/` tests the pinned SP1 verifier and gateway with Solidity 0.8.20.
