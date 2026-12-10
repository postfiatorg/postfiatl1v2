# Post Fiat L1 Documentation

Post Fiat L1 (PFTL) is a layer-1 settlement ledger written in Rust. It follows
the XRP Ledger model: known validators, deterministic finality from quorum
certificates, a fixed-supply native token (PFT) whose fees burn, and no
validator rewards. Accounts and validators sign with post-quantum ML-DSA-65
from genesis, Cobalt can ratify on-chain validator-trust changes, and
private settlement uses Asset-Orchard, a typed-asset extension of Zcash Orchard,
and, on the devnet from block 1910, the post-quantum PFSH03 private payments
([Private payments](quantum/private-payments.md)).
Its main application is NAVCoins, assets whose supply is tied to
machine-checkable reserve packets. The design is in the
[Whitepaper](whitepaper.md) (also published at
[postfiat.org/whitepaper](https://postfiat.org/whitepaper/)).

!!! warning "Devnet only, not audited"

    One network runs today: the controlled devnet `postfiat-wan-devnet-2`, run
    by six Foundation-administered validators. It is not a production mainnet,
    no public testnet is open, and the code has not been externally audited.
    Current facts are on [Network Status](status/network-status.md); the audit
    and release-gate position is on [Security](security/index.md).

## What changed this week

Reviewed 30 November 2026 against `main` at `f6fd31608`, the published
release and a fresh read-only fleet read. Sources and limits:
[Current State](status/chain-state-current.md) and
[Network Status](status/network-status.md).

- **27 November:** Train A merged as #295 at 19:42:08Z: asset eligibility,
  NFT scaling and FastPay fees/indexing. The three governed activation heights
  are separate from installation and were not read in this pass.
- **28 November:** [v0.5.0-devnet2](https://github.com/postfiatorg/postfiatl1v2/releases/tag/v0.5.0-devnet2)
  was published from `main` at `9f04bf2a2`, release sequence 3.
  Its fleet label is `train-a-r9`; the 28 November scripted rollout is
  reported in the owner's handoff, not an exercise of `postfiat-node upgrade`
  on fleet validators.
- **30 November, 04:23–04:24 UTC:** all six validators answered `status`
  and `server_info` at height 2059, one tip and state root, build
  `9f04bf2a`, verified deployment manifests and empty mempools. Their
  binary hash matches the release asset ([Master State](status/master-state.md)).
- **Snapshot recovery, source update 30 November:** #334 is in the release,
  but `v0.5.0-devnet2` still refuses the height-2059 snapshot at a separate
  512 MiB canonical-export bound. #350 fixes import and transactional
  rebuild/verify-only from the release after `v0.5.0-devnet2`.
  [Full signed recovery](runbooks/signed-validator-snapshot-recovery.md) is
  distinct from pruned seeding (#320, still open on 30 November) and voting admission.
- **Public reads, reported deployed 30 November:** two Foundation-run read
  servers expose HTTPS `/l1v2/rpc` and raw TCP port 27700, with a six-hourly
  signed full snapshot. [RPC Overview](rpc/overview.md#public-devnet-2-reads-2026-11-30)
  records addresses and limits; this is separate from the fleet read above.
- **Other source merges, 30 November:** #351 pages the uptime observer's
  oversized block replies; #347 corrects source-series line cleanup after
  Solana settlement/refund; #346 changes an advisory exception in `deny.toml`.
  These are source changes, not evidence of a fleet rollout ([Master State](status/master-state.md)).
- **Source merges, 30 November to 1 December (reviewed 1 December at
  `6814cbc97`):** none is in `v0.5.0-devnet2`. Consensus changes wait behind
  their own activation heights: a BFT quorum for governance (#386), merged
  same-block QCs in timeout certificates (#367), the FastPay committee rules
  v1 (#365), FastPay v3 recovery (#366) and NAVCoin vault rounding (#368).
  Without a height: a proposer moves on once a quorum holds its blocks (#377),
  generated validator units default to the separate signer (#364), release
  builds have no `faucet` command and chain creation keeps the faucet key out
  of validator data directories (#390), and a genesis can set its native
  supply (#391). The full list is in
  [Master State](status/master-state.md#source-changes-after-the-observed-release-2026-12-01).
- **Source merges, 1 to 2 December (reviewed 2 December at `86ce9f3ed`):**
  none is in `v0.5.0-devnet2`. Validators can make blocks themselves with
  `transport-validator-node`: a block loop with many transactions per block
  and its own view-change timer (#374); the wallet proxy only forwards (#415);
  FastPay quorum comes from the governed committee in the proxy and both SDKs
  (#441, #459); release transfers and `init` need explicit key paths (#418).
  Behind a genesis field: heartbeat blocks (#374) and block time with late
  votes (#371). Behind the governance BFT height: one pending registry update
  at a time (#401). The full list is in
  [Master State](status/master-state.md#source-changes-after-the-observed-release-2026-12-02).
- **Task Node, reported in the owner's handoff of 30 November:** the NFT
  migration screen moved old-chain NFTs; new portraits still minted on the
  old chain, and browser signing of new-chain NFT transfers remained incomplete.
- **Hive, reported in that handoff:** the 29 November governance session
  and its operator-run replay are application evidence, not independent replay
  or authority to mutate the validator registry.
- **Limits:** this is still a controlled devnet, not audited production
  infrastructure. Bridge caps and proving-window reports retain their own
  observation dates; this pass queried only `status` and `server_info`.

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
| [Validator release](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/status/chain-state-current.md) | postfiat-wan-devnet-2 / 2059 | 2026-11-30 04:23:40–04:24:51 UTC | Six validators on v0.5.0-devnet2, one tip and state root |
| [Validator-trust authority](https://github.com/postfiatorg/postfiatl1v2/blob/003af00011c6af086f14f4d4017e450a11eaf45f/docs/governance/cobalt.md#current-controlled-devnet-state) | postfiat-wan-devnet-2 / 924 | 2026-08-26 06:35:50 UTC | Cobalt last verified active for validator trust |
| [Lane-export proof identity](https://github.com/postfiatorg/postfiatl1v2/actions/runs/45938002025) | Source build / n/a | 2026-11-27T04:22:33Z | Unverified (workflow failure, comparison failure) |

[Observation records, source revisions, artifacts and observers](status/component-observations.json)

<!-- /component-observations -->



Reviewed against main `f6fd31608` and a read-only fleet read on 2026-11-30. Implementation
and local qualification below do not imply deployment; fleet observations retain their own
dates on [Network Status](status/network-status.md).

| Area | State | Read |
| --- | --- | --- |
| Core chain | Accounts, signed transfers, fees, blocks, receipts, deterministic replay and state roots. | [Architecture Overview](architecture/overview.md) |
| Finality | Consensus v2 prepare/precommit with commit quorum certificates; 5 of 6 on the devnet. | [Finality](architecture/finality.md) |
| Validator-trust governance | The E5 campaign verified Cobalt at height 924 for validator-registry and trust-graph changes. Other governance scopes and proposals remain Foundation-administered. | [Cobalt](governance/cobalt.md), [Validator Registry](governance/validator-registry.md) |
| Settlement lanes | Consensus transactions, W6 atomic swaps, FastPay, FastSwap and Asset-Orchard, each with its own finality and recovery rules. | [Settlement Lanes](architecture/settlement-lanes.md) |
| Privacy | Orchard/Halo2 deposit, spend, withdraw, scan and selective disclosure. Orchard/Halo2 is not post-quantum. The 23 November handoff reported public shielded submission disabled; this setting was not re-read on 30 November. | [Privacy](privacy/overview.md) |
| Post-quantum authorization | ML-DSA-65 for accounts and validators; larger certificates accepted as a design cost. | [Quantum Authorization](quantum/authorization.md) |
| Quantum-safe private payments | PFSH02 has local rehearsal evidence; PFSH03 was observed on the controlled devnet at blocks 1912–1914 on 27 November. The 30 November release includes it. | [Browser wallet](wallets/shielded-wallet.md#pfsh02-browser-wallet), [Protocol](quantum/private-payments.md) |
| Storage | Transactional `redb` storage active since height 930; G5 offline qualified on 2026-10-23 for the October 21 binary. G6 remains open; later binaries need their own qualification. | [Network Status](status/network-status.md), [State And Storage](architecture/state-and-storage.md) |
| NAVCoins | A666 v2 (public general availability closed) and BMNRC (created 2026-10-02) are on the devnet. B24, the Schwab-backed NAVCoin, has been created and cashed in with real money since mid-November; the 30 November status read reports B24 finalized epoch 12, NAV per unit 1.009359. | [NAVCoins](navcoins/index.md) |
| USDC bridges | pfUSDC is minted from USDC on Ethereum and on Solana. Solana deposits and withdrawals run on the devnet with small caps and limits; no real Ethereum deposit or withdrawal is recorded since 2026-11-21. | [Network Status](status/network-status.md#usdc-bridges), [Bridge Audit Map](status/bridge-audit-map.md) |
| YOLO target receipts | Implemented and disabled by default; activation needs a future governance amendment. Receipts confer no trading, minting or reserve authority. | [YOLO Target Receipt v1](yolo/target-receipt-v1.md) |
| RPC and clients | Newline-delimited JSON over TCP; read methods, controlled write methods, account history; Python client and Rust SDK. `blocks`, `receipts` and `tx` are answered by key since #227. | [RPC](rpc/overview.md), [Python](python/quickstart.md) |
| Wallets | Transparent, issued-asset, FastPay, swap, memo and shielded flows in source and tools. Admission/deployment claims retain their dated observations; the 30 November pass did not exercise a wallet. | [Web Wallet](wallets/web-wallet.md), [Shielded Wallet](wallets/shielded-wallet.md), [Network Status](status/network-status.md) |
| Validators | A separate software signer, durable double-sign guard, deployment checker and two-user unit generation are implemented; generated units use the separate signer by default since #364. Since #374, `main` has `transport-validator-node`, with which validators make blocks themselves; the devnet's release predates it. Qualification of the selected release and deployment under two users remain open. | [Validators](validators/overview.md), [Signer Policy](runbooks/public-rpc-operator-policy.md#two-user-units) |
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
