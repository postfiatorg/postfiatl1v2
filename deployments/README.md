# Deployments

> **Internal engineering record.** Each directory is the record of one release
> or deployment: inputs, deploy sheets, signed manifests, receipts and observed
> rollout data, written at the time. A directory here does not mean the release
> is running now. For what runs on the network, read
> [Network Status](../docs/status/network-status.md) and the full log in
> [Current State](../docs/status/chain-state-current.md).

Directory names are `<release-or-route>-<YYYYMMDD>`, for example
`storage-lease-20260831` or `combined-fastpay-20260928`. Releases deployed
after 2026-09-28 (`signer-rotation-20261007`, `fastlane-cap-20261014`,
`store-handle-20261021`) keep their records on their `release/*` branches; the
Current State log links to them.

Scripts and receipts refer to these paths, so do not move or rename them.

## Legacy EVM vaults and A651

Since 28 December 2026 the bridge supports Solana only. These addresses identify earlier deployments for audits and withdrawals.

| Vault | Record | Contract revision |
| --- | --- | --- |
| Ethereum `0xe7a432a28b20621a70e845c7f202004cf98e7a2c` | [bridge audit map](../docs/status/bridge-audit-map.md) | `ERC20BridgeVaultL1.sol` at [`544130028`](https://github.com/postfiatorg/postfiatl1v2/blob/544130028fd928a5fd32177b27980d5d0522689a/crates/ethereum-contracts/src/ERC20BridgeVaultL1.sol) |
| Ethereum `0xaaa78fda7062efce769e95cd72fc55e507bc8183` | [`pfusdc-eth-mainnet-20260728-epoch5`](pfusdc-eth-mainnet-20260728-epoch5/) | `ERC20BridgeVaultL1.sol` at [`544130028`](https://github.com/postfiatorg/postfiatl1v2/blob/544130028fd928a5fd32177b27980d5d0522689a/crates/ethereum-contracts/src/ERC20BridgeVaultL1.sol) |
| Ethereum `0x8583409ddbac984ec195dfa06a21103d92403c1e` | [`pfusdc-eth-mainnet-20260726-epoch4`](pfusdc-eth-mainnet-20260726-epoch4/) | `ERC20BridgeVaultL1.sol` at [`544130028`](https://github.com/postfiatorg/postfiatl1v2/blob/544130028fd928a5fd32177b27980d5d0522689a/crates/ethereum-contracts/src/ERC20BridgeVaultL1.sol) |
| Ethereum `0x47d54874a708c4bf25ffd547f61f695fff940af9` | [`pfusdc-eth-mainnet-20260726`](pfusdc-eth-mainnet-20260726/) | `ERC20BridgeVaultV2.sol` at [`6b425e2f0`](https://github.com/postfiatorg/postfiatl1v2/blob/6b425e2f026d59cc81276be9f28a86dd30da60be/crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol) (same instructions, other metadata hash) |
| Ethereum `0x4939a45caa85da31fb26d7dbe6477b45f7f08688` | [`pfusdc-eth-mainnet-20260809-epoch6-successor`](pfusdc-eth-mainnet-20260809-epoch6-successor/) | `ERC20BridgeVaultL1.sol` at [`544130028`](https://github.com/postfiatorg/postfiatl1v2/blob/544130028fd928a5fd32177b27980d5d0522689a/crates/ethereum-contracts/src/ERC20BridgeVaultL1.sol) |
| Arbitrum One `0x850e4ceea147f3551c68c2251129e5945d0afb58` | [backing runbook](../docs/runbooks/pfusdc-backing-headroom.md) | `ERC20BridgeVaultV2.sol` at [`f30d3683a`](https://github.com/postfiatorg/postfiatl1v2/blob/f30d3683ab7dd5065598b4944bbd918a210b04d4/crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol) |

The A651 mint and redeem controller on Ethereum is `0xd5c4200b74929952dca4db70fdc65317c2705207`.
See [MintController](../crates/ethereum-contracts/src/MintController.sol) and the [A651 migration](../crates/ethereum-contracts/src/A651ToA666MigrationV1.sol).

- [Runtime audit](../scripts/bridge-audit-ethereum-runtime) reads the Ethereum vault and its verifier chain.
- [Withdrawal service](../ops/withdraw/service.py) handles the Ethereum vault beginning `0xe7a4`.
- [Proof generation](../scripts/a666-mainnet-pfusdc-proof-egress.sh) and [withdrawal](../scripts/a666-mainnet-pfusdc-withdraw.py) cover epochs 5 and 6.
  Use the [historical sender](https://github.com/postfiatorg/postfiatl1v2/blob/6edf57f84fc78bada1f108f8c12a4a59277ce34a/docs/evidence/pfusdc-eth-campaign-20260725/lane-mainnet/recovery-epoch4/egress/withdraw_mainnet.py) with `--withdrawal-sender` and the matching post-deployment manifest for [epoch 5](https://github.com/postfiatorg/postfiatl1v2/blob/6edf57f84fc78bada1f108f8c12a4a59277ce34a/docs/evidence/a666-acceptance-20260728/phase-5-transparent-redeem-verify/pfusdc-egress/recovery-epoch5/deploy/manifest.postdeploy-enriched.json) or [epoch 6 successor](https://github.com/postfiatorg/postfiatl1v2/blob/6edf57f84fc78bada1f108f8c12a4a59277ce34a/docs/evidence/a666-egress-lane-redeploy-20260809/epoch6-successor/deploy/manifest.postdeploy-enriched.json).
- The epoch 4 sender has a fixed amount and recipient. The epoch 3 and Arbitrum vaults expose `withdrawWithProof(bytes,bytes)`.

Each verifier accepts a specific withdrawal program. Match the program to the deployed verifier before using the tools.
The [earlier source tree](https://github.com/postfiatorg/postfiatl1v2/tree/8a59736d05e75561b8b755121d1852b0b6bb6c2c) includes the retired deployment scripts and ingress programs.
