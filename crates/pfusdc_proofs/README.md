# `postfiat-pfusdc-proofs`

Proof statements and witness verifiers for the Ethereum and Solana pfUSDC bridges.

## Responsibilities

- Defines the ingress, egress, and finality checkpoint statements compiled into the SP1 guest programs under `programs/pfusdc-*` and verified on-host by `postfiat-node` and bridge relayers.

## Feature Flags

- `mldsa-guest-acceleration`, `mldsa-cycle-tracking`: Guest zkVM acceleration and cycle instrumentation.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`, `postfiat-ordering-fast`, `postfiat-consensus-cobalt`.

## Testing

```bash
cargo test --locked -p postfiat-pfusdc-proofs
```
