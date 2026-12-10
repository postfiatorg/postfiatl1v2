# `postfiat-privacy-orchard`

Asset-Orchard / Halo2 shielded privacy adapter for Post Fiat L1.

## Responsibilities

- Adapts Zcash's upstream `orchard` and pinned `halo2_proofs` (`third_party/halo2_proofs`) to typed Post Fiat assets (Asset-Orchard).
- Implements private deposit, spend, swap, and egress circuits, note encryption, Merkle frontier maintenance, and deterministic verifying-key loading from `artifacts/`.
- Note: Orchard/Halo2 is discrete-log based (not post-quantum); post-quantum shielded payments live in `privacy_binius` and `privacy_binius_wallet`.

## Feature Flags

- `asset-orchard-vk-dev-env`: Allows loading development verifying keys from environment paths (off by default).

## Internal Dependencies

`postfiat-crypto-provider`.

## Testing

```bash
cargo test --locked -p postfiat-privacy-orchard
```
