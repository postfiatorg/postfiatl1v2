# SpendingMeter::after_debit: the spending limit holds in the Rust

A root account's spending limit is meant to cap how much native PFT its everyday key can move in one block window.
`SpendingMeter::after_debit` in `crates/types/src/root_accounts.rs` decides each debit against that cap. The model in
`formal/lean/account-gov-v1` proves the cap for one step, on a hand-written copy of the function with unbounded numbers.
This package proves it for the Rust itself, over any number of debits. Charon and Aeneas translate the function into Lean,
and the theorems are about that translation.

- Source: `postfiatl1v2` main at `85c307b1784b60bd532f203ed9c4a4119484ce99`. The Rust and the model are unedited; `source.sha256`
  has their SHA-256. The model is imported from its own folder, not copied.
- Tools: Aeneas `nightly-2026.12.21-6aaefc2` with its bundled Charon 0.1.343, Lean 4.36.0.

## What is proved

**`after_debit_exact`**, for every meter, height, window width and debit:

1. The Rust returns `bad_guard_height` exactly when the height or the width is zero, or the height falls in an earlier
   window.
2. Otherwise it returns `guard_meter_overflow` exactly when the new total exceeds `u128::MAX`.
3. Otherwise it does what the model does: the same refusal, or the same new meter.

It never panics. Case 2 is the only difference from the model, which accepts there. The model's README says the Rust is
"strictly more restrictive"; this is the proof.

**`spending_limit_holds`**, the property an account owner relies on:

```lean
theorem spending_limit_holds (w L : U64) (m : SpendingMeter) (ds : List (U64 × U128)) (k : Nat)
    (hl : m.limit = some L) (ha : Accepts w m ds) : spent w k ds ≤ L.val
```

Take any starting meter and any list of debits at any heights. If the Rust accepts them one after the other under one
constant limit `L`, the ones that fall in window `k` total at most `L`, for every `k`. A debit of zero is accepted even when
the meter is already over its limit, and adds nothing to the total.

## What is not proved

- That each path that spends with the everyday key calls `after_debit`, passes the right height and amount, and stores
  the result.
- What happens when the root key changes the limit. The theorem covers a run of debits under one limit.
- Other assets. The meter counts native PFT only.
- The rest of `root_accounts.rs`, and the rest of the account model.

## What the result trusts

- Charon and Aeneas translate the Rust correctly, and Aeneas's Lean library models `u64` and `u128` arithmetic correctly.
- One short definition in `FunsExternal.lean`, written by hand from the Rust documentation because Aeneas leaves the
  library function open: `Option::and_then`.
- The field-by-field map `abs` in `Exact.lean` from the Rust meter to the model's.
- Charon reads the code with its own compiler, `nightly-2026-11-25`. The node is built with Rust 1.95.0.
- The Lean kernel and its three standard axioms: `propext`, `Classical.choice`, `Quot.sound`. `Axioms.lean` prints the
  axioms behind both theorems at build time. There is no `sorry` and no added axiom. `FunsExternal_Template.lean` is
  Aeneas's own list of what it leaves open; nothing imports it.

## Run it

Linux x86_64 with `rustup`, `elan` and `curl`. `translate.sh` downloads the Aeneas release and checks its SHA-256.

```bash
cd formal/lean-extraction/spending-meter
./regenerate.sh                # translate the Rust again and compare with the committed files
lake exe cache get             # prebuilt Mathlib
lake build --wfail             # check every proof and print the axioms
python3 altered_copies.py      # change the Rust ten ways; the proof must reject each copy
```

For each altered copy, `altered_copies.py` also runs both translations on one debit, with a limit of 100 and windows 10
blocks wide, and prints the right answer next to the wrong one.

After an intended change to the function, change the model and the Rust, then run `./regenerate.sh --write` and
`lake build --wfail`.

`formal/lean/README.md` says new proofs must land in `formal/lean`. This folder departs from that because
`scripts/check-lean-formal-proofs` treats every folder there as a Lean 4.20.0 package, and this Aeneas release needs
4.36.0. No existing CI job runs it.
