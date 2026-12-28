# Bridge finality: hand-written Lean 4 models

This package holds hand-written Lean 4 models of Post Fiat bridge logic, and
theorems about those models. It is **not** a verification of the Rust or Solidity
code.

- Parts A–C (`VerifierV2.lean`, `ExportRefund.lean`, `SolanaBridge.lean`) were
  originally written from `cade001b`. The verifier examples there are historical.
- Part D (`OptionDSolanaAndGenesis.lean`) was written by hand from the post-Option D
  hardening sources (`#571`, `#586`, `#608`) at commit `2d80c1a98`.
- Wave A models and the differential oracle use the bridge sources at
  `117110071`. The manifest also pins the Rust trace producers and both specs.
- A green CI run means: the models build with no warnings; every declaration in
  every module was re-checked by the Lean 4.20.0 kernel through lean4checker
  `v4.20.0` (commit `aeaca0f1`), replaying the compiled `.olean` files; every
  theorem and non-codegen declaration depends only on Lean's three standard
  axioms (`propext`, `Classical.choice`, `Quot.sound`); and every theorem
  statement and transitively referenced package-local definition matches its
  SHA-256 fingerprint in `lean-check.toml`. The Lean toolchain's own library
  (`Init`) is trusted, not replayed.

Run the checks with `scripts/check-lean-formal-proofs` from the repository root.

## Differential oracle

Run `cargo test -p postfiat-execution --test lean_bridge_finality_conformance -- --nocapture`.
The integration test runs two private Rust fixture producers under `cfg(test)`,
exercises the public Arc and bridge ledger APIs, builds `bridge_finality_check`
and sends it a trace via `--trace FILE`. Each row compares the modeled
pre-state, action, outcome and post-state. Lean computes its own next state.
Eight deliberate mismatches must fail at their exact rows.

The projection uses fixed IDs for hashes and keys. It includes Solana receipts,
exclusions, balances and NAV cap, retained Beacon headers, the complete Arc
rotation table and pinned ordinary headers, and packet status and supply totals.
Arc cases cover skipped heights, conflicting hashes and the 256-block age limit. Rust verifies real PoPs
and trie proofs. The fixtures supply positive SP1 verification outcomes.
Arc settlement accounting is a separate model beyond the traced finality API.

## What is modelled

| File | Written from |
| --- | --- |
| `BridgeFinality/GovernedIngress.lean` | Solana anchor admission, gross limits, expiry and refund gates |
| `BridgeFinality/ExternalFinality.lean` | Arc era retention, proof admission and single-use accounting, Beacon updates and native MPT read gates |
| `BridgeFinality/Conformance.lean` | Rust differential scenarios and exact trace comparison |
| `BridgeFinality/CheckpointAuthority.lean` | Current `PFTLReceiptFinalityVerifierV2.sol` ancestry, checkpoint recording and replay checks at `db159c4e1` |
| `BridgeFinality/VerifierV2.lean` | `crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol` (`constructor`, `verifyAndAccept`, `advanceCheckpoint`, `_requireAncestry`, `_advanceTipIfStrictlyGreater`, `_requireReceiptBindings`); `PFTLReceiptFinalityVerifierV1.sol` (`verifyAndAccept`, `_recordCheckpoint`) for one example (commit `cade001b`) |
| `BridgeFinality/ExportRefund.lean` | `crates/bridge/src/lib.rs`; `crates/execution/src/nav_vault_asset_execution.rs` (`apply_pftl_uniswap_export_debit`, `_destination_consume`, `_refund_source`, `_return_import`); `crates/execution/src/pftl_uniswap_ethereum_verification.rs` (`verify_destination_consume`, `verify_source_refund`, `verify_return_import`); `crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol` (`consumeMintOnly`, `cancelExpiredPacket`, `burnForPftlReturn`) (commit `cade001b`) |
| `BridgeFinality/SolanaBridge.lean` | `crates/types/src/solana_bridge.rs` (`SolanaLightClient::validate`, `slot_epoch`, `client_at`, `apply_verified_handoff`, `successor_from`); `crates/execution/src/solana_bridge.rs` (`apply_proof`, `credit_verified`) (commit `cade001b`) |
| `BridgeFinality/OptionDSolanaAndGenesis.lean` | `#586`: `crates/pfusdc_proofs/src/lib.rs` (`authenticated_compact_vote_activation_height`), `crates/pftl_uniswap_proofs/src/lib.rs`, `crates/types/src/external_lane_egress_types.rs` (`Genesis::validated_hash`); `#608`: `crates/pfusdc_proofs/src/lib.rs` (`COMMITTEE_TRANSITION_PAYLOAD_KEYS`, `verify_committee_transition`); `#571`: `crates/types/src/root_accounts/address.rs` (`RootAddress::is_canonical`), `crates/types/src/solana_bridge.rs` (`SolanaDepositPublicValues::decode`), `crates/execution/src/solana_bridge.rs` (`credit_verified`), `crates/execution/src/issued_asset_ledger_helpers.rs` (`credit_bridge_hold`), `crates/execution/src/nft_escrow_asset_execution.rs` (`BridgeHoldClaim`, `BridgeHoldReturn`), `programs/pfusdc-sol-ingress/src/lib.rs`, `solana/pfusdc-vault/src/lib.rs` (commit `2d80c1a98`) |

