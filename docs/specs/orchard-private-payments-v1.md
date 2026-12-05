# Orchard Private Payments Specification v1

**Status:** Describes the code as it is. It is not a design target. Where the code does not enforce something, this document says so.
**Version scope:** `postfiatl1v2` `public/main` commit `d5aaa8317` (including PR [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) at `3ce49ad0a`, PR [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) at `e1bdf889e`, and PR [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) client hardening at `d5aaa8317`). Every function, test, constant and error code named here was read at `d5aaa8317`. Last changes to the core consensus files on `public/main`: `crates/privacy_orchard` at `e1bdf889e`, `crates/privacy` at `11839c14f`, `crates/node/src/orchard_state_application.rs`, `crates/node/src/orchard_policy_actions.rs`, `crates/node/src/execution_actions.rs` and `crates/types/src/shielded_bridge_governance.rs` at `e1bdf889e`; client hardening files summarized in Section 9.1 at `d5aaa8317`. The Lean package `formal/lean/debug-shielded-pool` is at `ab3c88c2d` on `superstructure/manifests`.
**Component:** `orchard` (`superstructure/orchard/component.toml`)
**Code:** `crates/privacy_orchard` (circuits, note format, verifiers), `crates/privacy` (debug pool), and the chain side in `crates/node/src/orchard_state_application.rs`, `crates/node/src/orchard_policy_actions.rs`, `crates/node/src/execution_actions.rs`, `crates/types/src/shielded_bridge_governance.rs`.
**Lean model:** `formal/lean/debug-shielded-pool` (Lean 4.20.0, 13 pinned theorem statements). It models the debug test pool only. **No rule of the Orchard or Asset-Orchard pool has a Lean proof.**
**Live status:** On 3 December 2026 on `postfiat-wan-devnet-2`, `orchard_ingress_binding_v1` (#482) took effect at block 2263 and `asset_orchard_sound_circuits_v1` (#497) took effect at block 2264 (recorded in `docs/handoffs/2026-12-04___claude__orchard_fixes_in_force_on_the_live_chain_and_validators_on_train_a_r10.md`). `docs/status/network-status.md` records that public submission of shielded actions to the Orchard pool was off on every validator of `postfiat-wan-devnet-2` at the 23 November 2026 handoff.
**Replaces:** `docs/specs/asset-orchard-swap-circuit-design-v2.md` as the spec of this component. Section 12 lists where that document and the code disagree.

## 1. What this component does

The component holds value in notes. A note is a hidden record of one asset and one amount, owned by whoever holds its keys. The chain stores a commitment to each note in a Merkle tree and a nullifier for each spent note. It never stores a complete wallet note (which carries `spend_auth_signing_key` and `rseed`), though bound ingress v2 publishes the five-field `commitment_opening`, historical ingress v1 published the full note opening (`AssetOrchardIngressNote`), and disclosed egress publishes the opening together with `nk`, `rivk`, `ak`, `alpha`, `rk` and the spend signature (Section 7).

Three pools live in this code:

| Pool | What it is | Reachable in the code |
| --- | --- | --- |
| **Asset-Orchard** (`asset-orchard-v1`) | Notes that carry an asset tag and a value. Two Halo2 circuits written in this repository: a two-note swap and a one-note spend. | Yes. This is the pool this spec is about. Whether a network accepts public submissions is a separate question: see Live status above. |
| **Value-only Orchard** | Bundles of the upstream `orchard` crate, version 0.14.0, verified with its own circuit. Notes carry a value and no asset. | Yes, through the batch executor (`orchard_action_v1`, `orchard_deposit_v1`, `orchard_withdraw_v1`). Summarized in Section 8. |
| **Debug pool** (`crates/privacy`) | Cleartext notes with a mock proof system. No privacy. | Mint and spend: archive replay only. Never on `postfiat-wan-devnet-2`. Section 9. |

One chain state has one Orchard pool record (`ShieldedState.orchard`). Its pool id is set by the first accepted action. A later action that names another pool id is refused with `pool_id_mismatch`.

In the Asset-Orchard pool the batch executor runs five kinds of action. The public submission path (`private_action_submit`) admits only the first three:

1. **Ingress.** Burn a public issued asset and add one note commitment.
2. **Swap.** Spend two notes and create two notes that carry the same two (asset, value) pairs, at a public price ratio.
3. **Private egress.** Spend one note and credit its asset and amount to a public account, without showing the note.
4. **Private primary issue or redeem.** Spend one note against a NAVCoin primary market and receive one new note.
5. **Disclosed egress.** Like private egress, but the note opening (`AssetOrchardIngressNote`), `nk`, `rivk`, `ak`, `alpha`, `rk` and spend signature are shown (without `spend_auth_signing_key`, `rseed` or wallet note seed).

There is no general private transfer. The swap is the only action that spends hidden notes and creates hidden notes of the same value, and it always moves two notes. A note cannot be split or merged, and no action gives change.

### 1.1 Limits of the guarantees, stated first

1. **No Lean proof covers this pool.** The circuits, the pool accounting, the nullifier set and the value balance rest on Rust tests and on the soundness of Halo2, Sinsemilla, Poseidon and RedPallas. The Lean package covers a different, cleartext pool (Section 11).
2. **No external cryptographic audit of the two circuits is recorded in this repository.** The old spec made external review a condition of public-network use. Internal soundness review found and fixed two under-constrained circuit gates (`q_range` and `q_accumulate`) and added Pallas 255-bit canonicity (`q_pallas_canonical`) in PR [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497), verified by independent code review and release-mode real-proof tests, and no third-party external audit is recorded in this repository.
3. **Ingress commitment binding (G1, closed from activation height).** PR [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) merged and took effect on `postfiat-wan-devnet-2` at block 2263 (`orchard_ingress_binding_v1_activation_height`). While the activation height is unset, supplying `commitment_opening` is refused (`asset_orchard_ingress_v2_commitment_opening_not_active`). Once scheduled and before activation, any attached `commitment_opening` is verified on chain. From the activation height onward, every `AssetOrchardIngressV2` must carry the five-field `commitment_opening` (`g_d`, `pk_d`, `rho`, `psi`, `rcm`) and consensus recomputes the Sinsemilla note commitment against the burned `asset_id` and `amount`, refusing missing, invalid or mismatching openings (`asset_orchard_ingress_v2_missing_commitment_opening`, `asset_orchard_ingress_v2_invalid_commitment_opening`, `asset_orchard_ingress_v2_commitment_mismatch`). Earlier blocks without `commitment_opening` replay under their historical rules. A matching accepted disclosed egress (`asset_orchard_egress_v1`, R23) can publicly establish that individual note's opening and its `(asset_id, amount)` on chain (without settling other notes); auditing other unopened pre-activation deposits still requires wallet note seeds or saved wallet note files. Publishing `commitment_opening` opens the deposit commitment on chain; it does not publish a complete wallet note (`nk`, `rivk`, `spend_auth_signing_key`, `rseed` and `diversifier` remain hidden; Section 7). On `postfiat-wan-devnet-2` at block 2,259 the pool held 20 pfUSDC, 1.100080 a651 and 210 atoms of PNOK.
4. **A swap built by the reference builder links its inputs and output order (G2, high).** The action carries `accounting_inputs`, and `build_asset_orchard_swap_action` fills them in input order with `[input_0.output_commitment, input_1.output_commitment]` (base, then quote) while always building output 0 with input 1's `(asset, value)` and output 1 with input 0's `(asset, value)` (`asset_orchard.rs:2261–2277`, `asset_orchard_action_builders.rs:2027–2046`). An observer who knows the base input's public entry amount (or both spent notes' public entry amounts) can link each reference-builder swap to the notes it consumed and determine both swap amounts (`value_1 = floor(value_0 · numerator / denominator)`) and which output carries which asset and value. Knowing only the quote input's public entry amount links the quote input and output 0's amount, but need not uniquely determine the integer base amount under floor rounding (when `numerator < denominator`, multiple consecutive base values floor to the same quote) unless the observer also knows the base note's entry amount. The chain does not check that `accounting_inputs` correspond to the spent notes, though the host validates their 32-byte hex encoding, within-set uniqueness, affine value-commitment points, and sum conservation (R18, G3).
5. **A swap publishes its asset pair and its price.** The two asset tags, the ratio, the pricing mode, the band, the NAV epoch and the reserve packet hash are public. The proof itself hides the amounts, owners, and output-to-input order; for reference-builder swaps, public-entry linkability (limit 4) can still expose amounts and output order.
6. **A third-party note builder can spend every note it builds (G12, high).** The only note builder in this crate derives a note's spend signing key, `nk`, `rivk` and `rseed` from one 32-byte seed, and `encrypt_asset_orchard_wallet_note` puts the complete `AssetOrchardWalletNote` (including `spend_auth_signing_key`) inside the ciphertext (`asset_orchard.rs:566–578,657–685,764–781`). A recipient who builds their own note keeps sole control of its seed, and a recipient given a saved `AssetOrchardWalletNote` file over a trusted channel does not need to decrypt on-chain ciphertext; however, whenever another party builds a note for a recipient, that builder retains spending material and on-chain ciphertext recovery requires sharing the note seed with the builder. `build_asset_orchard_swap_action` also takes both input notes with their spend keys (`asset_orchard_action_builders.rs:1974–2005`). This crate has no path where a third party builds a note to a recipient-only address, and no protocol in which two parties prove one swap without sharing keys. The circuits themselves accept any `g_d` and `pk_d`; the limit is in the builder and the decryptor.
7. **Amounts are hidden only among public amounts (assuming authentic inputs).** Every note is created by an ingress or a primary action, whose amount is public, or by a swap, whose outputs preserve the values of the notes actually spent. The cutover at blocks 2263–2264 did not re-open commitments already in the tree (`orchard_state_application.rs:1038–1105`), so a post-cutover note's value equals an earlier public entry amount only when its provenance is post-cutover or its historical pre-cutover inputs were authentic.
8. **A note made by a private primary action shows its nullifier when it is made (G13, medium).** The proof that the new note has the right asset and amount is a proof of the one-note circuit, whose public rows include the note's nullifier. When that note is later spent (in a swap, private egress, or another primary action), the same nullifier appears, linking the spend back to the creating primary action, whose `subscriber` and `ethereum_recipient` fields (reused as `owner` and `settlement_recipient` on redemption; `asset_orchard_action_builders.rs:1590–1627`) are public.
9. **The chain never decrypts a ciphertext.** A malformed or undecryptable ciphertext prevents ciphertext-based recovery from chain data; a legitimate holder who already has the saved wallet note (or its opening and spend keys) can still spend it. It does not create value.
10. **Every past tree root stays valid as an anchor.** `root_history` is never pruned (G15).

### 1.2 Out of scope

- The post-quantum shielded pool (`PFT-PQ-SHIELDED-POOL-V1`, action `pq_payment_v1`). It shares the batch executor, the enclosing `ShieldedState` record (`pq_pool_v1` beside `orchard`, `crates/types/src/shielded_bridge_governance.rs:319–332`), and the public private-action admission surface: intent-ID and deduplication-hash computation, action decoding and pool dispatch, submission validation, and durable admission/receipt machinery (`crates/node/src/private_action_admission.rs:189–215,226–250,777–847,1028–1045`). Its proof system, note state and accounting are separate and out of scope here.
- NAVCoin primary market arithmetic, route state and reserve accounting. See `docs/specs/navcoin-vault-v1.md`. This spec covers only the note side of a private primary action.
- FX fix packets and reservations, beyond the checks a negotiated swap makes.
- The egress disclosure schema: `docs/specs/asset-orchard-private-egress-disclosure-schema-v1.md`.
- The full wallet-proxy, admission-journal and RPC specification: `docs/specs/user-proven-shielded-actions-spec-20261029.md`. Section 9.1 summarizes the current `#519` client source behavior across activation heights.
- Wallet key storage and zeroization: `docs/orchard-secret-zeroization-followups.md`.
- Fees inside the shielded circuits. The proof `fee` field of every Asset-Orchard swap, private egress and private primary action must be `0`. The transparent `burn_transaction` inside `asset_orchard_ingress_v2` remains subject to normal asset-transaction minimum and state-expansion fees (`crates/execution/src/entrypoints.rs:1152–1167`, `crates/node/src/orchard_state_application.rs:1537–1542`).

