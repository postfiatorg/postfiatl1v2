# `postfiat-wallet-wasm`

WebAssembly wallet core compiled for `wallet-web/` and `wallet-extension/`.

## Responsibilities

- Performs browser-local ML-DSA-65 key generation, BIP-39 recovery phrase derivation, address checksum formatting, and offline signing for transparent transfers, issued assets, FastPay, NFTs, and swap intents.
- Keeps private key material strictly inside the browser/extension boundary.

## Feature Flags

- `new-devnet-accounts`: Enables multi-scheme PQ root-account signing in WASM builds.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`, `postfiat-execution`, `postfiat-rpc-sdk`.

## Testing

```bash
cargo test --locked -p postfiat-wallet-wasm
```
