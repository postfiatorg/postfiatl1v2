# `postfiat-crypto-provider`

Cryptographic signing, verification, and hashing boundary for Post Fiat L1.

## Responsibilities

- Encapsulates post-quantum signatures: FIPS 204 ML-DSA-65 (via vendored `third_party/fips204`) and FIPS 205 SLH-DSA (via vendored `third_party/fips205` under feature flags).
- Exposes domain-separated SHA3-384 / SHA-256 helpers, key generation, address derivation primitives, and root-account multi-scheme authorization checks.
- Has zero internal crate dependencies so it can be shared cleanly across host binaries, WASM wallets, and SP1 proof guests.

## Feature Flags

- `new-devnet-accounts`: Enables multi-scheme PQ root-account key formats and verifiers.
- `slh-sha2`, `experimental-slh`: Enables FIPS 205 SLH-DSA-SHA2 signing and verification.
- `mldsa-guest-acceleration`, `sp1-cycle-tracking`: Optimizations and cycle counters for SP1 zkVM guest builds.
- `admission-work-counts`: Optional verification work counters.

## Testing

```bash
cargo test --locked -p postfiat-crypto-provider
cargo test --locked -p postfiat-crypto-provider --features new-devnet-accounts
```
