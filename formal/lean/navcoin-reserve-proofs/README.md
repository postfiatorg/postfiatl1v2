# NAVCoin reserve overlay and receipt-proof bounds: Lean 4 model and proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
decidable arithmetic in two Rust crates of the `navcoin` component:

- `crates/nav_reserve_protocol`: how a subscription overlay is added to the
  verified net assets of a reserve proof.
- `crates/pftl_uniswap_proofs`: the size bounds on a receipt or checkpoint
  witness and the primary-market spread guardrail. The quorum rule that a
  witness must satisfy lives in `crates/ordering_fast` and is modelled here too.

The rules are specified in `docs/specs/navcoin-reserve-and-receipt-proofs-v1.md`.
The model was written from the Rust at commit `ad33891d7`.

Run it with Lean 4.20.0:

```bash
cd formal/lean/navcoin-reserve-proofs
lake build --wfail                             # warnings are errors
lake env lean NavcoinReserveProofs/Verify.lean # prints the axioms of every theorem
lake exe navcoin_reserve_proofs_check          # executable checks on concrete values
```

Or run the repository checker from the repository root (with `LEAN4CHECKER` set
to the pinned `lean4checker v4.20.0` binary from `formal/lean/lean4checker.sha256`):

```bash
scripts/check-lean-formal-proofs
```

39 theorems, all listed in `NavcoinReserveProofs/Verify.lean`, each depending
only on `propext`, `Classical.choice` and `Quot.sound`. 36 executable checks.
No `sorry`, `admit`, `native_decide` or custom `axiom`. `lean-check.toml` pins
the SHA-256 fingerprint of every theorem statement (39) and every package-local
definition they refer to (43).

## What is not covered

Read this before relying on any theorem here.

- **The model is hand-written.** Every definition was typed by a person from
  the Rust. Nothing links it mechanically to the Rust: no extraction, no
  generated code, no differential test. If the Rust changes, the model does
  not, and the proofs still pass.
- **Hash collision resistance.** No hash is modelled: not SHA3-384 (the
  composite source root, the public-values hash, block and receipt
  identifiers), not Keccak-256 (the Ethereum commitments and the proof
  nullifier), not the receipt Merkle tree. Every statement of the form "the
  root binds these fields" rests on the hash functions and is outside this
  package.
- **Signature verification.** ML-DSA-65 signatures on votes and on committee
  rotation authorizations are not modelled. The quorum theorems count seats
  that signed. That each counted vote carries a valid signature from a distinct
  committee member is checked by the Rust and assumed here.
- **The SP1 proof program.** The guest in `programs/pftl-uniswap-receipt`, the
  SP1 proof system, the Groth16 wrapper, the verifying key and the Solidity
  verifier are not modelled. The model says what the Rust statement function
  refuses; it does not say that a proof accepted on Ethereum came from that
  function.
- **Where the committee comes from.** The Rust statement takes the first
  committee of a proof from the witness. The model does the same: every quorum
  theorem is about a committee that is given. Nothing here shows that the
  given committee is the real validator set.
- **Everything in the receipt statement that is an equality between fields.**
  The receipt, route state and mint packet checks (about 30 field equalities)
  are not modelled. They are plain comparisons and are covered by the spec and
  by review, not by a theorem.
- **Machine widths other than the overlay sum.** The overlay theorems carry the
  `u64` limit. The quorum functions use natural numbers; the Rust refuses
  `usize` overflow of `2 * validator_count`, which cannot occur for the at most
  64 members a witness may carry.
- **`NavReservePublicValuesV1::validate` and hex checks.** The composite root
  function validates the public values and the overlay root before it adds.
  Those refusals are not modelled.
- **The one difference between the two witness kinds.** The checkpoint bounds
  check requires the genesis hash and the prior checkpoint to be 48 bytes of
  hex after checking the schema and before the other bounds. The receipt bounds check requires only that they
  are not empty and decodes them later. The model has the receipt form.

## What is proved

### `NavcoinReserveProofs/Overlay.lean` (spec rules R2, R3 and R5)

- `overlayTotal_zero_refused`: a zero overlay is refused.
- `overlayTotal_overflow_refused`: a sum above `2^64 - 1` is refused.
- `overlayTotal_eq_some_iff`: the function succeeds exactly when the overlay is
  nonzero and the sum fits, and the total is then the exact sum.
- `overlayTotal_bounds`: an accepted total is above the proved net assets and
  fits in a `u64`.
- `packetProofNetAssets_refuses_excess`: the validator refuses an overlay
  larger than the packet's net assets.
- `overlay_roundtrip_from_packet`, `packet_roundtrip_from_overlay`: on the
  validator path with a positive overlay the total equals the packet's own figure, so the addition
  cannot overflow there. The positivity hypothesis excludes H7, where a present
  zero-valued overlay prevents submission.
- `overlayTotal_strict_mono`: a larger overlay on the same proof gives a larger
  total.

### `NavcoinReserveProofs/Quorum.lean` (spec rules R8 and R9)

The rule is taken from `bft_quorum_threshold`: `quorum = floor(2n/3) + 1`, and
`bft_fault_tolerance`: `f = floor((n-1)/3)`.

- `quorumThreshold_zero_refused`, `faultTolerance_zero_refused`: an empty
  committee has no threshold.
- `quorumThresholdNat_le_size`, `quorumThresholdNat_gt_two_thirds`,
  `quorumThresholdNat_minimal`: the threshold is the least count strictly above
  two thirds, and a nonempty committee can meet it.
- `qcVoteCountAccepted_below_quorum_refused`, `qcVoteCountAccepted_iff`,
  `qcVoteCountAccepted_empty_committee_refused`: a certificate with fewer votes
  than the threshold is refused, for every committee size.
- `two_quorums_exceed_size_plus_faults`: `2·quorum > n + f`.
- `two_quorums_overlap_exceeds_faults`: two quorums over the same `n` seats
  share more than `f` seats.
- `two_quorums_share_a_non_faulty_member`: with at most `f` faulty seats, two
  quorums share at least one seat that is not faulty.
- `quorumThresholdNat_gt_faultTolerance`, `faultToleranceNat_lt_third`,
  `honest_members_reach_quorum`: faulty members alone never form a quorum, and
  the others always can.

### `NavcoinReserveProofs/Bounds.lean` (spec rules R6, R7 and R15)

- `witnessBoundsOk_bounds`: an accepted witness has 1 to 64 committee members
  and at most 64 ancestry steps, each inside its own bounds.
- `witnessBoundsOk_refuses_long_ancestry`,
  `witnessBoundsOk_refuses_large_committee`,
  `witnessBoundsOk_refuses_empty_committee`: the three refusals.
- `witnessBoundsOk_blocks_le`: one proof covers at most 65 blocks.
- `witnessBoundsOk_committee_entries_le`: one witness carries at most 8256
  committee entries.
- `stepBoundsOk_iff`, `stepBoundsOk_rotation_needs_payload`: the per-step rule
  in closed form; a step that names a next committee carries a payload and a
  nonzero next epoch.
- `accepted_committee_quorum_range`: every accepted committee size has a
  threshold between 1 and 43 that its own members can meet.
- `spreadOk_iff`, `spreadOk_redeem_le_issue`: the spread guardrail accepts
  exactly `10000 ≤ issue ≤ 10500` and `9500 ≤ redeem ≤ 10000`.

Helper lemmas: `quorumThreshold_of_pos`, `countTrue_le_length`,
`countTrue_add_le_length_add_both`, `countTrue_le_excluding_add`,
`allStepsOk_forall`, `stepCommitteeEntries_le`.