## 2. Rules

Symbols. `Fp` is the Pallas base field. `PoseidonHash2(name, fields)` absorbs `[ConstField(name), len(fields)] ‖ fields` into a width-3, rate-2 `P128Pow5T3` sponge whose capacity element starts at 0 and whose last block is padded with a single 0 when the input count is odd, and returns the two rate elements; `PoseidonHash1` is the first. `ConstField(name) = HashToPallasBase("postfiat.asset_orchard.const.v1", name)`. An asset tag is a pair of 128-bit limbs `(lo, hi)`.

| # | Rule | Enforced by |
| --- | --- | --- |
| R1 | **Asset tag.** `digest = SHA3-384("postfiat.asset_orchard.asset_tag.v1" ‖ u32le(len) ‖ asset_id)`; `lo`, `hi` are bytes 0..16 and 16..32, little-endian. The tag `(0, 0)` is refused with `zero_asset_tag`. | host |
| R2 | **Pool domain.** `pool_domain = HashToPallasBase("postfiat.asset_orchard.pool_domain.v1", len‖chain_id ‖ genesis_hash[32] ‖ u32le(protocol_version) ‖ len‖pool_id ‖ u16le(note_version))`. An action whose `pool_domain` differs from the node's own value is refused with `asset_orchard_pool_domain_mismatch` (swap) or the egress or primary variant of that code. | host |
| R3 | **Note commitment.** `cmx` is the x-coordinate of `SinsemillaCommit["postfiat.asset_orchard.note_commit.v1"](message, rcm)`. The message is 1597 bits: `pool_domain` (255), `tag.lo` (128), `tag.hi` (128), `g_d` (256), `pk_d` (256), `value` (64), `rho` (255), `psi` (255). The host refuses a zero value (`zero_note_value`), an identity point and a zero `rcm` (`zero_rcm`). From `asset_orchard_sound_circuits_v1_activation_height` (`v5`/`v3` circuits), the message-piece accumulator (`q_accumulate`) chains across consecutive rows (`Rotation::cur()` to `Rotation::next()`) from `acc_0 = 0`, bit-range decompositions (`q_range`) chain across consecutive rows from `acc_0 = 0` to `acc_n = target`, and 255-bit decompositions enforce Pallas field canonicity (`q_pallas_canonical`). | host and both circuits |
| R4 | **Nullifier.** `nf = PoseidonHash1("postfiat.asset_orchard.nullifier.v1", [ConstField("asset_orchard_note_version_1"), pool_domain, nk, rho, psi, cmx])`. | host and both circuits |
| R5 | **Membership.** Each spent note's `cmx` has a depth-32 Merkle path to the public `anchor`. | both circuits |
| R6 | **Spend authority.** For each spent note: `rk = ak + [alpha]·SpendAuthG` equals the public key; `pk_d = [CommitIvk(ak, nk, rivk)]·g_d`; the `nk` here is the `nk` of R4. | both circuits |
| R7 | **Swap conservation.** The two output triples `(tag.lo, tag.hi, value)` equal the two input triples, in the same order or swapped. One private bit selects the order for all three fields. Every value is non-zero and below `2^64`. Every tag limb is below `2^128` and no tag is `(0, 0)`. In `v5` (from `asset_orchard_sound_circuits_v1_activation_height`), every range bound is enforced by the chained `q_range` accumulator. | swap circuit |
| R8 | **Swap price.** Input 0 carries the public base tag. Input 1 carries the public quote tag. `value_1 = floor(value_0 · numerator / denominator)`. A proof exists only when `value_0, value_1 ∈ [1, 2^64 − 1]` and the two rounding witnesses `r = value_0 · numerator − value_1 · denominator` and `denominator − r − 1` are both below `2^32` (enforced by the chained `q_range` accumulator in `v5`). For an otherwise valid `(value_0, value_1)` pair, both rounding bounds hold whenever `denominator ≤ 2^32`, never hold when `denominator > 2^33 − 1`, and depend on `r` in between; an arbitrary ratio and `value_0` need not yield a nonzero representable `value_1`. | swap circuit |
| R9 | **Output rho.** `rho_out[j] = PoseidonHash1("postfiat.asset_orchard.output_rho.v1", [pool_domain, anchor, nf_0, nf_1, rk_0.x, rk_0.y, rk_1.x, rk_1.y, j])`. | swap circuit |
| R10 | **Distinct fields and zero fee.** `nf_0 ≠ nf_1`, `cmx_out[0] ≠ cmx_out[1]`, and the fee instance is 0. The host refuses the same conditions with `duplicate_nullifier`, `duplicate_output_commitment`, `unsupported_asset_orchard_fee`. | swap circuit and host |
| R11 | **Action binding.** The circuit recomputes `H_action = PoseidonHash2("postfiat.asset_orchard.h_action.v1", 32 fields)` from the public instance and constrains it to instance rows 26 and 27. The host recomputes it and refuses a different `swap_binding_hash` with `asset_orchard_swap_binding_mismatch`. | swap circuit and host |
| R12 | **Spend signatures.** Each `rk` verifies a RedPallas signature over `H_sig = SHA3-256(preimage)`. The preimage covers the domain, the recorded circuit id, every public field, the raw ciphertext bytes, the accounting records and `swap_binding_hash`. Failure: `asset_orchard_spend_authorization_failed`. | host |
| R13 | **Pinned verifying key.** Controlled by `asset_orchard_sound_circuits_v1_activation_height` (`H`), execution mode (`archive_replay`) and action family (`verify.rs:836–955,1253–1297`). At and after `H` (live, catch-up and archive replay), swaps accept only `v5`, private egress accepts only `v3`, and private primary accepts only `v3` for both proofs. Below `H` (or while unset): ordinary execution accepts swap `v4`, private egress `v2`, and private primary `v2` (both proofs); archive replay additionally admits swap `v3` and private egress `v1`, while private primary still accepts `v2` only (no `v1` replay generation). Refusal stage depends on action family and ID: for swaps (`v4`/`v3`) and private egress (`v2`/`v1`), legacy IDs pass shape validation and fail at the VK-policy check (`asset_orchard_legacy_circuit_replay_only`, `asset_orchard_private_egress_legacy_circuit_replay_only`). For private primary, outer `v1` is never recognized by shape validation (`asset_orchard.rs:126–153,1812`) and fails shape validation with `unsupported_asset_orchard_private_primary_issue_circuit` before VK policy (wrapped by the executor's payload validator as `*_bad_payload`, `orchard_policy_actions.rs:3958–3961`, `execution_actions.rs:5065–5078,5122–5135`); mismatched outer/inner IDs at/after `H` also fail shape validation (`asset_orchard_private_primary_issue_output_circuit_mismatch`, wrapped as `*_bad_payload`), whereas matching outer/inner `v2` at/after `H` reaches VK policy (`asset_orchard_private_egress_legacy_circuit_replay_only`). Unrecognized or premature circuit IDs fail shape validation or VK policy (`unsupported_asset_orchard_circuit`, `unsupported_asset_orchard_private_egress_circuit`, `unsupported_asset_orchard_private_primary_issue_circuit`, `unsupported_asset_orchard_private_primary_issue_verifier`). In chain execution, private-egress and private-primary apply paths surface `asset_orchard_private_egress_legacy_circuit_replay_only` only when `sound_circuits_active` is true, wrapping other verifier failures as `asset_orchard_private_egress_bad_payload` or `asset_orchard_private_primary_issue_bad_proof` (`orchard_state_application.rs:1726–1736,2002–2009`); the two legacy verifier codes are not universal RPC or receipt results. Each verifying key is built and hash-checked against embedded pinned artifacts once when cached (`OnceLock`); before each proof check the verifier checks the cached key's **metadata** against the release pin (`metadata().validate_release_pin()`) without rehashing the full key artifact. | host and chain |
| R14 | **Price policy.** The public ratio must lie within the governed band of a consensus price under checked `u128` arithmetic (`asset_orchard_pricing_overflow` on overflow): `|n_c·d_p − n_p·d_c| · 10000 ≤ n_p·d_c · band_bps`. Epoch, reserve packet hash, band and both tags must equal the policy's. Codes in Section 4.3. | chain |
| R15 | **No double spend.** A nullifier already in the pool, or repeated inside an action, is refused with `duplicate_nullifier`. Nullifiers are only ever appended. | chain |
| R16 | **No repeated commitment.** An output commitment already in the pool is refused with `duplicate_output_commitment`. | chain |
| R17 | **Retained anchor.** The anchor must equal a root in `root_history`. On a pool with no history it must equal the current root, or the empty root when the pool has no outputs. Otherwise `unretained_orchard_anchor`. | chain |
| R18 | **Accounting records add up.** The host validates two input and two output records: 32-byte lowercase-hex commitment encodings, within-set commitment uniqueness (`duplicate_asset_orchard_accounting_commitment`), valid affine value-commitment points (`invalid_asset_orchard_accounting_value_commitment`), each output record naming its proof output commitment (`asset_orchard_accounting_output_commitment_mismatch`), and equality of input and output value-commitment sums (`asset_orchard_accounting_not_conserved`). Input commitment references are not checked for correspondence to the spent notes (G3). | host and chain |
| R19 | **Ingress.** A signed `asset_burn` of exactly `amount` of `asset_id` by its owner executes, and in the same step the commitment and ciphertext (`PFAOENC1`) are appended and the asset's `ingress_total` and `live_total` rise by `amount`. From `orchard_ingress_binding_v1_activation_height` (`#482`), the payload must include `commitment_opening` (`g_d`, `pk_d`, `rho`, `psi`, `rcm`); consensus checks canonical non-identity points (`g_d`, `pk_d`), canonical base fields (`rho`, `psi`), canonical nonzero scalar (`rcm`), and recomputes the Sinsemilla note commitment under `pool_domain`, `AssetTag(asset_id)` and `amount` (`asset_orchard_ingress_v2_missing_commitment_opening`, `asset_orchard_ingress_v2_invalid_commitment_opening`, `asset_orchard_ingress_v2_commitment_mismatch`). While the activation height is unset, supplying `commitment_opening` is refused (`asset_orchard_ingress_v2_commitment_opening_not_active`). Between ratification and activation (`height < H`), `commitment_opening` is optional and verified when supplied. Pre-activation deposits without an opening replay unchanged. | chain |
| R20 | **Per-asset balance.** The pool keeps `ingress_total`, `egress_total` and `live_total` for each asset. A credit (an ingress, or the note created by a primary action) raises `ingress_total` and `live_total`. A debit (an egress, or the note spent by a primary action) is refused with `asset_orchard_accounting_underflow` unless `live_total ≥ amount`; on success it raises `egress_total` and lowers `live_total`. A swap changes none of them. So for every asset, `live_total = ingress_total − egress_total ≥ 0`. | chain |
| R21 | **Private egress.** A one-note proof (`asset_orchard.private_egress.v3` from `asset_orchard_sound_circuits_v1_activation_height`, `v2` before; `v1` archive-replay-only below activation) shows R3 to R6 for a note whose tag and value are the public `asset_tag` and `amount`. The tag must equal the tag of the public `asset_id`. `exit_binding_hash` must equal the Poseidon hash of proof constants including the **recorded** `circuit_id`, chain domain (`chain_id`, `genesis_hash`, `protocol_version`, `pool_domain`), recipient, asset, amount, fee, policy and disclosure hash (`asset_orchard.rs:2967–2990`). Then R17, R15 and R20 apply and the public account is credited (with the governed R22 check running first in `execute_asset_orchard_private_egress_action`, Section 4.3). | one-note circuit, host, chain |
| R22 | **Governed egress policy.** A governance policy record for an asset applies from its effective height inclusive (`height ≥ effective_height`): an egress must name that record's `policy_id` and disclosure hash (`asset_orchard_egress_policy_mismatch`). At and after the registry's global activation height (`height ≥ activation_height`, inclusive), an egress of an asset with no effective record is refused (`asset_orchard_egress_policy_not_governed`). From `orchard_ingress_binding_v1_activation_height` (`#482`), disclosed egress (R23) also runs this check and is refused whenever an effective record or global activation applies (closing G14). | chain |
| R23 | **Disclosed egress.** The payload shows the note opening, `nk`, `rivk`, `ak` and `alpha`. From `orchard_ingress_binding_v1_activation_height`, R22 runs first. The node recomputes `cmx`, the nullifier, `pk_d` and `rk` and checks one signature. The commitment must be a typed pool output (`missing_output_commitment`). Then R15 and R20 apply. No Merkle proof is used. | host, chain |
| R24 | **Private primary action.** One proof of the one-note circuit (`v3` from `asset_orchard_sound_circuits_v1_activation_height`, `v2` before) spends the paying note at its public tag and amount. A second proof of the same circuit (same required version) shows that the new note's commitment opens to the public output tag and amount: its anchor must be the root of a tree that holds only that commitment. That second proof publishes the new note's nullifier (limit 8). R15, R16 and R17 apply to the spent note and the new commitment. R20 debits the paid asset and credits the received asset. The route transition of the primary market runs in the same step. | one-note circuit, host, chain |
| R25 | **Pause.** While governance has `orchard_pool_paused` set, every action of a shielded batch is refused with `orchard_pool_paused`. Only an atomic batch (`batch.atomic == true`) of `pq_payment_v1` actions is exempt (`execution_actions.rs:4241–4259`). | chain |
| R26 | **Replay-only kinds.** Cleartext `mint` and `spend` are refused live with `legacy_cleartext_shielded_action_disabled`. Ingress v1 is refused live with `asset_orchard_ingress_v1_privacy_disabled`. The transcript-only swap is refused always with `shielded_swap_proof_verifier_unimplemented`. | chain, host |
| R27 | **Debug pool: a note is spent once.** A spend or migration of a note whose nullifier exists is refused (`duplicate_nullifier`, `spent_note`). | `crates/privacy` |
| R28 | **Debug pool: value is conserved.** A mint adds one note of the minted value. A spend replaces one note by a recipient note and, if needed, a change note with the same total. | `crates/privacy` |

### 2.1 Rule-to-evidence table

Circuit tests are in `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs` and `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs`. Host tests are in the `tests` modules of `asset_orchard.rs`, `asset_orchard_sinsemilla.rs` and `verify.rs`. Chain unit tests are in `crates/node/src/tests/` (including `asset_orchard_ingress_binding_tests.rs` and `asset_orchard_sound_circuits_cutover_tests.rs`), except `six_validators_refuse_pricing_rule_and_stale_anchor_swaps`, which is in `crates/node/src/main_parts/tests/` and is compiled into the `postfiat-node` binary. The ingress accepted-path test is the integration test `crates/node/tests/private_actions_gateway.rs`. The Lean column is exact: "none" means no theorem exists.

**Tests marked † carry `#[ignore]`.** A plain `cargo test` skips them. This table marks 13 distinct `#[ignore]` tests (the `postfiat-privacy-orchard --lib` test binary alone lists 20 `#[ignore]` tests, plus the `postfiat-node` binary test). Of the marked tests in `postfiat-privacy-orchard`, `asset_note_commitment_gadget_matches_host_commitment` is a **gadget-level `MockProver` test** (`asset_orchard_sinsemilla.rs:1001–1016`, instantiating `AssetNoteCommitmentTestCircuit` with message pieces and a blinding only; it does not exercise Merkle membership or spend authority); `swap_circuit_*` and `private_egress_mock_prover_binds_note_to_public_exit_instance` are **full-circuit `MockProver` tests** exercising note commitments, Merkle paths and spend authority; and `swap_consensus_verifier_accepts_real_proof_and_rejects_forged_nonconservation`, `private_primary_issue_builder_proves_exact_output_and_verifies_both_proofs` and `private_primary_redeem_builder_proves_exact_output_and_verifies_both_proofs` generate and verify **native Halo2 proofs**. They run with `--release` and `-- --ignored`. No workflow under `.github/workflows` names them or runs this package with `--ignored` (G17). The default tests include the `conservation_core_*` and `pricing_binding_*` swap-circuit tests, the 15 soundness tests in module `soundness_review_tests` (`asset_orchard_soundness_review_tests.rs`), and the chain cutover and ingress-binding suites.

| Rule | Rust function | Rust test | Lean theorem |
| --- | --- | --- | --- |
| R1 | `AssetTag::derive`, `AssetTag::validate` | `asset_tag_uses_first_256_bits_and_rejects_noncanonical_text` | none |
| R2 | `pool_domain`, `validate_domain_binding` | `pool_domain_binds_chain_genesis_protocol_pool_and_note_version`, `asset_orchard_action_rejects_tampered_binding_and_wrong_domain` | none |
| R3 | `AssetNoteOpening::cmx`, `asset_note_message_bits`, `synthesize_note_commitment`, `q_accumulate`, `q_range`, `q_pallas_canonical` | `asset_note_commitment_binds_pool_asset_value_and_points`, `claim_b_message_piece_accumulator_rejects_forged_and_accepts_honest`, `claim_b_sinsemilla_note_commit_and_commit_ivk_reject_forged_and_accept_honest`, `pallas_255bit_canonicity_accepts_canonical_and_rejects_non_canonical_and_tampers`, `fee_rows_and_note_padding_are_constant_constrained_to_zero`, `asset_note_commitment_gadget_matches_host_commitment`†, `swap_circuit_recomputes_input_and_output_note_commitments`†, `swap_circuit_rejects_tampered_output_note_commitment`† | none |
| R4 | `asset_derive_nullifier`, `synthesize_asset_nullifier` | `asset_nullifier_and_output_rho_are_domain_separated`, `swap_circuit_rejects_tampered_input_nullifier`† | none |
| R5 | `synthesize_input_merkle_anchor` | `swap_circuit_rejects_wrong_merkle_anchor`†, `swap_circuit_rejects_wrong_merkle_path`† | none |
| R6 | `synthesize_input_spend_authority`, `synthesize_orchard_commit_ivk` | `swap_circuit_rejects_tampered_randomized_verification_key`†, `swap_circuit_rejects_wrong_spend_authority_relation`† | none |
| R7 | gates `asset-orchard private pair conservation`, `asset-orchard nonzero private values`, `asset-orchard nonzero private asset tags`, `asset-orchard bit range accumulator` | `conservation_core_accepts_pairwise_private_swap`, `conservation_core_rejects_forged_nonconserving_swap`, `conservation_core_rejects_split_private_swap_selectors`, `conservation_core_rejects_zero_value_witness`, `conservation_core_rejects_zero_asset_tag_witness`, `claim_a_range_check_rejects_out_of_range_and_accepts_honest_under_production_cs`, `claim_a_decomposition_and_packed_subpiece_reject_forged_and_accept_honest`, `gate_test_q_conservation_refuses_every_single_cell_tamper`, `gate_test_q_value_nonzero_refuses_every_single_cell_tamper`, `gate_test_q_asset_tag_nonzero_refuses_zero_tags_and_bad_inverses`, `swap_consensus_verifier_accepts_real_proof_and_rejects_forged_nonconservation`† | none |
| R8 | gate `asset-orchard private pricing claim binding`, `pricing_rounding_witness` | `pricing_binding_accepts_deterministic_floor_rounding`, `pricing_binding_rejects_forged_ratio_for_private_amounts`, `pricing_binding_rejects_non_floor_rounded_private_value`, `pricing_binding_rejects_private_asset_order_under_constraint`, `claim_a_pricing_binding_rejects_off_price_and_single_cell_tampers_and_accepts_honest` | none |
| R9 | `asset_output_rho`, `synthesize_asset_output_rho` | `asset_nullifier_and_output_rho_are_domain_separated`, `production_helpers_encoded_note_point_and_output_rho_reject_tampered_witnesses` | none |
| R10 | gate `asset-orchard distinct public state fields`; `AssetOrchardSwapAction::validate` | `conservation_core_rejects_duplicate_public_nullifiers_and_outputs`, `conservation_core_rejects_nonzero_fee_public_instance`, `gate_test_q_public_distinct_refuses_equal_values_and_single_cell_tampers`, `asset_orchard_action_rejects_duplicate_public_state_fields` | none |
| R11 | `synthesize_h_action_binding`, `h_action`, `swap_binding_hash` | `conservation_core_rejects_forged_action_context`, `h_action_and_swap_binding_hash_are_consistent` | none |
| R12 | `h_sig`, `verify_spend_authorizations` | `h_sig_binds_raw_ciphertext_and_binding_hash`, `asset_orchard_spend_authorizations_verify_and_bind_h_sig` | none |
| R13 | `validate_asset_orchard_swap_vk_policy`, `validate_release_pin`, `AssetOrchardSwapVerifyingKey::cached` | `legacy_vk_ids_are_archive_only_at_the_verifier_policy_boundary`, `swap_embedded_vk_artifact_loads_and_matches_release_pin`, `swap_vk_artifact_tamper_fails_closed`, `current_and_replay_vk_identities_are_distinct_and_exactly_pinned`, `asset_orchard_sound_circuits_activation_gates_swap_egress_and_primary_live_and_replay_identically`, `builders_batch_wrappers_and_real_proof_differential_switch_at_cutover_height`, `asset_orchard_sound_circuits_v1_governance_ratifies_strictly_future_and_one_way` | none |
| R14 | `validate_asset_orchard_pricing_policy`, `asset_orchard_swap_pricing_plan_with_enforcement` | `pricing_policy_is_provenance_neutral_and_fails_closed_on_band_epoch_packet`, `six_validators_refuse_pricing_rule_and_stale_anchor_swaps`†, `negotiated_asset_orchard_swap_consumes_exact_fx_fix_reservation_once` | none |
| R15 | `apply_verified_asset_orchard_swap_action_to_state`, `apply_asset_orchard_egress_action_to_state`, `apply_asset_orchard_private_egress_action_to_state` | disclosed egress: `asset_orchard_ingress_and_disclosed_egress_round_trip_issued_asset`. Value-only path: `orchard_action_gate_verifies_applies_and_rejects_duplicate_nullifiers`. Swap and private egress replay against state: no `#[test]` found. `conformance_shielded_batch`, a routine run from the node's command line and not by `cargo test`, replays a batch and expects `duplicate_nullifier` | none. The debug-pool theorems of R27 are about another pool |
| R16 | same apply functions | value-only path only: `orchard_action_gate_verifies_applies_and_rejects_duplicate_nullifiers` | none |
| R17 | `orchard_anchor_is_retained_for_apply` | `six_validators_refuse_pricing_rule_and_stale_anchor_swaps`†, `orchard_action_gate_verifies_applies_and_rejects_duplicate_nullifiers` | none |
| R18 | `validate_accounting_records`, `validate_asset_orchard_swap_accounting` | `asset_orchard_swap_accounting_rejects_per_asset_total_change_even_if_verified`, `asset_orchard_swap_accounting_accepts_conserving_verified_swap` | none |
| R19 | `validate_asset_orchard_ingress_v2_payload`, `validate_asset_orchard_ingress_v2_commitment_binding`, `apply_asset_orchard_ingress_action_to_state` | `crates/node/tests/private_actions_gateway.rs`, `asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before`, `orchard_ingress_binding_v1_governance_ratifies_strictly_future_and_one_way`, `orchard_ingress_binding_v1_rollout_decoupling_admission_window_replay_and_seed_freshness` | none |
| R20 | `credit_asset_orchard_balance`, `debit_asset_orchard_balance`, `apply_asset_orchard_private_primary_action_to_state` | `debit_asset_orchard_balance_enforces_per_asset_accounting_and_underflow` | none |
| R21 | `AssetOrchardPrivateEgressCircuit`, `verify_serialized_asset_orchard_private_egress_action_for_execution` | `private_egress_mock_prover_binds_note_to_public_exit_instance`†, `production_private_egress_full_witness_negative_mock_prover_cases`, `private_egress_embedded_vk_artifact_loads_and_matches_release_pin`, `private_egress_action_serialization_does_not_disclose_note_opening`, `asset_orchard_sound_circuits_activation_gates_swap_egress_and_primary_live_and_replay_identically` | none |
| R22 | `asset_orchard_egress_policy_refusal`, `asset_orchard_egress_policy_refusal_for_fields` | `asset_orchard_egress_policy_is_enforced_from_the_record_effective_height`, `asset_orchard_egress_without_a_record_is_refused_after_the_global_activation`, `asset_orchard_disclosed_egress_runs_governed_policy_check_after_activation` | none |
| R23 | `verify_asset_orchard_disclosed_egress` | `disclosed_egress_authorization_verifies_and_binds_recipient`, `asset_orchard_ingress_and_disclosed_egress_round_trip_issued_asset`, `asset_orchard_disclosed_egress_runs_governed_policy_check_after_activation` | none |
| R24 | `verify_serialized_asset_orchard_private_primary_issue_action_with_cutover` (shared by issue and redeem via `action.is_private_primary_redeem()`), `validate_asset_orchard_private_primary_redeem_payload_for_cutover` | `private_primary_issue_builder_proves_exact_output_and_verifies_both_proofs`†, `private_primary_redeem_builder_proves_exact_output_and_verifies_both_proofs`†, `private_primary_issue_requires_exact_output_value_asset_and_domain`, `asset_orchard_sound_circuits_activation_gates_swap_egress_and_primary_live_and_replay_identically` | none |
| R25 | `execute_shielded_batch_actions` | `governance_pause_rejects_all_shielded_actions_before_mutation` | none |
| R26 | `execute_shielded_batch_actions`, `verify_serialized_shielded_swap_action` | `legacy_cleartext_shielded_actions_are_historical_replay_only`, `wan_devnet_invalid_asset_orchard_swap_proof_is_rejected_and_valid_swap_still_applies`, `shielded_swap_verifier_fails_closed_before_transcript_checks` | none |
| R27 | `spend_debug_note_for_chain`, `migrate_debug_note` | `mint_scan_disclose_and_spend` | `spendNote_rejects_reuse_reachable`, `migrateNote_rejects_reuse_reachable`, `step_nullifiers_mono`, `reachable_nullifiers_mono` |
| R28 | `mint_debug_note_with_creator_for_chain`, `spend_debug_note_for_chain` | `mint_scan_disclose_and_spend`, `rejects_bad_values` | `mintNote_preserves_wf_and_adds_value`, `spendNote_preserves_wf_and_conserves_value`, `step_preserves_wf`, `reachable_preserves_wf` |

## 3. Notes

A note opening is `(diversifier, g_d, pk_d, asset_tag, value, rho, psi, rcm)`. The diversifier is 11 bytes and is not part of the commitment. The asset id is not part of the commitment either; only its tag is.

- `psi = HashToPallasBase("postfiat.asset_orchard.rseed.psi.v1", rseed ‖ FieldEnc(rho))` and `rcm = HashToPallasScalarNonzero("postfiat.asset_orchard.rseed.rcm.v1", rseed ‖ FieldEnc(rho))`. Neither circuit checks this derivation. It is a wallet convention.
- **Tree.** Commitments are leaves of a depth-32 tree hashed with the upstream Orchard Merkle hash (Sinsemilla, `MERKLE_CRH_PERSONALIZATION`). The node computes roots with the upstream `MerkleHashOrchard` type. The empty root is `orchard::Anchor::empty_tree()`. Value-only and Asset-Orchard commitments would share this one tree, but one chain state holds one pool id.
- **Keys are per note.** `build_asset_orchard_wallet_note` derives `nk`, `rivk`, the spend signing key, `g_d`, the diversifier and `rseed` from one 32-byte note seed. There is no long-lived recipient address: a party building its own note keeps sole control of that seed, whereas when a third party builds a note for a recipient, on-chain ciphertext recovery requires sharing the seed with that builder (and out-of-band delivery of a saved `AssetOrchardWalletNote` file still leaves the builder with a copy; limit 6). `g_d` is `hash_to_curve("postfiat.asset_orchard.wallet_note.g_d.v1")(seed)`. It is not Orchard's `DiversifyHash(d)`, and no code checks a relation between `g_d` and the diversifier.
- **Ciphertext.** `encrypt_asset_orchard_wallet_note` writes `"PFAOENC1" ‖ epk[32] ‖ nonce[12] ‖ ChaCha20-Poly1305(plaintext)`, with `epk = [esk]·g_d` and a key derived from `[esk]·pk_d`. The plaintext is the JSON of the whole wallet note, including `nk`, `rivk`, the spend signing key and `rseed`. The limit is 4096 bytes. The recipient decrypts with the note seed, so the recipient must already hold the seed.
- **What the chain checks about a ciphertext:** lowercase-hex encoding and byte length (≤ 4096 bytes), on ingress v2 its 8-byte `PFAOENC1` prefix (`orchard_policy_actions.rs:3573–3584`; ingress v1 does not check that prefix, `orchard_policy_actions.rs:3505–3509`), and on swaps and private primary its binding hash (`encrypted_output_hash` / `H_sig` / `primary_binding_hash`). The chain never decrypts or authenticates ciphertext contents.

## 4. The swap

### 4.1 Public instance

The swap proof is checked against 28 field elements built by the node from the parsed action. An action cannot supply its own instance.

| Rows | Content |
| --- | --- |
| 0, 1 | `pool_domain`, `anchor` |
| 2, 3 | the two nullifiers |
| 4 to 7 | `rk_0.x`, `rk_0.y`, `rk_1.x`, `rk_1.y` |
| 8, 9 | the two output commitments |
| 10 to 15 | three 128-bit limbs of `SHA3-384("postfiat.asset_orchard.encrypted_output_hash.v1" ‖ u8(j) ‖ u32le(len) ‖ ciphertext_j)` for each output; range-checked to 128 bits in the circuit |
| 16 | fee; the circuit assigns zero |
| 17 to 20 | base tag `lo`, `hi`; quote tag `lo`, `hi` |
| 21, 22 | ratio numerator, ratio denominator (each a `u64`) |
| 23 to 25 | three limbs of the pricing claim commitment: `SHA3-384("postfiat.asset_orchard.pricing_claim.v1" ‖ u64le(nav_epoch) ‖ reserve_packet_hash[48] ‖ u64le(numerator) ‖ u64le(denominator) ‖ u32le(len) ‖ mode ‖ u16le(band_bps) ‖ four u128le tag limbs)` (`asset_orchard.rs:1144–1169`) |
| 26, 27 | `H_action` |

`H_action` hashes 32 fields: five constants (proof system, circuit, schema, pool, note version), rows 0 to 25, and `ConstField("pricing_claim_version:1")`. In `H_action`, the fixed proof-context circuit constant stays frozen at `circuit:asset_orchard.swap.pricing_bound.v3` across `v3`, `v4` and `v5` (and `circuit:asset_orchard.private_egress.v1` across `v1`, `v2` and `v3`; `asset_orchard.rs:2849–2857`) so the public-instance `H_action` layout stays compatible across circuit generations. By contrast, the recorded `circuit_id` is hashed into private egress `exit_binding_hash` (together with chain domain fields; `asset_orchard.rs:2967–2990`), into each spend signature `H_sig` (R12), and into complete serialized action and batch hashes; layout compatibility does not make complete action, signature, exit-binding or batch hashes identical across generations.

All three circuit generations name the same statement and public-instance layout; their pinned layout, parameter and Poseidon hashes are equal. Admissibility depends on block height relative to `asset_orchard_sound_circuits_v1_activation_height` (`H`), `archive_replay` mode, and action family (`verify.rs:836–955,1253–1297`):

| Action family | Below `H` (or unset), ordinary execution | Below `H` (or unset), archive replay | At and after `H` (live, catch-up and archive replay) |
| --- | --- | --- | --- |
| Swap (`shielded_swap_v1`) | `v4` | `v4`, `v3` | `v5` only (`v4` and `v3` refused) |
| Private egress (`asset_orchard_private_egress_v1`) | `v2` | `v2`, `v1` | `v3` only (`v2` and `v1` refused) |
| Private primary issue/redeem (both outer and inner proofs) | `v2` | `v2` only (no `v1` replay generation) | `v3` only for both proofs (`v2` and `v1` refused) |

- `v3` (swap) / `v1` (private egress): pre-`Pow5Chip` Poseidon (before commit `3218ec53f`). Archive-replay-only below `H` for swap and private egress; never accepted for private primary; refused on every path at and after `H`.
- `v4` (swap) / `v2` (one-note): `Pow5Chip` Poseidon before PR `#497`. Accepted below `H` (ordinary execution and archive replay); refused on every path—including archive replay—at and after `H`.
- `v5` (swap) / `v3` (one-note): `Pow5Chip` Poseidon with the PR `#497` gate fixes (`q_range` chained across consecutive rows with `acc_0 = 0` and `acc_n = target`, `q_accumulate` chained across consecutive rows with `acc_0 = 0`, `q_pallas_canonical` 255-bit Pallas field canonicity with a 130-bit lookup range check, and constant-constrained zero fee and note-padding cells). Required at and after `H` (for both proofs on private primary); refused below `H`.

### 4.2 What the proof shows, and what it does not

The circuit `AssetOrchardSwapConservationCircuit` has `k = 15`. Its proof shows R3 to R11 for two inputs and two outputs. Because of R7 and R8 together, a swap is always: one note of the base asset with value `v`, one note of the quote asset with value `floor(v · n / d)`, and two new notes with the same two (asset, value) pairs. The circuit cannot split, merge or make change. In `v5` (and `v3` for the one-note circuit), every 255-bit field decomposition also enforces Pallas field canonicity (`< p`) via `q_pallas_canonical` and `PallasLookupRangeCheckConfig::copy_check(_, 13, true)` (closing G5; historical `v4`/`v2` replay proofs below the cutover height did not include this check).

Not shown by the proof:

- That an output `g_d` or `pk_d` is a point on the curve. Outputs enter the commitment as bits only. A malformed recipient makes the note unspendable; it does not change its value.
- That `g_d` comes from the diversifier.
- That `psi` and `rcm` come from an `rseed`.
- Anything about the accounting records or the ciphertext contents.

### 4.3 What the chain checks, in order

`execute_shielded_swap_action` runs these steps (`crates/node/src/execution_actions.rs:5312–5374`, `crates/privacy_orchard/src/verify.rs:1018–1072`). The first failure returns a rejected receipt and changes nothing.

1. **Blank-JSON check, size bound and parsing.** First refuse blank `payload.swap_json` (`payload.swap_json.trim().is_empty()`) with `empty_shielded_swap` (`execution_actions.rs:5312–5318`). Next refuse `payload.swap_json` exceeding `MAX_LOCAL_JSON_FILE_BYTES` (8 MiB) with `shielded_swap_too_large`. Parse as `AssetOrchardSwapAction` (if parsing fails, check the archived pre-pricing exception in Section 9, or fall through to the transcript-only swap refusal R26). Derive `OrchardAuthorizingDomain` (`invalid_shielded_swap_domain` on failure) and call `verify_serialized_asset_orchard_swap_action_for_execution`.
2. **Shape validation, domain consistency and VK policy.** Inside the verifier, `action.validate_for_sound_circuits(sound_circuits_active)` runs first: it checks version 1, schema `postfiat-asset-orchard-swap-action-v2`, pool, proof system, a recognized circuit id (`v3` and `v4` remain recognized by shape validation even when `sound_circuits_active` is true; `v5` is recognized only when `sound_circuits_active` is true, else `unsupported_asset_orchard_circuit`), fee 0, two of each list, proof at most 1,048,576 bytes, each ciphertext at most 4096 bytes, canonical field and point encodings, R10, R18 and R11. A malformed action fails here before VK policy. Next, `domain.validate()`, pool/proof-system matching, and `validate_asset_orchard_swap_vk_policy(&action.circuit_id, vk_policy)` run **before** domain binding and spend signatures.
3. **Domain binding, spend signatures, key lookup and proof check.** R2 (`validate_domain_binding`), then R12 (`verify_spend_authorizations`). Next, assemble the 28 public-instance rows, decode proof bytes, look up the cached verifying key (`cached()` or `cached_for_archive_replay`), verify the cached key's metadata pin (`metadata().validate_release_pin()`), and verify the Halo2 proof.
4. **R14.** Two modes exist:
   - **At NAV** (`at_nav`, `at_nav_with_band`). The base tag must match exactly one NAV asset and the quote tag exactly one registered asset. The policy ratio is `nav_per_unit / 100,000,000` (`NAV_USD_E8_UNIT`; `1,000,000` below height 608). The band is the NAV proof profile's tolerance. Codes: `asset_orchard_pricing_nav_asset_mismatch`, `asset_orchard_pricing_quote_asset_mismatch`, `asset_orchard_pricing_profile_missing`, `asset_orchard_pricing_not_finalized`, `asset_orchard_pricing_band_invalid`, `asset_orchard_pricing_halted`, `asset_orchard_pricing_epoch_mismatch`, `asset_orchard_pricing_packet_mismatch`, `asset_orchard_pricing_band_mismatch`, `asset_orchard_pricing_pair_mismatch`, `asset_orchard_pricing_overflow`, `asset_orchard_pricing_off_band`.
   - **Negotiated.** The reserve packet hash must name exactly one FX fix that accepts the block height, with zero fee, and exactly one active reservation bound to this action's `swap_binding_hash`. An accepted swap fills that reservation once. Codes start with `asset_orchard_fx_fix_`.
   - From the governed height `asset_orchard_pricing_enforcement_activation_height`, an at-NAV claim must also pair the NAV asset with the settlement asset of one of its routes (`asset_orchard_pricing_pair_not_governed`), use mode `at_nav_with_band` (`asset_orchard_pricing_mode_mismatch`), and name the latest finalized epoch within the governed age (`asset_orchard_pricing_nav_stale`).
5. R15, R16, R17. Then append the two nullifiers, the two commitments, the two ciphertexts and the new root. If the append or the state check fails, the pool is restored.

Other executors follow their own check order and receipt wrapping:

- **Private egress (`execute_asset_orchard_private_egress_action`, `execution_actions.rs:4973–5025`):** runs governed egress policy (R22, `asset_orchard_egress_policy_refusal`) **first**, then payload validation (`validate_asset_orchard_private_egress_payload_for_cutover`, wrapping failures in `asset_orchard_private_egress_bad_payload`), then `apply_asset_orchard_private_egress_action_to_state` (which surfaces `asset_orchard_private_egress_legacy_circuit_replay_only` only when `sound_circuits_active` is true and wraps other verifier errors as `asset_orchard_private_egress_bad_payload`, `orchard_state_application.rs:1726–1736`).
- **Private primary issue (`execute_asset_orchard_private_primary_issue_action`, `execution_actions.rs:5039–5099`):** checks shielded entry eligibility first when the named route exists (`ensure_shielded_entry_allowed_with_compatibility`), then runs payload validation (`validate_asset_orchard_private_primary_issue_payload_for_cutover`, wrapping shape/payload failures—including outer `v1` `unsupported_asset_orchard_private_primary_issue_circuit` and post-cutover inner/outer mismatch `asset_orchard_private_primary_issue_output_circuit_mismatch`—in `asset_orchard_private_primary_issue_bad_payload`, `orchard_policy_actions.rs:3958–3961`), then applies and verifies both proofs.
- **Private primary redeem (`execute_asset_orchard_private_primary_redeem_action`, `execution_actions.rs:5115–5155`):** runs payload validation (`validate_asset_orchard_private_primary_redeem_payload_for_cutover`, wrapping shape/payload failures in `asset_orchard_private_primary_redeem_bad_payload`) first, then applies and verifies both proofs. Both private-primary apply paths surface `asset_orchard_private_egress_legacy_circuit_replay_only` only when `sound_circuits_active` is true and wrap other verifier errors in `asset_orchard_private_primary_issue_bad_proof` (`orchard_state_application.rs:2002–2009`). Private primary also defines `unsupported_asset_orchard_private_primary_issue_circuit` and `unsupported_asset_orchard_private_primary_issue_verifier`. Accordingly, the legacy verifier codes in R13 are verifier-stage results, not universal RPC or receipt codes.

## 5. Entering and leaving

**Ingress (`asset_orchard_ingress_v2`).** R19. The payload is the signed burn, pool id, asset id, amount, commitment, ciphertext, and optional five-field `commitment_opening` (`g_d`, `pk_d`, `rho`, `psi`, `rcm`). `validate_asset_orchard_ingress_v2_payload` (`orchard_policy_actions.rs:3542–3603`) checks `burn_transaction.validate()` (transaction shape and field bounds; `transactions_mempool_receipts.rs:4671–4695`), `pool_id`, hex formats, the `PFAOENC1` prefix, operation kind (`asset_burn`), and `source == owner`, `burn.asset_id == payload.asset_id` and `burn.amount == payload.amount`; it does not verify the account signature. Commitment-opening enforcement has three distinct states (`execution_actions.rs:4798–4838`): (a) **unset** (`orchard_ingress_binding_v1_activation_height` is `None`), where supplying `commitment_opening` is refused (`asset_orchard_ingress_v2_commitment_opening_not_active`) and deposits without an opening are accepted without this check; (b) **scheduled** (`Some(H)`, `height < H`), where any attached `commitment_opening` is verified immediately (and is public on chain) while deposits without an opening still pass without this check; and (c) **active** (`Some(H)`, `height ≥ H`), where `validate_asset_orchard_ingress_v2_commitment_binding` requires `commitment_opening`, validates canonical non-identity points (`g_d`, `pk_d`), canonical base fields (`rho`, `psi`) and nonzero scalar (`rcm`), and recomputes the Sinsemilla note commitment from `pool_domain`, `AssetTag(asset_id)` and `amount`. Only older deposits without an attached opening replay without the commitment-binding check. `apply_asset_orchard_ingress_action_to_state` (`orchard_state_application.rs:1473–1542`) refuses a commitment already in the pool, checks that the source account may move this asset into the pool (`ensure_shielded_entry_allowed_with_compatibility`, outside this spec), executes the burn on a trial ledger via `execute_asset_orchard_ingress_burn` (which verifies the account signature via `verify_account_signature`, sender key, sequence and transparent asset-transaction fee policy; `entrypoints.rs:963–988,1110,1152–1167`), and commits both states together. Ingress v1 carried the full note opening (`AssetOrchardIngressNote`) and checked `cmx`; it is replay-only (R26).

**Private egress (`asset_orchard_private_egress_v1`).** R21, R22. The one-note circuit (`asset_orchard.private_egress.v3` from `asset_orchard_sound_circuits_v1_activation_height`, `v2` before) shares the swap circuit's configuration and has its own key. Its 13 public rows are `pool_domain`, `anchor`, nullifier, `rk.x`, `rk.y`, tag `lo`, tag `hi`, amount, fee, two limbs of `exit_binding_hash`, and its own `H_action`. The note commitment is built in-circuit from the public tag and amount rows, so the proof opens a note of exactly that asset and value. The public account is credited by `credit_issued_asset_from_shielded_pool_with_compatibility`.

**Disclosed egress (`asset_orchard_egress_v1`).** R23. The batch executor still runs it. The private-action admission path refuses it. It publishes the note's `nk` and `rivk`. From `orchard_ingress_binding_v1_activation_height` (`#482`), `execute_asset_orchard_egress_action` runs the governed egress policy check of R22 (`asset_orchard_egress_policy_refusal_for_fields`, closing G14), refusing any asset with an active policy record or any ungoverned asset once global policy enforcement is active.

**Private primary issue and redeem.** R24. An issue spends a settlement-asset note of `settlement_value_atoms` and creates a NAV-asset note of `mint_amount_atoms`; a redeem is the reverse. Both the outer proof and the inner `output_validity_action` proof require `asset_orchard.private_egress.v3` from `asset_orchard_sound_circuits_v1_activation_height` (`v2` before). `primary_binding_hash` binds route, policy, pricing epoch, amounts, expiry, the new commitment and its ciphertext. The amounts and both assets are public. `apply_asset_orchard_private_primary_action_to_state` (`orchard_state_application.rs:1941–2174`) verifies both proofs, checks R17, R15 and R16, runs the route transition on a copy of the ledger, debits the paid asset and credits the received asset (R20), appends the nullifier, the commitment, the ciphertext and the new root, runs the Solana exit accounting check when active, and checks global issued-supply caps (`verify_global_issued_asset_supply_caps`, or its bounded archive-replay supply variant on allowlisted `postfiat-wan-devnet-2` batches, where proof, policy, nullifier and state checks remain active). The primary market rules are in the NAVCoin vault spec.

## 6. Value conservation: what holds it

| Boundary | Mechanism | Strength |
| --- | --- | --- |
| Inside a swap | R7 in the `v5` proof (from `asset_orchard_sound_circuits_v1_activation_height`) | Per asset, exact, under the soundness of the `v5` circuit (`q_range`, `q_accumulate`, `q_pallas_canonical` fixed in `#497`) |
| Swap accounting records | R18 | Self-consistency of prover-chosen points. Adds nothing to R7 (G3) |
| Ingress | R19 (`commitment_opening` from `orchard_ingress_binding_v1_activation_height`) | From activation (`#482`), exact: consensus recomputes the Sinsemilla note commitment from the burned `(asset_id, amount)` and opening. While scheduled (`height < H`), any attached opening is also verified; only earlier deposits without an opening replay without this check |
| Private egress, private primary | R21, R24 (`v3` proof from `asset_orchard_sound_circuits_v1_activation_height`): tag and amount are public inputs | Exact for the note spent and for the note a primary action creates, under `v3` circuit soundness |
| Whole pool, per asset | R20 (`debit_asset_orchard_balance`) | `live_total ≥ 0`; directly unit-tested by `debit_asset_orchard_balance_enforces_per_asset_accounting_and_underflow` |

At and after both activation heights (blocks 2263 and 2264 on `postfiat-wan-devnet-2`), every new deposit commitment is checked against its burned asset and amount, and every swap, private egress and private primary proof must use the fixed `v5`/`v3` circuits. For pre-activation history (blocks before those heights), public chain data enforces R20 (`live_total ≥ 0` per asset) and any matching accepted disclosed egress (`asset_orchard_egress_v1`) or historical ingress v1 publicly establishes that individual note's opening and `(asset_id, amount)`; settling other unopened notes and full pool solvency requires offline reconciliation using the participating wallets' note seeds or saved wallet note files.

## 7. What is public and what is hidden

| Action | Public | Hidden |
| --- | --- | --- |
| Ingress v2 (without `commitment_opening`; unset or scheduled pre-activation) | source account, asset, amount, commitment, ciphertext | the note's opening, keys and randomness (known to the depositor) |
| Ingress v2 (with `commitment_opening`; scheduled pre-activation or active from `#482`) | source account, asset, amount, commitment, ciphertext, and `commitment_opening` (`g_d`, `pk_d`, `rho`, `psi`, `rcm`; already public if supplied in the scheduled window before activation) | `nk`, `rivk`, `spend_auth_signing_key`, `rseed`, `diversifier`; an observer without `nk` cannot compute the spend nullifier or link `(g_d, pk_d)` to `rk`, while a holder of `nk` can derive the spend nullifier directly from the public opening |
| Swap (proof / wire format) | anchor, two nullifiers, two `rk`, two new commitments, two ciphertexts, base and quote tags, ratio, mode, band, NAV epoch, reserve packet hash, accounting records, proof, signatures | hidden by the proof: both amounts, both owners, both recipients, which output carries which input's `(asset, value)` |
| Swap built by the reference builder | also: the spent commitments in `accounting_inputs` in input order `[base, quote]` (G2) and fixed swapped output order (output 0 = quote, output 1 = base; `asset_orchard_action_builders.rs:2027–2046`) | owners and recipients; knowing the base note's public entry amount (or both spent notes' entry amounts) determines both swap amounts and output order, whereas knowing only the quote note's entry amount links output 0's amount but need not uniquely determine the integer base amount under floor rounding |
| Private egress | recipient account, asset, amount, policy id, disclosure hash, anchor, nullifier, `rk` | which note was spent (unless its nullifier was already published at creation by a private primary action, G13), its owner |
| Disclosed egress | recipient account, asset, amount, output commitment, nullifier, note opening (`AssetOrchardIngressNote`), `nk`, `rivk`, `ak`, `alpha`, `rk`, spend signature | `spend_auth_signing_key`, `rseed` and wallet note seed (not serialized in the action; however `nk` and `rivk` are public and the note is spent) |
| Private primary | route, `subscriber` and `ethereum_recipient` (reused as `owner` and `settlement_recipient` on redemption), both assets, both amounts, nullifier of the paying note, new commitment, nullifier and `rk` of the new note (G13) | which note paid (unless its nullifier was already published at creation, G13) |

