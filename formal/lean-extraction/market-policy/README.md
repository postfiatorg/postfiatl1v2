# market_policy.rs: proofs about the translated Rust

`formal/lean/navcoin-vault` proves properties of a hand-written model that uses unbounded numbers, and
its README says no theorem there covers overflow. This package takes the other route for one file. Charon and
Aeneas translate `crates/execution/src/market_policy.rs` itself into Lean, and the theorems are about that
translation, with `u128` limits included. It is the pilot named in Phase 4 of
`docs/specs/lean4-milestone-verification-plan.md`.

- Source: `postfiatl1v2` main at `85c307b1784b60bd532f203ed9c4a4119484ce99`, file unedited, SHA-256 in `source.sha256`.
- Tools: Aeneas `nightly-2026.12.21-6aaefc2` with its bundled Charon 0.1.343, Lean 4.36.0.

## What is proved

Each theorem holds for every `u128` input. "Exact" means it gives the result, or the error returned, in every case.

| Rust function | Theorem | Statement |
| --- | --- | --- |
| `mul_div_floor` | `mul_div_floor_exact` | Exact. |
| `mul_div_ceil` | `mul_div_ceil_exact` | Exact. Its last `checked_add` never overflows. |
| `post_mint_backing_invariant_holds_with_unit_scale` | `invariant_exact` | Exact. `Overflow` if either product exceeds `u128`. |
| `post_mint_backing_invariant_holds` | `invariant_default_scale` | The same check at a unit scale of 10^18. |
| `compute_backing_capacity_with_rounding` | `capacity_never_breaks_backing` | See below. |
| `compute_nav_floor_with_unit_scale` | `nav_floor_exact` | Exact. |
| `compute_mint_cap` | `mint_cap_exact` | Exact. The cap is the smallest of its five limits. |

**Capacity.** The comment on `RequirementRounding` says that with `VaultSafeV1` "the capacity never exceeds what
`post_mint_backing_invariant_holds` accepts". `capacity_never_breaks_backing` proves it: for any supply above the
current one and within the reported capacity, the check never returns `false`. It returns `true`, or `Overflow` when
assets times unit scale exceed `u128`.

**Mint cap.** `mint_cap_never_breaks_backing` carries this through `compute_mint_cap`, the way
`recompute_market_ops_envelope` chains the two functions: a mint within the cap has the same guarantee
under `VaultSafeV1`.

`Controls.lean` holds worked examples, including the overstatement under `Legacy` rounding that the same comment
already describes.

## What is not proved

- The rest of `market_policy.rs` is not translated: the wrappers `compute_nav_floor`, `compute_backing_capacity` and
  `compute_backing_capacity_with_unit_scale`, the portfolio floor value, the alignment reserve, the response curves,
  the deploy cap and the venue evidence replay.
- `compute_backing_capacity_with_rounding` has no exact theorem for its error cases, and nothing is claimed about
  capacity under `Legacy` rounding beyond the examples.
- Under `VaultSafeV1` the reported capacity is safe, not exact: rounding can make it smaller than the room the backing
  check would accept.
- Callers are out of scope. The theorems do not show that a transaction runs the backing check, or that the assets
  and supply passed in are right.

## What the result trusts

- Charon and Aeneas translate the Rust correctly, and Aeneas's Lean library models `u128` arithmetic correctly.
- Charon reads the code with its own compiler, `nightly-2026-11-25`. The node is built with Rust 1.95.0.
- The Lean kernel and its three standard axioms: `propext`, `Classical.choice`, `Quot.sound`. `Axioms.lean` prints
  the axioms behind every theorem at build time. There is no `sorry` and no added axiom.

## Run it

Linux x86_64 with `rustup`, `elan` and `curl`. `translate.sh` downloads the Aeneas release and checks its SHA-256.

```bash
cd formal/lean-extraction/market-policy
./regenerate.sh                # translate the Rust again and compare with Generated.lean
lake exe cache get             # prebuilt Mathlib
lake build --wfail             # check every proof and print the axioms
python3 altered_copies.py      # break the Rust ten ways; the proofs must reject each copy
```

After an intended change to `market_policy.rs`, run `./regenerate.sh --write` and `lake build --wfail`. A proof that
no longer compiles means the theorem is false for the new code or the proof needs updating.

`formal/lean/README.md` says new proofs must land in `formal/lean`. This folder departs from that because
`scripts/check-lean-formal-proofs` treats every folder there as a Lean 4.20.0 package, and this Aeneas release needs
4.36.0. No existing CI job runs it.
