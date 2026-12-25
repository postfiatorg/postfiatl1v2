# Repo Map

PostFiat is organized around protocol crates, operator scripts, status docs, and
evidence reports.

## Crates

The workspace contains 32 Rust crates (all inheriting `[workspace.lints]` from
root `Cargo.toml`, each with its own `README.md`; see `crates/README.md` in the
repository) plus three standalone Foundry Solidity directories:

```text
crates/
  # Core protocol
  types/                  protocol data types, envelopes, headers, receipts
  crypto_provider/        post-quantum signing and verification (ML-DSA-65, SLH-DSA)
  execution/              deterministic state transition
  ordering_fast/          quorum-certified fast ordering path
  mempool_dag/            mempool batching and DAG batch references
  consensus_cobalt/       Cobalt validator-trust governance lane
  state_engine/           keyed authenticated state engine (SHA3-384 tree, WAL, checkpoints)
  storage/                transactional redb persistence, snapshots, integrity MACs
  network/                validator transport primitives and fault injection
  node/                   validator node binary, CLI, RPC, wallet flows, operations

  # Privacy, bridges, and proof statements
  privacy/                shielded state semantics
  privacy_orchard/        Asset-Orchard / Halo2 shielded adapter
  privacy_binius/         PFSH02/PFSH03 post-quantum shielded proof verification
  privacy_binius_wallet/  user-owned post-quantum shielded wallet
  proofs/                 shared proof abstractions
  bridge/                 external checkpoint and receipt-proof verification
  pfusdc_proofs/          pfUSDC ingress/egress SP1 proof statements
  pft_lane_proofs/        external lane export proof statements
  pftl_uniswap_proofs/    Uniswap receipt transition proof statements
  nav_reserve_protocol/   NAVCoin reserve packet and source-root helpers

  # SDK and browser wallet
  rpc_sdk/                Rust RPC client, response validators, client CLIs
  wallet_wasm/            WASM wallet core for browser and extension wallets

  # Harnesses, models, and independent oracles
  arc-conformance/        conformance fixture capture and receipt checks
  bench_harness/          throughput and storage corpus benchmarks
  fuzz_harness/           seeded invariant fuzzing harness
  fastpay-prototype/      FastPay safety and cancellation prototype
  fastswap_model/         explicit-state FastSwapV1 model
  cobalt_decision_oracle/ independent Cobalt decision oracle
  cobalt_adversarial_oracle/ independent Cobalt E1 adversarial oracle
  cobalt_e1_harness/      Cobalt E1 campaign runner
  cobalt_e2_harness/      Cobalt E2 campaign runner
  cobalt_e3_harness/      Cobalt E3 campaign runner

  # Non-Rust Foundry Solidity contract directories (built with Forge, not Cargo)
  ethereum-contracts/     Ethereum pfUSDC vault, verifier, and controller contracts
  pft-token-contracts/    PFT ERC-20 token and Base lock contracts
  arc-sp1-contracts/      SP1 verifier and ARC settlement contracts
```

Outside `crates/`: `programs/` holds the SP1 proof programs (guests), `solana/`
the Solana vault, recorder and egress-verifier programs, `formal/` the Lean
specifications, and `ops/` the operator scripts and service units for the live
bridges, payout service, and NAV reading jobs (`ops/sol-live`, `ops/withdraw`,
`ops/b23`, `ops/b24-live`).

## Clients and external-lane tooling

| Path | Role | Guide |
| --- | --- | --- |
| `python/postfiat_rpc/` | RPC client, PFT token reader/UI and external-lane release watcher | [Python](../python/quickstart.md), [PFT On Base](../architecture/pft-token-on-base.md) |
| `wallet-web/`, `wallet-extension/`, `wallet-proxy/` | Wallet clients and gateway | [Web Wallet](../wallets/web-wallet.md), [Shielded Wallet](../wallets/shielded-wallet.md) |
| `crates/node/src/external_lane_checkpoint_source.rs` | Observe, sign and assemble Base checkpoints; construct a Lock receipt proof | [Genesis External Lanes](../architecture/genesis-external-lanes.md) |
| `crates/node/src/validator_signer.rs` | Separate software signer process and socket client | [Signer Policy](../runbooks/public-rpc-operator-policy.md#validator-signer-process) |
| `tools/nav-proof-watch/` | Read-only NAV proof cadence and freshness watchdog and buyer exit capacity check | [NAVCoins](../navcoins/index.md#watching-that-proofs-keep-arriving) |
| `tools/nav-credit-spread/` | Read-only yearly charge for the risk that a NAVCoin's exchange or broker fails, with a November 2022 replay | [References](../navcoins/references.md) |

These paths describe implemented source. See [Network Status](../status/network-status.md)
for dated deployment records and the existing milestones for qualification gaps.

## Scripts

Script names are intentionally descriptive:

- `testnet-rpc-*` and `postfiat-rpc-*` for RPC tooling;
- `testnet-validator-doctor*` and `testnet-monitor-snapshot*` for operator
  checks;
- `devnet-*` for local development.

The `testnet-cobalt-*`, `testnet-orchard-*` and `testnet-live-*` families were
archived outside the repository during the open-source cleanup;
`scripts/README.md` lists the retained scripts.

## Docs: reference versus archive

`docs/` separates maintained reference documentation from dated historical
engineering records:

- **Maintained reference (published in `mkdocs.yml` nav):**
  - `docs/whitepaper.md`: protocol design.
  - `docs/start/`, `docs/architecture/`, `docs/quantum/`, `docs/integrate/`,
    `docs/rpc/`, `docs/python/`, `docs/wallets/`, `docs/privacy/`,
    `docs/navcoins/`, `docs/validators/`, `docs/runbooks/`, `docs/security/`,
    `docs/governance/`: active engineering reference pages.
  - `docs/specs/`: protocol specifications; active reference specs are
    explicitly whitelisted in `mkdocs.yml` under Reference.
  - `docs/status/network-status.md`, `docs/status/master-state.md`,
    `docs/status/chain-state-current.md`, `docs/status/code-quality-baseline.md`:
    active status summaries and code-quality baseline metrics.
- **Archive and point-in-time engineering records (excluded from active nav):**
  - `docs/archive/`: retired root documents and historical roadmaps (excluded
    from MkDocs site builds via `archive/**`).
  - `docs/handoffs/`, `docs/plans/`, `docs/review/`, `docs/postmortems/`, and
    dated files under `docs/status/`: point-in-time records kept for audit
    history, not current operating truth.

## Reports

Reports are evidence. Do not treat every report as public. The hosted site uses
a curated index of redaction-safe reports.
