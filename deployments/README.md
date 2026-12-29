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

Since 28 December 2026 the bridge supports Solana only. These records describe earlier deployments.

The [A651 mint and redeem controller](../docs/navcoins/uniswap-pool.md#related-contracts) on Ethereum is `0xd5c4200b74929952dca4db70fdc65317c2705207`. This repository does not contain the deployed controller's source.

### Vault records

Program IDs below are the first 16 hexadecimal digits of the withdrawal executable's SHA-256. The linked records give the full hashes where known. An ELF is the compiled program.

| Vault and record | Vault and verifier source | Build settings | Withdrawal program | Tools and missing inputs |
| --- | --- | --- | --- | --- |
| [Ethereum runtime audit](../docs/status/bridge-audit-map.md) `0xe7a432a28b20621a70e845c7f202004cf98e7a2c` | [L1 and verifier at `087e3d157`][eth] | [Solidity 0.8.24, Cancun, optimizer 200 runs][audit] | `4d5f84493c9b02b0`. ELF absent from public history. | [Runtime check][audit] and [withdrawal service](../ops/withdraw/service.py) for this address. The [proof host](../ops/withdraw/proof_host.rs) requires the missing ELF. |
| [Ethereum epoch 5](pfusdc-eth-mainnet-20260728-epoch5/manifest.mainnet-epoch5.json) `0xaaa78fda7062efce769e95cd72fc55e507bc8183` | [L1 and verifier at `40a8c1ec1`][five] | Solidity 0.8.24, Cancun, [optimizer 200 runs][five-build] | [`ea0d3ef37ade9e24` at `40a8c1ec1`][five-elf] | [Proof script][proof] and [withdrawal script][send] require the [archived manifest][five-manifest], sender and a compatible prover. |
| [Ethereum epoch 4](pfusdc-eth-mainnet-20260726-epoch4/manifest.mainnet-epoch4.json) `0x8583409ddbac984ec195dfa06a21103d92403c1e` | [L1 and verifier at `087e3d157`][eth] | Solidity 0.8.24, Cancun, [optimizer 200 runs][eth-build] | [`c36e8afcba15b3a7` at `087e3d157`][early-elf] | [Archived sender][sender] fixes the amount and recipient. The current withdrawal script excludes this epoch. |
| [Ethereum epoch 3](pfusdc-eth-mainnet-20260726/manifest.mainnet-epoch3.json) `0x47d54874a708c4bf25ffd547f61f695fff940af9` | Exact L1 source missing. [V2 at `6b425e2f0`][early] differs in metadata. [Verifier source at `f30d3683a`][arb]. | Manifest records Solidity 0.8.24 and Cancun. [Foundry config][arb-build] specifies 200 optimizer runs. | [`c36e8afcba15b3a7` at `087e3d157`][early-elf] | No epoch 3 sender. The current withdrawal script excludes this epoch. |
| [Ethereum epoch 6 successor](pfusdc-eth-mainnet-20260809-epoch6-successor/manifest.mainnet-epoch6.json) `0x4939a45caa85da31fb26d7dbe6477b45f7f08688` | [L1 and verifier at `9d14fdcc9`][six] | Solidity 0.8.24, Cancun, [optimizer 200 runs][six-build] | `4d5f84493c9b02b0`. ELF absent from public history. | [Proof script][proof] and [withdrawal script][send] require the [archived manifest][six-manifest], sender, matching ELF and compatible prover. |
| [Arbitrum One manifest][arb-record] `0x850e4ceea147f3551c68c2251129e5945d0afb58` | [V2 and verifier source at `f30d3683a`][arb]. The archived manifest records both addresses. | [Foundry config][arb-build] specifies Solidity 0.8.24 and 200 optimizer runs. Deployment settings and EVM target are unrecorded. | The manifest gives no withdrawal program ID. [`8e2464227d7428d9` at `00cd0c1a7`][arb-elf] is archived without a deployment match in that record. | No Arbitrum withdrawal sender. |

L1 and V2 refer to `ERC20BridgeVaultL1.sol` and `ERC20BridgeVaultV2.sol`. The verifier is `PFTLFinalityVerifierV1.sol`. A source revision identifies files available in Git. The [runtime audit][audit] checks just the first row.

The [withdrawal script][send] requires epoch 5 or later, the [archived sender][sender], compiled contract ABIs and an external dependency. The [proof script][proof] checks the selected program against the prover. The [current prover](../tools/pfusdc-tier4-prover/src/egress_identity.rs) and [two rebuild checks](../.github/workflows/arc-proof-identities.yml) cover Arc v2 and pfETH v1 only. They do not supply the Ethereum withdrawal programs above.

[eth]: https://github.com/postfiatorg/postfiatl1v2/tree/087e3d1578428028d3bb76e71744ff8614d300fe/crates/ethereum-contracts/src
[five]: https://github.com/postfiatorg/postfiatl1v2/tree/40a8c1ec1108e837b7ff9a2442045342e74f18bb/crates/ethereum-contracts/src
[six]: https://github.com/postfiatorg/postfiatl1v2/tree/9d14fdcc9e58ebcd240b71ff5c26714d7701d530/crates/ethereum-contracts/src
[arb]: https://github.com/postfiatorg/postfiatl1v2/tree/f30d3683ab7dd5065598b4944bbd918a210b04d4/crates/ethereum-contracts/src
[early]: https://github.com/postfiatorg/postfiatl1v2/blob/6b425e2f026d59cc81276be9f28a86dd30da60be/crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol
[arb-record]: https://github.com/postfiatorg/postfiatl1v2/blob/66e2c7a356aef6dd374c5789beff308338bb4b0e/docs/evidence/pfusdc-fast-ingress-20260719/deployment-manifest.json
[eth-build]: https://github.com/postfiatorg/postfiatl1v2/blob/087e3d1578428028d3bb76e71744ff8614d300fe/crates/ethereum-contracts/foundry.toml
[five-build]: https://github.com/postfiatorg/postfiatl1v2/blob/40a8c1ec1108e837b7ff9a2442045342e74f18bb/crates/ethereum-contracts/foundry.toml
[six-build]: https://github.com/postfiatorg/postfiatl1v2/blob/9d14fdcc9e58ebcd240b71ff5c26714d7701d530/crates/ethereum-contracts/foundry.toml
[arb-build]: https://github.com/postfiatorg/postfiatl1v2/blob/f30d3683ab7dd5065598b4944bbd918a210b04d4/crates/ethereum-contracts/foundry.toml
[five-elf]: https://github.com/postfiatorg/postfiatl1v2/blob/40a8c1ec1108e837b7ff9a2442045342e74f18bb/programs/pfusdc-egress/elf/pfusdc-egress-program
[early-elf]: https://github.com/postfiatorg/postfiatl1v2/blob/087e3d1578428028d3bb76e71744ff8614d300fe/programs/pfusdc-egress/elf/pfusdc-egress-program
[arb-elf]: https://github.com/postfiatorg/postfiatl1v2/blob/00cd0c1a7a1129a0fd7aea7cc8ef92f615502faa/programs/pfusdc-egress/elf/pfusdc-egress-program
[sender]: https://github.com/postfiatorg/postfiatl1v2/blob/6edf57f84fc78bada1f108f8c12a4a59277ce34a/docs/evidence/pfusdc-eth-campaign-20260725/lane-mainnet/recovery-epoch4/egress/withdraw_mainnet.py
[five-manifest]: https://github.com/postfiatorg/postfiatl1v2/blob/6edf57f84fc78bada1f108f8c12a4a59277ce34a/docs/evidence/a666-acceptance-20260728/phase-5-transparent-redeem-verify/pfusdc-egress/recovery-epoch5/deploy/manifest.postdeploy-enriched.json
[six-manifest]: https://github.com/postfiatorg/postfiatl1v2/blob/6edf57f84fc78bada1f108f8c12a4a59277ce34a/docs/evidence/a666-egress-lane-redeploy-20260809/epoch6-successor/deploy/manifest.postdeploy-enriched.json
[audit]: ../scripts/bridge-audit-ethereum-runtime
[proof]: ../scripts/a666-mainnet-pfusdc-proof-egress.sh
[send]: ../scripts/a666-mainnet-pfusdc-withdraw.py
