# Post Fiat L1 Documentation

Post Fiat L1 (PFTL) is a layer-1 settlement ledger written in Rust. It follows
the XRP Ledger model: known validators, deterministic finality from quorum
certificates, a fixed-supply native token (PFT) whose fees burn, and no
validator rewards. Accounts and validators sign with post-quantum ML-DSA-65
from genesis, Cobalt can ratify on-chain validator-trust changes, and
the code supports Asset-Orchard and [PFSH03 private payments](quantum/private-payments.md).
Its main application is NAVCoins, assets whose supply is tied to
machine-checkable reserve packets. The design is in the
[Whitepaper](whitepaper.md) (also published at
[postfiat.org/whitepaper](https://postfiat.org/whitepaper/)).

!!! warning "Controlled testnet"

    On 21 December 2026, six validators ran `r15` on `postfiat-testnet-1`.
    The network restarted from block 0 on 16 December and completed bootstrap
    on 19 December. Earlier devnet observations describe a separate chain.
    See [Network Status](status/network-status.md) and [Security](security/index.md)
    before evaluating this unaudited test network.

## What changed this week

- The [Solana USDC bridge](status/network-status.md#usdc-bridges) processed
  a deposit and withdrawal through Task Node using a new vault and verifier.
- B24 and BMNRC have initial finalized readings. The new
  [NAV coin launch guide](guides/launch-a-nav-coin.md) covers a local rehearsal.
- [Privacy and private swaps](privacy/overview.md) remain unverified after
  the restart. [Live NFT minting](wallets/web-wallet.md) is blocked.

## Start here

| If you are | Read, in order |
| --- | --- |
| Evaluating the project | [Whitepaper](whitepaper.md), [Network Status](status/network-status.md), [Security](security/index.md), [Architecture Overview](architecture/overview.md) |
| Integrating an exchange, custodian or wallet | [Exchange Integration Guide](integrate/exchange-guide.md), [Addresses, Keys And Signatures](integrate/addresses-keys-signatures.md), [RPC Overview](rpc/overview.md), [Python Client](python/quickstart.md) |
| A new engineer | [First Day](start/first-day.md), [Glossary](start/glossary.md), [Repo Map](start/repo-map.md), [Settlement Lanes](architecture/settlement-lanes.md) |
| A validator operator | [Validators](validators/overview.md), [Public Operator Runbook](runbooks/public-operator-runbook.md), [Public RPC Operator Policy](runbooks/public-rpc-operator-policy.md) |

Codenames such as A666, BMNRC, Z3 or G4 are defined in the
[Glossary](start/glossary.md).

## What exists now

<!-- component-observations -->

| Component and evidence | Chain / height | Last observed | Result |
| --- | --- | --- | --- |
| [Validator release](https://github.com/postfiatorg/postfiatl1v2/pull/841) | postfiat-testnet-1 / 4376 | 2026-12-21 01:31 UTC | Six validators on r15, one state root |
| [Validator-trust authority](https://github.com/postfiatorg/postfiatl1v2/blob/003af00011c6af086f14f4d4017e450a11eaf45f/docs/governance/cobalt.md#current-controlled-devnet-state) | postfiat-wan-devnet-2 / 924 | 2026-08-26 06:35:50 UTC | Cobalt last verified active for validator trust |
| [Lane-export proof identity](https://github.com/postfiatorg/postfiatl1v2/actions/runs/45938002025) | Source build / n/a | 2026-11-27T04:22:33Z | Unverified (workflow failure, comparison failure) |

[Observation records, source revisions, artifacts and observers](status/component-observations.json)

<!-- /component-observations -->



[Current State](status/chain-state-current.md) records the deployment timeline.
The table below distinguishes implementation from network observations.

| Area | State | Read |
| --- | --- | --- |
| Core chain | Accounts, signed transfers, fees, blocks, receipts, deterministic replay and state roots. | [Architecture Overview](architecture/overview.md) |
| Finality | Consensus v2 prepare/precommit with commit quorum certificates; 5 of 6 for a six-validator committee. | [Finality](architecture/finality.md) |
| Validator-trust governance | The E5 campaign verified Cobalt on devnet-2 at height 924 for validator-registry and trust-graph changes. Other governance scopes and proposals remain Foundation-administered. | [Cobalt](governance/cobalt.md), [Validator Registry](governance/validator-registry.md) |
| Settlement lanes | Consensus transactions, W6 atomic swaps, FastPay, FastSwap and Asset-Orchard, each with its own finality and recovery rules. | [Settlement Lanes](architecture/settlement-lanes.md) |
| Privacy | Orchard/Halo2 deposit, spend, withdraw, scan and selective disclosure are implemented. Activation on testnet-1 is unverified. | [Privacy](privacy/overview.md) |
| Post-quantum authorization | ML-DSA-65 for accounts and validators; larger certificates accepted as a design cost. | [Quantum Authorization](quantum/authorization.md) |
| Quantum-safe private payments | PFSH02 has local rehearsal evidence; PFSH03 was observed on the controlled devnet at blocks 1912–1914 on 27 November. Testnet-1 activation remains unverified. | [Browser wallet](wallets/shielded-wallet.md#pfsh02-browser-wallet), [Protocol](quantum/private-payments.md) |
| Storage | Transactional `redb` storage active on devnet-2 from height 930; G5 offline qualified on 2026-10-23 for the October 21 binary. G6 remains open; later binaries need their own qualification. | [Network Status](status/network-status.md), [State And Storage](architecture/state-and-storage.md) |
| NAVCoins | Initial B24 and BMNRC readings reported on testnet-1. Check price freshness before minting or redeeming. | [NAVCoins](navcoins/index.md) |
| USDC bridges | Solana deposits and withdrawals were observed on 20 December. Ethereum is unavailable on testnet-1. | [Network Status](status/network-status.md#usdc-bridges), [Bridge Audit Map](status/bridge-audit-map.md) |
| YOLO target receipts | Implemented and disabled by default; activation needs a future governance amendment. Receipts confer no trading, minting or reserve authority. | [YOLO Target Receipt v1](yolo/target-receipt-v1.md) |
| RPC and clients | Newline-delimited JSON over TCP; read methods, controlled write methods, account history; Python client and Rust SDK. `blocks`, `receipts` and `tx` are answered by key since #227. | [RPC](rpc/overview.md), [Python](python/quickstart.md) |
| Wallets | Transparent, issued-asset, FastPay, swap, memo and shielded flows in source and tools. Wallet activity requires indexed read replicas. | [Web Wallet](wallets/web-wallet.md), [Shielded Wallet](wallets/shielded-wallet.md), [Network Status](status/network-status.md) |
| Validators | A separate software signer, durable double-sign guard, deployment checker and two-user unit generation are implemented; generated units use the separate signer by default since #364. Since #374, `main` has `transport-validator-node`, with which validators make blocks themselves. Qualification of the selected release and deployment under two users remain open. | [Validators](validators/overview.md), [Signer Policy](runbooks/public-rpc-operator-policy.md#two-user-units) |
| PFT on Base | A real Base Sepolia Lock released native PFT on a local six-validator fleet on 2026-11-06; replay was refused and the watcher confirmed backing. The Phase 2 audit remains open. Native export accounting exists behind `exports_enabled`, default off; the export proof program and relay are on `main`, and the Base verifier deployment remains open. | [PFT Token On Base](architecture/pft-token-on-base.md), [Genesis External Lanes](architecture/genesis-external-lanes.md) |

What remains before public launch is listed in the
[Release Gate Inventory](status/release-gate-inventory.md), the
[Testnet Path](status/testnet-path.md) and the
[Public Launch Boundary](security/public-launch-boundary.md).

## How this site is organized

| Section | Contents |
| --- | --- |
| Start Here | Onboarding, glossary, repository map, release process |
| Architecture | Transaction lifecycle, settlement lanes, finality, storage, post-quantum authorization |
| Network Status | The current summary, the full state log, testnet path, release gates |
| Integrate | Exchange guide, addresses and signatures, RPC, Python client, wallets |
| Privacy, NAVCoins, Governance | Protocol areas in depth |
| Validators & Operations | Validator docs and operator runbooks |
| Security | Audit status, threat model, launch boundary, audit scopes |
| Reference | Specifications an integrator needs, and the evidence index |
| Engineering Records | Internal history: handoffs, plans, reviews, postmortems, status log |

## Engineering records

Dated handoffs, plans, reviews, postmortems and status entries are internal
engineering records. They are point-in-time notes written while the work
happened and are often superseded. Use them for history, not as current
operating truth:

- [Handoffs](handoffs/index.md): newest-first index, regenerated by
  `scripts/docs-handoffs-index`.
- [Plans](plans/README.md): active and completed execution plans.
- [Reviews](review/README.md): internal review packets and the defect inventory.
- [Postmortems](postmortems/README.md): incident write-ups.
- [Status log](status/README.md): the state log and dated status records.
- [Code quality baseline](status/code-quality-baseline.md): per-crate lint and
  structural debt metrics generated by `scripts/lint-debt-report`.

## Build this site locally

```bash
python3 -m pip install --require-hashes -r requirements-docs.txt
scripts/docs-site-build
scripts/docs-site-serve --host 127.0.0.1 --port 8088
```

Then open `http://127.0.0.1:8088/`. For remote access, use SSH port forwarding
or an authenticated reverse proxy; `scripts/docs-site-serve` uses HTTP basic
authentication when `POSTFIAT_DOCS_PASSWORD` is set.