**Not covered at all:** the live B24 contracts under `ops/b24-replacement/contracts`.
They are a different contract set.

## Assumptions built into the theorems

- **The SP1 guests are sound.** `ProofSound` (Part A) and `HandoffProofSound`
  (Part C) are hypotheses, not results. The package does not check any guest.
- **Genesis hash collision resistance** (Part D). `HashCollisionResistant hashGenesis`
  is an explicit cryptographic hypothesis on `Genesis::validated_hash`.
- **Ethereum event proofs are correct and final** (Part B). On BFT_CHECKPOINT
  routes L1 reads the Ethereum-side flags (`ethMinted`, `ethCancelled`,
  `ethReturnBurned`) directly. The checkpoint and receipt-proof code is not
  modelled. `allowUnverifiedReplay` denotes the effective bypass. It must be
  false on hardened BFT routes even when the legacy replay option is set.
- Hashes and addresses are natural numbers. Heights and amounts are unbounded
  `Nat`, not `uint64` / `uint256` / `u64`.

## Checks in the code that the models leave out

**Historical V2 verifier contract**
- `block.chainid` checks (constructor and per receipt).
- `controller.code.length != 0`.
- `wrappedToken.codehash == wrappedTokenRuntimeCodeHash` (constructor and per receipt).
- Ten of the eleven non-zero checks in the second block of `_requireReceiptBindings`
  (`routeConfigDigestCommitment`, `multiplierPolicyCommitment`,
  `committeeTransitionCommitment`, `finalizedBlockCommitment`,
  `finalizedStateRootCommitment`, `pricingNavEpoch`,
  `pricingReservePacketHashCommitment`, `sourceWalletCommitment`,
  `sourceReceiptRootCommitment`, `sourceReceiptHashCommitment`). Only
  `committeeRootCommitment` is modelled. The fields themselves are absent.
- `_requireBounds` (proof and public-value size limits) and the `sp1Verifier`
  non-zero check.
- The canonical ABI encoding check (`NonCanonicalPublicValues`).
- The SP1 verification call. `proofOk` is an arbitrary predicate.

**Primary market contract**
- `mintPaused`.
- The separate `consumedSourcePacket` and `consumedSourceReceipt` replay keys.
  The model has one per-packet key.
- The packet notional cap, byte-format checks and return nonces.
- `isReceiptAccepted` is reduced to "the L1 packet exists".

**L1 Rust (Part B)**
- Operator authorization on CONTROLLED routes. The model has no operator.

**Solana (Part C)**
- Route activation and expiry heights, route supersession, the profile-hash check,
  proof-kind and key selection, proof size bounds.
- The real epoch schedule (`EpochSchedule::custom` with warmup and a minimum
  power-of-two `slots_per_epoch`). The model uses `slot / slotsPerEpoch`.
- Journal byte formats (`PFSOLHP1` / `PFSOLHP2`, the warmup byte, deposit journal
  decoding) and the rule that `PFSOLHP1` is only accepted before the release key.
- The recomputed `solana_deposit_route_binding`.
- Supply and cap come from model fields, not `bridge_supply_after_claim` and
  `nav.circulating_supply`.
- Asset gate, trustline and hold settlement, secondary routes.
- The live-path history insert uses a `historyEnabled` flag; Rust tests
  `!epoch_history.is_empty()`.

**Option D Solana, `#586` genesis binding, and `#608` governance exclusivity (Part D)**
- JSON serialization/deserialization (`serde_json`) is abstracted: raw key presence
  is modeled directly via `rawSignedPayloadKeys`.
- Asset-gate eligibility checks (`Allow`, `RouteToHold`, `AllowReturnOnly`) and
  credit-count overflow (`u64::checked_add`) are abstracted as step constructors
  over unbounded `Nat`.
- Full Solana account lattice hashing and SP1 proof verification in
  `programs/pfusdc-sol-ingress/src/lib.rs` are not modeled.

## Known limits of specific theorems

- `solana_batch_fails_atomically_when_supply_exceeds_cap` is "atomic" only because
  the model is a pure function. The scratch-ledger rollback in
  `crates/execution/src/solana_bridge.rs` is not modelled.
- `depositProofOk` is never constrained. The cap theorems bound growth by the
  amount the batch claims, not by a proven deposit.
