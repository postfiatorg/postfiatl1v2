# fee_schedule_v1.rs: the Rust equals the Lean model

`docs/specs/fee-schedule-v1.md` makes the Lean model in `formal/lean/fee-schedule-v1` authoritative for every fee
number and formula. Until now one test linked the Rust to that model, `lean_fee_schedule_v1_conformance.rs`, and it
compares 24 fixed vectors. This package compares them on every input. Charon and Aeneas translate the fee functions of
`crates/execution/src/fee_schedule_v1.rs` into Lean, and the theorems say the translation returns the model's number.

- Source: `postfiatl1v2` main at `85c307b1784b60bd532f203ed9c4a4119484ce99`. The Rust and the model are unedited; `source.sha256`
  has their SHA-256. The model is imported from its own folder, not copied. The fee constants come from
  `crates/types/src/core_chain.rs`; their values are in `Funs.lean`, so `regenerate.sh` catches a change to one.
- Tools: Aeneas `nightly-2026.12.21-6aaefc2` with its bundled Charon 0.1.343, Lean 4.36.0.

## What is proved

Each theorem holds for all 17 transaction families, all four signature schemes and every value of the metrics.

| Rust function | Theorem | Returns the model's number, and `None` exactly when |
| --- | --- | --- |
| `minimum_fee_v1` | `minimum_fee_v1_exact` | the state bytes or the fee exceed `u64::MAX` |
| `tx_proof_units_v1` | `tx_proof_units_exact` | the units exceed `u64::MAX` |
| `canonical_state_bytes` | `canonical_state_bytes_exact` | the state bytes exceed `u64::MAX` |

None of the three can panic, and no `u128` step inside them overflows. That is the rule in Section 4.1 of the
specification: checked integers, and an overflow rejects the transaction.

**Where the model is silent.** The Rust counts state bytes first, so `minimum_fee_v1` returns `None` for both governance
batches when `23,296 * amendment_count` passes `u64::MAX`, which takes more than 7.9 * 10^14 amendments. There the model
can still give a fee that fits in a `u64`: always 0 for `GovernanceQuorumBatch`, and at least a 256th of the state bytes
for `GovernanceRelayedBatch`. `minimum_fee_v1_exact` covers both cases. `Controls.lean` has the quorum batch as an example.
No valid block reaches it: a quorum batch is capped at 4 amendments per block, and a relayed batch, which that cap does
not cover (specification L-8), must fit the 1 MiB batch payload limit.

## What is not proved

- How the node fills in `TxMetrics` from a transaction, and what its callers do with the fee. The v2 activation changes
  the metrics some callers pass in (split swaps count as two proofs, for example). It uses the same three functions.
- `SigScheme::for_algorithm`, `TxMetrics::new`, `fee_payer_witness` and the rest of the file.
- The block budgets, the activation rule and admission, which the model covers but this package does not link to the Rust.
- That the constants are the right prices. The theorems say code and model agree on them.

## What the result trusts

- Charon and Aeneas translate the Rust correctly, and Aeneas's Lean library models `u64` and `u128` arithmetic correctly.
- Four short definitions in `FunsExternal.lean`, written by hand from the Rust documentation because Aeneas leaves these
  library functions open: `u64::try_from(u128)`, `Result::ok`, and the two halves of `?` on an `Option`.
- The field-by-field map `abs` in `StateBytes.lean` from Rust metrics to model metrics.
- Charon reads the code with its own compiler, `nightly-2026-11-25`. The node is built with Rust 1.95.0.
- The Lean kernel and its three standard axioms: `propext`, `Classical.choice`, `Quot.sound`. `Axioms.lean` prints the
  axioms behind every theorem at build time. There is no `sorry` and no added axiom. `FunsExternal_Template.lean` is
  Aeneas's own list of what it leaves open; nothing imports it.

## Run it

Linux x86_64 with `rustup`, `elan` and `curl`. `translate.sh` downloads the Aeneas release and checks its SHA-256.

```bash
cd formal/lean-extraction/fee-schedule-v1
./regenerate.sh                # translate the Rust again and compare with the committed files
lake exe cache get             # prebuilt Mathlib
lake build --wfail             # check every proof and print the axioms
python3 altered_copies.py      # change the Rust 21 ways; the proofs must reject each copy
```

Fifteen of the altered copies change one fee rule each and cover all 14 arms of the match in `minimum_fee_v1`. The script
checks that the proof breaks for exactly the families whose fee the change touches. Six more copies change the rounding,
the overflow handling, the state bytes, the proof units and a constant.

After an intended change to a fee, change the model and the Rust, then run `./regenerate.sh --write` and
`lake build --wfail`. If only one side changed, the build fails.

`formal/lean/README.md` says new proofs must land in `formal/lean`. This folder departs from that because
`scripts/check-lean-formal-proofs` treats every folder there as a Lean 4.20.0 package, and this Aeneas release needs
4.36.0. No existing CI job runs it.
