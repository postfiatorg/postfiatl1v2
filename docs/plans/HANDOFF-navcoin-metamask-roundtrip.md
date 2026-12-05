# NAVCoin MetaMask round trip

The 12 November 2026 handoff recorded a staged ingress anchor at slot 15634944. It had no inclusion receipt. Later fixtures record a committee-bound anchor at slot 15641856 and an accepted epoch-11 activation at height 1256. [Governance batch](../../programs/pfusdc-eth-mainnet-ingress/tests/fixtures/block-1256-governance.json) · [Accepted receipt](../../programs/pfusdc-eth-mainnet-ingress/tests/fixtures/block-1256-receipt.json)

The Ethereum export journal tracks signed committee ancestry, minting, expired-packet cancellation and the remaining proof and release gates. The Python command and NAV Markets view reproduce its local qualification evidence. [Active milestone](active/MILESTONE-navcoin-metamask-roundtrip.md) · [Local export checks](../navcoins/pftl-tools.md#local-ethereum-export-checks)