- `ValidAncestrySegment` does not tie the committee to the checkpoint height, so a
  stale-committee attack cannot be expressed in Part A.
- `acceptedReceipts` in `VerifierV2State` is a model-only ghost log. The contract
  has no such log. (A model-only receipt counter and its theorem were removed.)
- `l1_supply_conservation` is an L1 bookkeeping identity. It does not mention
  `ethTotalMinted` and does not rule out a double spend by itself.
- With no arguments, `bridge_finality_check` runs the original Lean examples.

## The theorems, by weight

The manifest pins 125 theorems. The 19 Wave A results are mapped in [bridge core §6.3](../../../docs/specs/bridge-core-v1.md#63-lean-4-proof-coverage-and-source-drift) and [Solana ingress §11](../../../docs/specs/pfusdc-solana-alpenglow-ingress-spec.md#11-formal-verification-boundary-and-regression-evidence). Eight cover changes through `db159c4e1`.

- `CheckpointAuthority.commit_spec` and the two replay lemmas cover committed calls after proof, packet and controller checks. They assume successful external verification.
- `verified_refund_is_final_step` relates hardened, verified refunds to the accounting model. It checks finality, receipt height, event version and upgraded event fields. Authenticated history, event commitments and weighted signature verification are external.
- The four bounded-history lemmas cover the 16-epoch lag, inclusive boundary, stale deposits and preservation of client authentication after pruning and handoff. Retaining the anchor does not authorize stale deposits.

The original 98 theorems are grouped below.

**Results over every reachable state, trace, or input domain (29).** These carry the real content,
under the assumptions above.
- Part A: `v2_inductive_committee_ancestry_soundness`, `v2_pinned_tip_is_canonical`
  (both assume `ProofSound`); `v2_tip_height_monotone`; `v2_no_receipt_replay`,
  `v2_no_nullifier_replay`; `v2_canonical_height_immutable_under_height_uniqueness`
  (assumes `ProofSound` and `CheckpointHeightUnique`).
- Part B: `l1_destination_consumed_absorbing`, `l1_source_refunded_absorbing`,
  `l1_export_refund_mutual_exclusion`, `eth_mint_cancel_mutual_exclusion`,
  `l1_supply_conservation` (L1 only), `bft_route_no_refund_and_eth_mint`,
  `bft_route_refund_blocks_future_eth_mint`, and
  **`bft_route_cross_chain_supply_bound`**: on a BFT_CHECKPOINT route with
  `allowUnverifiedReplay = false`, every reachable state satisfies
  `pftlSpendableSupply + ethTotalMinted ≤ initialPftlSupply + ethTotalBurned`.
  L1 spendable supply plus the wrapped supply still outstanding on Ethereum never
  exceeds the initial supply.
- Part C: `solana_no_duplicate_deposit_credit`,
  `solana_epoch_authenticated_validator_binding` (assumes `HandoffProofSound`),
  `solana_batch_cap_bound` (one call, by induction over the batch).
- Part D:
  - `#586`: `genesis_hash_binding_unique`, `activation_height_determined_by_genesis`,
    `forged_activation_height_rejected`, `certificate_format_determined_by_committed_genesis`
    (all under `HashCollisionResistant hashGenesis`).
  - `#608`: `validator_update_rejects_extra_payload_fields`,
    `only_single_registry_update_accepted`.
  - `#571`: `pfsolrc2_recipient_roundtrip`,
    `pfsolrc2_rejects_legacy_recipient_on_option_d_route`,
    `legacy_route_rejects_option_d_journal`,
    `bridge_hold_conservation` (over every reachable trace of deposits, claims,
    and returns/burns), `bridge_hold_release_preserves_total`,
    `bridge_hold_overclaim_rejected`.

**One-step restatements of a guard (8).** Each follows from unfolding one function:
`v2_rejects_unauthenticated_committee`, `v2_non_advancing_does_not_record_checkpoint`,
`v2_advanceCheckpoint_strictly_increases_tip`, `solana_single_receipt_cap_bound`,
`solana_batch_fails_atomically_when_supply_exceeds_cap`,
`authenticated_genesis_binds_fields`, `pfsolrc2_receipt_layout_disjoint_from_pfsolrc1`,
`legacy_recipient_not_canonical_option_d`.

**Worked examples (4).** One concrete trace each:
- `v1_p0_01_forge_checkpoint_and_accept_unauthenticated_committee`: the V1 P0-01
  defect in the V1 model.
- `v2_canonical_height_overwrite_without_height_uniqueness`: hardening note A.
- `v2_verifyAndAccept_can_advance_from_non_tip_prior`: hardening note B.
- `controlled_route_model_without_eth_check_breaks_supply_bound`: with the Ethereum
  proof check off, refund plus mint gives `100 + 10 > 100`. This only shows the
  supply bound depends on that check. The real CONTROLLED route is rehearsal-only
  and operator-attested, and the model has no operator, so the example says nothing
  about it.

**Lemmas (57).** The rest: elimination lemmas, hex round-trip lemmas, hold list
aggregation/pruning lemmas, invariant init/step/reachable, and list sums.

## Historical V2 counterexamples

The original model permits a height overwrite (#372) and a new child of a retired
tip (#373). In the current model, `commit_spec` proves that recorded heights and
authorities are immutable. A new checkpoint must extend the tip. Distinct receipts
may share an existing checkpoint with matching height and authority.

## The checker

`scripts/check-lean-formal-proofs` finds every `formal/lean/*/lakefile.toml`. It
fails if any `.lean` file or lakefile under `formal/lean` is outside a found package
(a package nested deeper, loose files, a nested lakefile), except the excluded PFSH02
root package. For each package it:

1. requires `lakefile.toml` (not `lakefile.lean`, which is executable code), with no
   `[[require]]` dependency and no options except strict ones such as
   `warningAsError`;
2. checks the installed Lean against the package's `lean-toolchain`;
3. rejects, outside comments and strings: `sorry`, `admit`, `axiom`,
   `native_decide`, `unsafe`, `implemented_by`, `extern`, `skipKernelTC`,
   `debug.*` options, `elab`, `macro`, `syntax`, `run_cmd`, `#eval`,
   `initialize`, `addDecl`, and any import from outside the package except
   `Init` (so no `import Lean`). A reviewed `[[allow]]` entry in
   `lean-check.toml` (file, token or `import:<Module>`, reason) can permit one
   token in one file;
4. runs `lake build --wfail`, including modules the root does not import;
5. audits the axioms of every declaration in the package (refusing non-standard
   axioms on theorems and non-codegen declarations alike), and rejects any
   declaration that has no source position unless it was generated from one that
   has;
6. replays every module through the kernel with lean4checker `v4.20.0` (commit
   `aeaca0f19e8ff3ab8e0c98a52985cba7dcfb2234`, tarball sha256 in
   `formal/lean/lean4checker.sha256`). This is the gate the guarantee rests on: step
   5 reads the environment, and metaprogramming can put a declaration in the
   environment that the kernel never checked;
7. hashes every user-declared theorem's canonical kernel type (`[theorems]`) and
   the full transitive closure of package-local definitions, structures,
   inductives, constructors, recursors, and helpers those types reference
   (`[definitions]`), requiring an exact match with `lean-check.toml`;
8. runs each executable listed in `lean-check.toml`.

To run it locally, set `LEAN4CHECKER` to a lean4checker binary built from that commit.

`scripts/check-lean-formal-proofs --self-test` runs 46 cases on temporary copies.
The baseline copies, a copy with an allow-listed `macro`, and a proof-body
refactor with alpha-renamed theorem binders must pass. Each of these must be
rejected, by the gate named:

- zero packages;
- `sorry` (source scan; with the scan off, `--wfail`; with both off, the axiom audit);
- `admit`, `unsafe`, `implemented_by`, `@[extern]`, `set_option debug.skipKernelTC`,
  `macro`, `#eval`, `import Lean` (source scan);
- a custom `axiom` (source scan; with the scan off, the axiom audit);
- `native_decide` in a theorem or `def` with the scan off (axiom audit);
- the reviewer's bypass: an `elab` command that calls `addDecl` for `bad : False`
  with proof `True.intro` under `debug.skipKernelTC`, with names built from split
  strings, then `theorem everything_false : False := bad` listed in the manifest
  (source scan; with the scan off, the audit's source-position rule; with the scan,
  audit and manifest off, the lean4checker kernel replay);
- a local path dependency that carries an axiom (lakefile policy; with that off, the
  import scan; with both off, the axiom audit);
- `lakefile.lean`; `leanOptions` with `debug.skipKernelTC`; `moreLeanArgs`
  (lakefile policy);
- a `sorry` in a module the root does not import, with the scan off (`--wfail`);
- a package nested one level deeper, a loose `.lean` file, and a nested lakefile
  inside a package (layout);
- a false theorem (build); a weakened theorem conclusion (`: True := trivial`),
  an added vacuous hypothesis (`(_h : False)`), a mutation after a `U+2028`
  line separator inside a theorem type, a mutated directly-referenced `def`, a
  mutated referenced `structure` field, and a mutated two-hop transitive `def`
  (manifest fingerprints); an unlisted theorem, a duplicated manifest key, a
  listed name missing from the package, a missing manifest (manifest); a
  toolchain pin mismatch (toolchain); a failing listed executable
  (executables).

The PFSH02 Mathlib package at `formal/lean` itself is excluded by name and printed as
`NOT CHECKED` on every run. It needs a Mathlib download and build. See
`formal/lean/README.md`.
