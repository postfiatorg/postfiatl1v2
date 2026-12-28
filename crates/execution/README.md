# `postfiat-execution`

Deterministic state-transition engine for Post Fiat L1.

## Responsibilities

- Validates and executes transparent transfers, fee burning, issued assets, NAVCoin vaults, NFTs, escrows, W6 atomic swaps, FastPay/FastSwap settlements, bridge ingress/egress claims, governance amendments, and shielded pool transitions.
- Enforces governed activation heights so historical chain replay remains byte-identical across upgrades.
- Produces canonical receipts, state-root commitments, and deterministic execution errors without performing disk or network I/O.

## Feature Flags

- `new-devnet-accounts`: Enables multi-scheme PQ root-account execution rules.
- `experimental-slh`: Enables experimental SLH-DSA account verification paths.
- `engine-fixture-audit`: Enables fixture auditing helpers for state-engine parity checks.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`, `postfiat-bridge`, `postfiat-nav-reserve-protocol`.

## Testing

```bash
cargo test --locked -p postfiat-execution
```
