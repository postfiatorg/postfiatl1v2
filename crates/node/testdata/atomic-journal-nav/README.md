# Atomic swap journal reserve fixture

The journal test registers the NAV asset at height 1, commits three signed governance amendments at heights 2–4, submits and finalizes its reserve at height 5, and recovers the swap at height 6. The proof binds the exact genesis, asset, profile, and height-1 observation. The synthetic custodian attests both quantity and valuation in the witness. The test signs the source response over the proof's public values at submission.

To reproduce the proof locally from the repository root, use the checked-in reserve guest and the pinned SP1 toolchain.

```bash
kit=tools/nav-reserve-proof
fixture=crates/node/testdata/atomic-journal-nav
work=$(mktemp -d)
export SP1_PROVER=cpu
reserve_proof() {
    cargo run --manifest-path "$kit/Cargo.toml" --locked --release \
        -p postfiat-reserve-proof --features sp1 -- "$@"
}
reserve_proof witness build --input "$fixture/witness.json" --output "$work/witness.cbor"
reserve_proof prove --witness "$work/witness.cbor" \
    --elf "$kit/elf/postfiat-reserve-proof-guest" --output-dir "$work/proof"
xxd -r -p "$fixture/public-values.hex" | cmp - "$work/proof/public-values.bin"
```

The prover verifies the generated proof before writing it. Public values must match byte for byte. Groth16 proof bytes can vary between runs.