An asset tag is a public function of a public asset id. Anyone can map a tag back to a registered asset.

"Hidden" amounts are hidden only within the set of public entry amounts when inputs are authentic (limit 7). With G2 and the reference builder's fixed swapped output order (`output 0 = input 1`, `output 1 = input 0`), an observer who knows the base input's public entry amount (or both inputs' public entry amounts) can follow both values and output assignment through each swap built by the reference builder; knowing only a quote input's entry amount fixes the quote leg and narrows (but under floor rounding need not uniquely fix) the base leg.

The value commitment in an accounting record is `[value]·G_tag + [b]·H`, with `G_tag = hash_to_curve(tag)`. For both inputs and the first output (`output_blindings[0]`), `b` is derived from `(role, index, output_commitment, rseed)`; the final output blinding is set to `input_blinding_total − output_blinding_total` so the blindings cancel out (`asset_orchard.rs:2238–2260,2295–2311`). It hides the value from anyone who does not know `b`.

## 8. The value-only Orchard path

`orchard_action_v1`, `orchard_deposit_v1` and `orchard_withdraw_v1` carry a serialized bundle of the upstream `orchard` crate. `verify_authorized_bundle` refuses more than 8 actions (`too_many_actions`), then checks the upstream proof (`proof_verification_failed`), the binding signature (`binding_signature_invalid`) and each spend signature (`spend_signature_invalid`) over a chain-bound sighash. `apply_verified_orchard_action_to_shielded_state_with_exit_policy_and_deposit_credit` applies R15, R16 and R17. A bundle with a negative value balance is a deposit of that amount. It is refused with `turnstile_insufficient_deposit` unless recorded turnstile deposits and migrations cover the pool's total consumed deposits plus this one.

Value conservation inside a bundle is the upstream circuit's value-commitment and binding-signature scheme. This spec does not restate it. The deposit, withdraw and fee paths (`orchard_deposit_*`, `orchard_withdraw_*`, `orchard_fee_*` codes) are not specified rule by rule here (G8).

## 9. Activation, switches and limits

- **Pause.** R25. One governance flag stops every non-PQ shielded action.
- **Debug pool chains.** Live `mint` and `spend` check the archive-replay guard first and return `legacy_cleartext_shielded_action_disabled` on every chain, including disallowed chains (`crates/node/src/execution_actions.rs:4300–4310,4336–4346`). During archive replay, `debug_proofs_enabled_for_chain` allows five chain ids: `postfiat-local`, `postfiat-test`, `postfiat-vector-test`, `postfiat-wallet-sign-transfer`, `postfiat-wan-devnet`; any other chain returns `debug_shielded_pool_disabled`. `migrate` does not require archive replay and returns `debug_shielded_pool_disabled` on disallowed chains (`execution_actions.rs:4371–4384`).
- **Archive replay.** Below `asset_orchard_sound_circuits_v1_activation_height`, archive replay admits `asset_orchard.swap.pricing_bound.v4` and `v3`, `asset_orchard.private_egress.v2` and `v1`, and private primary `v2` only for both proofs (no `v1` private-primary replay generation). At and after `asset_orchard_sound_circuits_v1_activation_height`, `sound_circuits_active` takes precedence over `archive_replay`, so `v4`/`v3` swaps and `v2`/`v1` private egress/primary proofs are refused on live, catch-up and archive replay paths alike. Separately, `asset_orchard_ingress_v1` is admitted whenever `archive_replay` is true and refused live with `asset_orchard_ingress_v1_privacy_disabled` (`execution_actions.rs:4428–4449`); its replay guard has no sound-circuit height condition. Below `orchard_ingress_binding_v1_activation_height`, ingress v2 without `commitment_opening` replays without the commitment-binding check (any opening attached during the scheduled window is still verified). Separate from circuit-generation replay: on `postfiat-wan-devnet-2` only, two fixed allowlists matched on exact `(chain_id, height, batch_id)` tuples are applied **without proof verification** during archive replay (`crates/node/src/block_replay_wallet.rs:666–729,921–945`, `execution_actions.rs:5159–5186,5391–5400`, `orchard_state_application.rs:1693–1715`): 31 pre-pricing swaps (`WAN_DEVNET2_PRE_PRICING_SWAP_BATCHES`, heights 17–**596**) and 28 pre-repin private egresses (`WAN_DEVNET2_PRE_REPIN_PRIVATE_EGRESS_BATCHES`, heights 82–**597**). (A separate historical list ending at 527 governs a different, non-Orchard rule.) For allowlisted Orchard batches, replay checks shape, nullifier and commitment freshness and the anchor, and relies on the archived block certificate.
- **Governed heights.** `asset_orchard_pricing_enforcement_activation_height` (Section 4.3), the egress policy registry (R22), `orchard_ingress_binding_v1_activation_height` (R19 and G14; one-way, strictly future, earlier-only, also configurable in `genesis.json` for new chains; live at block 2263 on `postfiat-wan-devnet-2`, see `docs/runbooks/orchard-ingress-binding-v1-activation.md`), and `asset_orchard_sound_circuits_v1_activation_height` (R13; one-way, strictly future, earlier-only; live at block 2264 on `postfiat-wan-devnet-2`, see `docs/runbooks/asset-orchard-sound-circuits-v1-activation.md`). Height 608 switches the at-NAV denominator.
- **Public admission.** `private_action_submit` admits three Asset-Orchard kinds only: `asset_orchard_ingress_v2`, `shielded_swap_v1`, `asset_orchard_private_egress_v1` (`crates/node/src/private_action_admission.rs:230–250`).

### 9.1 Current client source behavior (`#519`, at `d5aaa8317`)

The following describes client source behavior at `public/main` commit `d5aaa8317` (PR [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519)); it makes no claim about which client binary is deployed in production:

- **Local atomic batch assembly (`crates/node/src/shielded_batch_actions.rs:311–375`, `crates/node/src/bin/asset_orchard_local_service.rs:1546–1615,2468`).** `assemble_shielded_atomic_batch_for_height` checks ingress `commitment_opening` rules and validates active outer and inner circuit IDs for the next block height before assembling a local atomic batch.
- **Swap daemon cache reconciliation (`crates/node/src/shielded_batch_actions.rs:271–309`, `crates/node/src/bin/pftl_swapd.rs:1342,1470–1508`).** `reconcile_cached_issue_ingress` attaches and verifies `commitment_opening` on cached ingress batches once `orchard_ingress_binding_v1_activation_height` is scheduled; `load_cached_primary_response` checks that cached private-primary prover responses match the active circuit generation (`private_primary_response_matches_generation`).
- **Gateway preflight, readiness and refusals (`wallet-proxy/private-actions.js:50–55,240–265,493–494,650–665`, `wallet-proxy/navswap-shielded.js:1150–1168`, `wallet-web/src/lib/shielded-navswap.js:698–740`).** `orchardPreflight` checks ingress `commitment_opening` **presence** (required when active, refused while unset) and swap/egress circuit IDs for the next block height; consensus node validation (`validate_asset_orchard_ingress_v2_commitment_binding`) recomputes the commitment. Agreed permanent Orchard refusals (`asset_orchard_legacy_circuit_replay_only`, `asset_orchard_private_egress_legacy_circuit_replay_only`, `asset_orchard_ingress_v2_missing_commitment_opening`) return HTTP 409. Prover readiness combines trusted RPC chain status with local prover `sound_circuits` state; an omitted generation report is tolerated only when activation is confirmed unset, and refused when a governed cutover height is set.
- **RPC SDK (`crates/rpc_sdk/src/main.rs:637–675`).** `--swap-file` inputs are read and validated locally before sending the request.

| Limit | Value | Constant |
| --- | --- | --- |
| Circuit size | `k = 15` for both circuits | `ASSET_ORCHARD_SWAP_V1_K` |
| Merkle depth | 32 | `ASSET_ORCHARD_MERKLE_DEPTH` |
| Swap public instance | 28 rows | `ASSET_ORCHARD_PUBLIC_INSTANCE_LEN` |
| One-note public instance | 13 rows | `ASSET_ORCHARD_PRIVATE_EGRESS_PUBLIC_INSTANCE_LEN` |
| Proof bytes | at most 1,048,576 | `ASSET_ORCHARD_PROOF_MAX_BYTES` |
| Ciphertext bytes | at most 4096 | `ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES` |
| Asset id bytes | at most 128 | `ASSET_ORCHARD_MAX_ASSET_ID_BYTES` |
| Swap JSON | at most 8 MiB | `MAX_LOCAL_JSON_FILE_BYTES` |
| Note value | 1 to `2^64 − 1` | `ASSET_ORCHARD_VALUE_BITS` |
| Pricing band | at most 10,000 bps | `AssetOrchardPricingClaim::validate` |
| Price denominator | rounding bounds always hold for `denominator ≤ 2^32` on an otherwise valid `(value_0, value_1)` pair; never above `2^33 − 1` (R8) | `ASSET_ORCHARD_PRICING_ROUNDING_BITS` |
| Value-only bundle | at most 8 actions | `DEFAULT_MAX_ORCHARD_ACTIONS` |
| Retained anchors | unbounded; one record per change of the tree root | `root_history` |

The proving parameters are an embedded 2,097,220-byte artifact checked against a pinned hash. The backend is Halo2 with the inner-product commitment over Vesta (`halo2_proofs` 0.3.2). It has no trusted setup.

## 10. Worked examples

**A swap at NAV.** NAV per unit is 1.01234567, so the policy ratio is `101,234,567 / 100,000,000`. The claim uses the same ratio. Alice's base note holds 1,000,000 atoms.

```text
value_1   = floor(1,000,000 · 101,234,567 / 100,000,000) = 1,012,345
remainder = 101,234,567,000,000 − 101,234,500,000,000    = 67,000,000
slack     = 100,000,000 − 67,000,000 − 1                 = 32,999,999
```

Both witnesses are below `2^32 = 4,294,967,296`, so R8 holds. A quote note of 1,012,346 atoms has no valid proof (`pricing_binding_rejects_non_floor_rounded_private_value` tests this shape). After the swap one new note holds 1,000,000 of the base asset and the other holds 1,012,345 of the quote asset.

**The band.** Policy `101,234,567 / 100,000,000`. Claim `101,500,000 / 100,000,000`.

```text
|n_c·d_p − n_p·d_c| · 10000 = 26,543,300,000,000 · 10000 = 2.65433 · 10^17
n_p·d_c · band_bps (50)     = 5.06172835 · 10^17    accepted (26.2 bps off)
n_p·d_c · band_bps (25)     = 2.530864175 · 10^17   asset_orchard_pricing_off_band
```

**The exit bound (pool-counter arithmetic, R20).** As a `live_total` counter calculation: two credits of 1,000 atoms of one asset give `ingress_total = live_total = 2,000`. A debit of 1,500 leaves `live_total = 500`, `egress_total = 1,500`; a further debit of 600 is refused with `asset_orchard_accounting_underflow`. (Under R21, two newly deposited 1,000-atom notes alone cannot supply a valid one-note withdrawal of 1,500 because notes cannot be merged or split; this calculation illustrates `debit_asset_orchard_balance` counter arithmetic only.)

**Ingress commitment check (R19).** From `orchard_ingress_binding_v1_activation_height` (block 2263 on `postfiat-wan-devnet-2`), the node requires `commitment_opening` on every `asset_orchard_ingress_v2` action and recomputes the Sinsemilla note commitment against the signed burn's `asset_id` and `amount`. Missing, invalid and mismatching openings are refused with `asset_orchard_ingress_v2_missing_commitment_opening`, `asset_orchard_ingress_v2_invalid_commitment_opening` and `asset_orchard_ingress_v2_commitment_mismatch`. Earlier blocks without `commitment_opening` replay under their historical rules (`asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before`).

## 11. What the Lean package establishes

`formal/lean/debug-shielded-pool` is a hand-written model of the three debug-pool functions in `crates/privacy/src/lib.rs`: `mint_debug_note_with_creator_for_chain`, `spend_debug_note_for_chain`, `migrate_debug_note`. It has no `sorry`, no `admit`, no `native_decide` and no added axiom. `lean-check.toml` pins the fingerprint of 13 theorem statements: 10 public theorems and 3 private helper lemmas.

It proves, about the model:

- `empty_pool_wf`, `step_preserves_wf`, `reachable_preserves_wf`: from the empty pool, after any sequence of mints, spends and migrations, note ids are unique and no note has value zero.
- `mintNote_preserves_wf_and_adds_value`: a mint raises the unspent total by exactly the minted value.
- `spendNote_preserves_wf_and_conserves_value`: a spend leaves the unspent total unchanged.
- `migrateNote_preserves_wf_and_drops_value`: a migration lowers the unspent total by the note's value.
- `step_nullifiers_mono`, `reachable_nullifiers_mono`: the nullifier list only grows.
- `spendNote_rejects_reuse_reachable`, `migrateNote_rejects_reuse_reachable`: once a note is spent or migrated, every later spend or migration of it fails.

### 11.1 What it does not show

| # | Limit | Consequence |
| --- | --- | --- |
| L1 | **It does not model Orchard or Asset-Orchard.** No `OrchardPoolState`, no Orchard nullifier set, no value balance, no circuit, no commitment, no Merkle tree. | R1 to R26 have no Lean evidence. The theorem names resemble R15 and R7; they are about a different pool with cleartext notes. |
| L2 | Nothing ties the model to the Rust: no extraction, no differential test. | A change to `crates/privacy/src/lib.rs` does not change the model. |
| L3 | The model's mint cannot fail after it adds the note. The Rust mint pushes the note and then records a turnstile event, and returns an error if that event is a duplicate. | The partial-failure state is not covered. |
| L4 | The unspent total is summed across all assets. | No theorem keeps each asset's total separate. |
| L5 | Note ids are counting numbers. The SHA3-384 ids, the chain gate, owner and asset-id validation and `u64` overflow are left out. | Those rest on the Rust tests. |
| L6 | The pool it models is reachable live only for `migrate`, only on five test chain ids, and not at all on `postfiat-wan-devnet-2`. | The proofs say nothing about a network that carries value. |

## 12. Where the old spec and the code disagree

`docs/specs/asset-orchard-swap-circuit-design-v2.md` (dated 2026-06-19) describes an earlier design. Each row is tracked by the open item named.

| # | Old spec | Code at `d5aaa8317` | Item |
| --- | --- | --- | --- |
| D1 | Circuit id `asset_orchard.swap.v1`, schema `...-swap-action-v1` | `asset_orchard.swap.pricing_bound.v5` at and after `asset_orchard_sound_circuits_v1_activation_height` (refused below); below activation, `v4` is accepted on ordinary execution and archive replay while `v3` is archive-replay-only; both `v4` and `v3` are refused at and after activation even during archive replay; schema `...-swap-action-v2` | G9 |
| D2 | 19 public rows; `H_action` over 22 fields | 28 rows; 32 fields; adds tags, ratio and claim commitment | G9 |
| D3 | "Price is never consensus-visible"; asset tags hidden | Pair, ratio, mode, band, epoch and packet hash are public (Section 7) | G9 |
| D4 | NAV-band policy inside the circuit is a non-goal; same-asset swaps are valid | R8 binds tags and floor-rounded ratio in the circuit; R14 applies a band on chain | G9 |
| D5 | Action has no accounting or pricing fields | `accounting_inputs`, `accounting_outputs`, `pricing_claim`; the sighash covers the accounting records | G2, G3 |
| D6 | Circuit MUST prove `g_d = OrchardDiversifyHash(d)` | Not proved, and `g_d` is not derived that way (Section 3) | G4 |
| D7 | Circuit MUST check that output `pk_d` is a valid subgroup point | Not checked for outputs (Section 4.2) | G4 |
| D8 | `H_action` binds the action's circuit id | It binds the frozen `v3` string across `v3`, `v4` and `v5` (Section 4.1) | G9 |
| D9 | Target `k = 20`, 360k to 740k rows, proof 20 to 80 KiB | `k = 15`. Private-primary release real-proof tests measure ~12.5s warm proofs (~340s cold with `keygen_pk`) | G9 |
| D10 | Release MUST pin a Sinsemilla generator hash, an Orchard key-derivation hash and an activation height | Pinned: instance layout, parameters, key hash, key fingerprint, Poseidon parameters, note message layout, Merkle parameters. The three named pins do not exist | G16 |
| D11 | Edge actions MUST check `AssetTag(asset_id)` and use the note commitment | Ingress v1 did. Ingress v2 now checks both via `commitment_opening` from `orchard_ingress_binding_v1_activation_height` (R19) | G1 (closed) |
| D12 | The only egress is disclosed | Private egress and private primary actions exist; disclosed egress still executes and now runs R22 from `orchard_ingress_binding_v1_activation_height` | G9, G14 (closed) |
| D13 | No public-network use before independent cryptographic review | Internal soundness review fixed two gates and canonicity (`#497`), but no third-party external audit is recorded | G10 |
| D14 | Section 18 requires 54 tests, by description | This spec maps rules to named tests (Section 2.1). It does not certify the 54 | G6 |
| D15 | Section 16: `ShieldDisclose` must support asset-typed outputs | Not verified for this spec | G8 |

## 13. Open items

No owner is assigned to any item. Severity is this spec's reading of the consequence. **High**: value can be lost, or a whole class of action loses its privacy, on a path that the public submission route admits; or the evidence for the whole pool is missing. **Medium**: a missing check or test with no known loss, or a disclosure on a path that is not publicly admitted. **Low**: documentation, state growth, or replay only. Items closed in `#482` and `#497` remain in the table with their status recorded so numbering stays stable.

| # | Item | Severity | Status / Next step |
| --- | --- | --- | --- |
| G1 | Ingress v2 appended a commitment without tying it to the burned asset and amount (`crates/node/src/orchard_policy_actions.rs:3542-3695`, `crates/node/src/orchard_state_application.rs:1401-1543`). | closed (was high) | **Closed in PR #482 (`3ce49ad0a`), active at block 2263 on `postfiat-wan-devnet-2`.** While unset, supplying `commitment_opening` is refused; once scheduled (`height < H`), any attached opening is verified on chain; from `orchard_ingress_binding_v1_activation_height` onward, deposits must carry the five-field `commitment_opening` (`g_d`, `pk_d`, `rho`, `psi`, `rcm`) and consensus recomputes the Sinsemilla commitment against the burned `(asset_id, amount)`. Older deposits without an opening replay under their historical rules: a matching accepted disclosed egress can publicly establish that individual note's opening and `(asset_id, amount)` without settling other notes, while auditing other unopened pre-activation deposits requires wallet note seeds or saved note files. |
| G2 | The swap builder publishes the spent notes' commitments in `accounting_inputs` (`crates/privacy_orchard/src/asset_orchard.rs:2261-2277`, `asset_orchard_action_builders.rs:2547-2576`). | high | Stop naming the spent commitment in the input records, or remove the records (G3). |
| G3 | Accounting records are not bound to the notes by the proof or by the chain. | medium | Decide: bind them in the circuit, or remove them. |
| G4 | The circuit does not prove `g_d` from the diversifier and does not constrain output points to the curve (D6, D7). | medium | Decide and document, or add the constraints under a new circuit id. |
| G5 | 255-bit decompositions carried no canonicity check (`asset_orchard_circuit.rs:1200-1212, 2498-2533`). | closed (was medium) | **Closed in PR #497 (`e1bdf889e`), active at block 2264 on `postfiat-wan-devnet-2`.** `v5`/`v3` circuits enforce Pallas field canonicity (`< p`) via `q_pallas_canonical` and a 130-bit lookup range check, tested by `pallas_255bit_canonicity_accepts_canonical_and_rejects_non_canonical_and_tampers`. Pre-cutover `v4`/`v2` replay proofs remain without it. |
| G6 | Missing tests: swap and private-egress nullifier replay against state (R15), and a repeated commitment on the Asset-Orchard path (R16). (R20 `asset_orchard_accounting_underflow` was closed by `#482`; R9 wrong output `rho` in the circuit was closed by `#497`.) | medium (was high for R20) | Add state-level `#[test]` coverage for Asset-Orchard swap and private-egress duplicate-nullifier replay (R15) and repeated Asset-Orchard output commitment (R16). |
| G7 | `build_asset_orchard_swap_action` needs both parties' input notes and spend keys. | medium | A two-party proving protocol, or a written statement that swaps run through one trusted builder. |
| G8 | The value-only deposit, withdraw and fee paths and `ShieldDisclose` are not specified here. | low | Extend this spec or write a second one. |
| G9 | The old spec is out of date on D1 to D4, D8, D9 and D12. | low | Mark it superseded. |
| G10 | No Lean model of either circuit or of the pool accounting, and no recorded third-party external audit (limits 1 and 2, D13). | high | Commission an external audit. A Lean model of the pool accounting (R15 to R20) is the tractable first formal step. |
| G11 | Two archived-batch lists on `postfiat-wan-devnet-2` (pre-pricing swaps heights 17–596, pre-repin private egresses heights 82–597) replay without proof verification (Section 9). Low because the lists are fixed in the source, match exact `(chain_id, height, batch_id)` tuples on one chain id, and apply only during archive replay. | low | None planned. |
| G12 | When a third party builds a note, note keys come from a seed chosen by that builder and the ciphertext carries the spend key (limit 6), so the recipient lacks sole control over third-party-built notes (self-built notes remain under the builder's own control). | high | Recipient-generated keys and an address, and a ciphertext without spend secrets. |
| G13 | The output proof of a private primary action publishes the new note's nullifier and `rk` (`asset_orchard_action_builders.rs:1783-1880`). | medium | A circuit variant for output validity with no nullifier row. |
| G14 | Disclosed egress ran without the governed egress policy check (`execute_asset_orchard_egress_action`, `crates/node/src/execution_actions.rs:4855-4880`). | closed (was medium) | **Closed in PR #482 (`3ce49ad0a`), active at block 2263 on `postfiat-wan-devnet-2`.** `execute_asset_orchard_egress_action` now runs `asset_orchard_egress_policy_refusal_for_fields`, tested by `asset_orchard_disclosed_egress_runs_governed_policy_check_after_activation`. |
| G15 | `root_history` grows by one record each time the tree root changes and is never pruned. An anchor never expires. | low | Decide a retention window. |
| G16 | The pins named in D10 (Sinsemilla generators, key-derivation parameters, activation height) do not exist. This spec did not check whether the pinned key hash already covers the first two. | low | Check what the key hash covers; add the pins that are still missing. |
| G17 | Thirteen distinct tests in the Rule-to-evidence table carry `#[ignore]` (Section 2.1, marked †; the `postfiat-privacy-orchard --lib` test binary alone lists 20 `#[ignore]` tests, plus the `postfiat-node` binary test). They hold the gadget-level `MockProver` note-commitment test (`asset_note_commitment_gadget_matches_host_commitment`), the full-circuit `MockProver` evidence for R3 to R6 and R21, native Halo2 proof verification for R7 and R24, and the six-validator pricing and stale-anchor refusals. No CI workflow runs them. (Default tests cover the `#497` gate soundness checks and the `#482`/`#497` cutover suites.) | medium | Add a release-mode CI job that runs them. |

## 14. How to check this spec

Verification spans **two distinct checkouts** because `formal/lean/debug-shielded-pool` lives on the `superstructure/manifests` stack (and is absent on `public/main` at `d5aaa8317`), whereas the `#482` ingress-binding, `#497` soundness/cutover, and `#519` client suites live on `public/main` at `d5aaa8317` (running those Rust test filters on `superstructure/manifests` exits 0 with 0 matching tests).

### 14.1 Lean debug-pool checks (run from the `superstructure/manifests` stack checkout)

```bash
# Lean: the debug pool only (formal/lean/debug-shielded-pool exists on superstructure/manifests, not public/main d5aaa8317)
(cd formal/lean/debug-shielded-pool && lake build --wfail && lake exe debug_shielded_pool_check)
python3 scripts/check-lean-formal-proofs        # from the repository root
```

### 14.2 Rust, script and source-reading checks (run from `public/main` at `d5aaa8317`)

```bash
# Vendored Halo2 provenance and pinned verifying keys
./scripts/verify-vendored-halo2
./scripts/verify-orchard-vks

# Host rules, both test modules: R1 to R4, R10 to R14, R23, R26
cargo test -p postfiat-privacy-orchard --lib asset_orchard::tests
cargo test -p postfiat-privacy-orchard --lib verify::tests

# Swap circuit without note witnesses and PR #497 soundness gate tests (default tests): R3, R7 to R11, R21
cargo test -p postfiat-privacy-orchard --lib conservation_core
cargo test -p postfiat-privacy-orchard --lib pricing_binding
cargo test -p postfiat-privacy-orchard --lib soundness_review_tests

# Pinned keys and artifacts (default tests): R13
cargo test -p postfiat-privacy-orchard --lib vk_

# Gadget-level MockProver (asset_note_commitment_gadget), full-circuit MockProver, and native proofs.
# These tests are #[ignore]; run them in release: R3 to R7, R21, R24
cargo test --release -p postfiat-privacy-orchard --lib -- --ignored \
  swap_circuit private_egress_mock_prover asset_note_commitment_gadget \
  swap_consensus_verifier private_primary_issue_builder private_primary_redeem_builder

# Debug pool: R27, R28
cargo test -p postfiat-privacy --lib

# Chain rules, ingress binding (#482), and sound circuits cutover (#497): R13 to R26
# (asset_orchard_ingress_binding_tests.rs is include!d directly into tests, so select its 5 tests by name)
cargo test -p postfiat-node --lib -- \
  asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before \
  asset_orchard_disclosed_egress_runs_governed_policy_check_after_activation \
  orchard_ingress_binding_v1_governance_ratifies_strictly_future_and_one_way \
  debit_asset_orchard_balance_enforces_per_asset_accounting_and_underflow \
  orchard_ingress_binding_v1_rollout_decoupling_admission_window_replay_and_seed_freshness
cargo test -p postfiat-node --lib asset_orchard_sound_circuits_cutover_tests
cargo test -p postfiat-node --lib asset_orchard
cargo test -p postfiat-node --lib orchard_action_gate_verifies_applies_and_rejects_duplicate_nullifiers
cargo test -p postfiat-node --lib governance_pause_rejects_all_shielded_actions_before_mutation
cargo test -p postfiat-node --lib legacy_cleartext_shielded_actions_are_historical_replay_only
cargo test --release -p postfiat-node --bin postfiat-node -- --ignored six_validators_refuse_pricing_rule_and_stale_anchor_swaps

# Ingress accepted path (an integration test, not --lib): R19
cargo test -p postfiat-node --test private_actions_gateway

# Findings and fixes by reading, every cited location on public/main (d5aaa8317)
sed -n 3542,3695p crates/node/src/orchard_policy_actions.rs                    # G1 (#482): ingress v2 payload and commitment_opening checks
sed -n 1401,1543p crates/node/src/orchard_state_application.rs                 # G1 (#482): ingress state application
sed -n 2255,2278p crates/privacy_orchard/src/asset_orchard.rs                  # G2: input records
sed -n 2547,2576p crates/privacy_orchard/src/asset_orchard_action_builders.rs  # G2: swap builder
sed -n 1179,1212p crates/privacy_orchard/src/asset_orchard_circuit.rs          # #497 / G5: q_range and q_pallas_canonical gates
sed -n 2498,2540p crates/privacy_orchard/src/asset_orchard_circuit.rs          # #497 / G5: Pallas canonicity helper
sed -n 92,125p    crates/privacy_orchard/src/asset_orchard_sinsemilla.rs       # #497: q_accumulate chained message-piece gate
sed -n 1783,1880p crates/privacy_orchard/src/asset_orchard_action_builders.rs  # G13: private primary output_validity_action
sed -n 4855,4885p crates/node/src/execution_actions.rs                         # G14 (#482): disclosed egress governed policy check
```

What was run for this spec:
- On 2 December 2026 at `ad33891d7`: the two Lean commands (both passed); the host, default circuit, pinned-key and debug-pool commands (all passed: 27, 12, 11, 6, 15 and 5 tests); and the `--ignored` release command for `postfiat-privacy-orchard` (12 passed).
- On 4 December 2026 at `bdf79d75d` (closeout update for `#482` and `#497`): `./scripts/verify-vendored-halo2` (passed); and both release-mode real-proof private primary tests (`private_primary_issue_builder_proves_exact_output_and_verifies_both_proofs` and `private_primary_redeem_builder_proves_exact_output_and_verifies_both_proofs`, both passed under `v3`).
- On 5 December 2026 at `d5aaa8317` (review-fix updates): every cited Rust and JavaScript location, error code, executor/verifier order, archive allowlist, and test filter was verified directly against `public/main` (`d5aaa8317`), and repository documentation, link, strict MkDocs, secret-scan and superstructure checks were run. Rust test bodies and Lean builds were not re-run for these documentation-only revisions.

## 15. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-06-19 | The swap circuit design is written. | `docs/specs/asset-orchard-swap-circuit-design-v2.md` |
| 2026-07-12 | The circuit's Poseidon is replaced by the `Pow5Chip`. The older keys become replay-only. | `3218ec53f` |
| 2026-07-17 | `crates/privacy` reaches its current form. | `11839c14f` |
| 2026-11-26 | Pre-fix snapshot of `crates/privacy_orchard`. | `b121df606` |
| 2026-12-02 | The Lean package is renamed to `debug-shielded-pool` and states that it does not cover Orchard. | `ab3c88c2d` |
| 2026-12-02 | This spec is written from the code. It replaces the design document as the spec of the `orchard` component. | this document, v1 (`b398c820a`) |
| 2026-12-03 | Deposit commitment check (`commitment_opening`) and disclosed-egress policy check (G14) merge behind `orchard_ingress_binding_v1_activation_height`; live from block 2263 on `postfiat-wan-devnet-2`. | PR `#482` (`3ce49ad0a`) |
| 2026-12-03 | Two under-constrained circuit gates (`q_range`, `q_accumulate`) and Pallas 255-bit canonicity (G5) are fixed behind `asset_orchard_sound_circuits_v1_activation_height` (swap `v5`, private egress `v3`); live from block 2264 on `postfiat-wan-devnet-2`. | PR `#497` (`e1bdf889e`) |
| 2026-12-04 | Client hardening across activation heights (local atomic assembly, `pftl_swapd` cache reconciliation, gateway preflight/readiness/409, SDK swap validation) merges on `public/main`. | PR `#519` (`d5aaa8317`) |
| 2026-12-05 | Review-fix updates aligned with `public/main` (`d5aaa8317`): removed historical ingress-gap worked wording; corrected replay matrix, ingress-v1 replay scope, archive allowlist maxima (596/597), executor/verifier check order and error wrapping, deposit/privacy/accounting/shared-surface qualifiers, gadget-vs-full-circuit test labels, two-checkout Section 14 instructions, and `#519` client note. | this update |
