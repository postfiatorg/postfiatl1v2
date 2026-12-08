# `postfiat-consensus-cobalt`

Cobalt trust-graph and agreement engine for validator-registry and UNL governance ratification.

## Responsibilities

- Implements Cobalt's trust-graph intersection checks, quorum agreement, and amendment ratification rules.
- Scoped strictly to validator-registry and trust-graph governance; block ordering and finality are handled by `postfiat-ordering-fast` and `postfiat-node`.
- Exercised by the independent `cobalt_decision_oracle`, `cobalt_adversarial_oracle`, and `cobalt_e1..e3_harness` crates.

## Feature Flags

- `cobalt-unsafe-simulation`: Enables simulation-only helpers excluded from production builds.

## Internal Dependencies

`postfiat-types`, `postfiat-crypto-provider`.

## Testing

```bash
cargo test --locked -p postfiat-consensus-cobalt
```
