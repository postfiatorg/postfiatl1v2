# `postfiat-cobalt-decision-oracle`

Independent decision oracle for the Cobalt activate-or-retire verification benchmark.

Deliberately carries **zero dependency** on `postfiat-consensus-cobalt` so oracle verdicts cannot share implementation bugs with the production Cobalt crate.

## Testing

```bash
cargo test --locked -p postfiat-cobalt-decision-oracle
```
