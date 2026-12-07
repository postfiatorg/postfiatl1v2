# `postfiat-bridge`

External chain checkpoint verification, receipt-proof validation, and bridge packet primitives for Ethereum, Base, and Solana routes.

## Responsibilities

- Validates external-lane headers, checkpoints, deposit/withdrawal packets, and settlement receipts consumed by `postfiat-execution` and `postfiat-node`.
- Encodes canonical domain-separated digests shared with EVM/Solana contracts and SP1 guest proof programs.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`.

## Testing

```bash
cargo test --locked -p postfiat-bridge
```
