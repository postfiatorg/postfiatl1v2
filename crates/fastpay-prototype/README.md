# `postfiat-fastpay-prototype`

Standalone M1 safety and cancellation prototype for FastPay owned-value consensusless settlement.

## Responsibilities

- Models owned-value object locking, certificate quorum safety, and cancellation recovery independently of the full validator daemon.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`, `postfiat-execution`.

## Testing

```bash
cargo test --locked -p postfiat-fastpay-prototype
```
