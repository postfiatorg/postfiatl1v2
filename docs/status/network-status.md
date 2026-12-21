# Network Status

**21 December 2026, 01:31 UTC.** Six validators ran `r15` on the controlled
testnet `postfiat-testnet-1`. They reported one state root at block 4,376.
The network restarted from block 0 on 16 December. Operators completed the
bootstrap on 19 December. See [Current State](chain-state-current.md) for
the dated sequence and [operator report](https://github.com/postfiatorg/postfiatl1v2/pull/841)
for the observation. This page is a snapshot.

This is an unaudited test network. Do not entrust customer funds to it.
See [Security](../security/index.md) and the
[Public Operator Runbook](../runbooks/public-operator-runbook.md).

## Network facts

| Item | Value | Source |
| --- | --- | --- |
| Chain ID | `postfiat-testnet-1` | [Current State](chain-state-current.md) |
| Validators | Six on `r15`, corresponding to public source `d288ff67` | [Solana exit release change](https://github.com/postfiatorg/postfiatl1v2/pull/835) |
| Block finality | Consensus v2 (prepare/precommit with a commit quorum certificate) | [Finality](../architecture/finality.md) |
| Quorum | 5 of 6 (`q = floor(2n/3) + 1`; tolerates `f = 1` faulty validator) | [Finality](../architecture/finality.md) |
| Signatures | ML-DSA-65 (FIPS 204) for accounts and validators | [Addresses, Keys And Signatures](../integrate/addresses-keys-signatures.md) |
| Native asset | PFT; 1 PFT = 1,000,000 atoms; fees burn | [Exchange Integration Guide](../integrate/exchange-guide.md#fees) |

## Last recorded release and height

<!-- component-observations -->

| Component and evidence | Chain / height | Last observed | Result |
| --- | --- | --- | --- |
| [Validator release](https://github.com/postfiatorg/postfiatl1v2/pull/841) | postfiat-testnet-1 / 4376 | 2026-12-21 01:31 UTC | Six validators on r15, one state root |
| [Validator-trust authority](https://github.com/postfiatorg/postfiatl1v2/blob/003af00011c6af086f14f4d4017e450a11eaf45f/docs/governance/cobalt.md#current-controlled-devnet-state) | postfiat-wan-devnet-2 / 924 | 2026-08-26 06:35:50 UTC | Cobalt last verified active for validator trust |
| [Lane-export proof identity](https://github.com/postfiatorg/postfiatl1v2/actions/runs/45938002025) | Source build / n/a | 2026-11-27T04:22:33Z | Unverified (workflow failure, comparison failure) |

[Observation records, source revisions, artifacts and observers](component-observations.json)

<!-- /component-observations -->

The authority and proof rows retain their own dates and scopes. The
[devnet-2 fleet read](chain-state-current.md#devnet-2-history) and
[release history](master-state.md) cover the earlier network.

## USDC bridges

**Solana USDC works in both directions.** Testnet-1 uses a new vault and
exit verifier on Solana mainnet. A deposit credits pfUSDC on Post Fiat.
A withdrawal burns pfUSDC and pays USDC on Solana. On 20 December, one
Task Node round trip included a 1.30 USDC deposit and a 1.10 USDC withdrawal.
Both were observed on Solana. Post Fiat recorded settlement at block 4,069.

- Renew the route every Solana epoch, roughly **26 hours** at the observed
  slot rate. Check renewal at each epoch boundary. The first renewal needed
  manual intervention, so unattended renewal remains unproven.
- Deposits, withdrawals and checkpoints share a prover. Withdrawal proofs
  took about 6–10 minutes. The round trip establishes no uptime guarantee.
- Ethereum pfUSDC deposits and withdrawals are unavailable on testnet-1.
  The [November audit](bridge-audit-map.md) covers the previous programs.
  Do not use its vault, verifier, limits or proving hours for testnet-1.

See [Settlement Lanes](../architecture/settlement-lanes.md#solana-usdc-route)
for how a burn, payout and settlement fit together.

## Payments and NAV coins

Basic transactions and FastPay worked after the restart. Two FastPay
rewards were confirmed on 20 December. FastSwap was restored at block 2,501.

B24 and BMNRC have initial finalized readings. B24 was reported at blocks
2,505–2,506 and the BMNRC service log recorded finalization for 21 December.
Check [reading freshness](../navcoins/index.md#today) before assuming a price
is usable. [Launch a NAV coin](../guides/launch-a-nav-coin.md) walks through
a rehearsed local launch.

## Privacy and NFT minting

- **Unverified after the restart.** The bootstrap does not establish that
  Orchard pools, shielded funding, private payments or private swap circuits
  are active. FastSwap activation alone cannot establish private swaps.
  The [PFSH03 observations](../quantum/private-payments.md) at blocks
  1,910–1,914 belong to devnet-2.
- **Live NFT minting is blocked.** The finality RPC shipped in `r14`
  ([#831](https://github.com/postfiatorg/postfiatl1v2/pull/831)). Live Task Node minting
  remains untested. Findings 01–02 from the 20 December review block it.
  A queued mint from the same sender can look like a failure.
  Writing the report can also fail after a successful state change.
  Check the receipt before retrying. See the [wallet guide](../wallets/web-wallet.md).

## Implementation and deployment boundaries (reviewed 2026-11-30)

The [PFT token on Base](../architecture/pft-token-on-base.md) and
[genesis external lane](../architecture/genesis-external-lanes.md) have contract,
release, checkpoint-source and watcher implementations. The November 5 record
demonstrates checkpoint observation/signing on Base Sepolia. On 2026-11-06 the
first real Base Sepolia Lock was released into native PFT on a local
six-validator fleet, refused on resubmission, and the watcher reported it
backed ([record](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/listings/coinbase/pft-erc20-release-path-qualification-20261103.md#base-sepolia-rehearsal-2026-11-06-part-2-the-release-on-a-local-fleet)). The
native half of the reverse route is implemented behind the genesis switch
`exports_enabled`, default off. The lane export proof program and its relay
were merged into `main` by 2026-11-11; the Base verifier deployment and any
deployment of the export prover and relay remain open. These are source/test results, not a Base mainnet
deployment or activation on `postfiat-wan-devnet-2`.

The [listing milestone](../plans/active/pft-erc20-base-listing-milestone.md)
leaves P2.5 open on the lock audit. That is the remaining Phase 2 qualification
item, not the only launch gate: token allocation and migration decisions, the
production Safe and contracts, the genesis plan and release qualification remain
separate. The [audit package](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/listings/coinbase/pft-token-audit-package-20261106.md)
is ready for quotes; no external audit report is recorded.

## Access

Both read replicas need an up-to-date **account history index** for wallet
activity. After a restart or release change, verify replica catch-up and
`account_tx_index_status` on each replica. Rebuild a missing or stale index
and confirm an indexed read for a known transaction. See the
[index runbook](../runbooks/account-tx-index.md) and [RPC Overview](../rpc/overview.md).

The November read endpoints and snapshots describe devnet-2. Verify the
chain ID and full genesis hash against trusted testnet-1 configuration
before using a reader. Read access does not grant voting admission.

## What is still open

- **Gate Zero** (Z1–Z3) is open: no community-facing step starts until all three
  close. See [Testnet Path](testnet-path.md).
- **Release gates:** the [Release Gate Inventory](release-gate-inventory.md)
  records 4 done, 16 open and 1 unknown **on 2026-09-01**. It is a historical
  inventory, not a recomputed total for the current source or candidate.
- **External audit:** none is recorded in this repository. See
  [Security](../security/index.md).

## Rehearsal archive compatibility

Rehearsal archives containing public-payer issued Internal or Exit actions
require their original decoder. This includes rejected and mixed batches,
historical commits and snapshot replay. Bare-schedule native payments and
issued deposits retain base validation. The integration specification lists
the affected relay and wallet records.

## How to keep this page current

Update this page when a release is deployed or a fleet observation changes the
facts above. Copy fleet values from [Current State](chain-state-current.md)
or a newer dated operator handoff. Retain the observation date separately from
the documentation review date. Cite source changes to their existing milestones and keep implementation,
qualification and deployment claims separate. A docs refresh is not a fleet probe.
