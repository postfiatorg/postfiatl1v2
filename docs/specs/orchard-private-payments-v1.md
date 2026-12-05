# Orchard private payments specification v1.1

Asset-Orchard turns a public asset burn into a note. Each note commits to one asset, one amount and its owner’s spending authority. The chain stores the commitment and encrypted output. A spend publishes a nullifier, a value the node accepts only once. A swap exchanges two whole notes. A primary issue or redemption exchanges one settlement or NAVCoin note for the other.

| Action | What the node checks | What commits together |
| --- | --- | --- |
| Deposit (R19–R20) | Signed public burn, asset, amount, opening at H and fresh commitment | Burn, new note and credit to that asset’s pool balance |
| Swap (R3–R18) | Proof generation at S, two owners’ signatures, governed price, anchor, fresh nullifiers and outputs | Two spent notes and two new notes; per-asset balances stay the same |
| Private withdrawal (R13, R15, R17, R20–R22) | One-note proof at S, signature, bound recipient and amount, governed policy and available balance | Spent note, pool debit and public credit |
| Disclosed withdrawal (R15, R20, R22–R23) | Published opening, signature, recorded note, governed policy from H and available balance | Spent note, pool debit and public credit |
| Primary issue or redemption (R13, R15–R17, R20, R24) | Two one-note proofs at S, signed route, epochs, policy, price, expiry and certified output | Input spend, new output, both pool balances and public-ledger effects |

A failed action commits none of its effects. In an atomic batch, a failure rolls back the entire batch. All five paths are subject to the pause rule (R25).

This specification describes the implementation pinned at commit [`cd480946c5ea48a96d1ca20aafbcfe77341dc210`](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210). Code and test references below point into that tree. The map and debug formal package live on the manifest branch.

## Which rules are in force

The repository records that `postfiat-wan-devnet-2` activated the deposit-opening and disclosed-withdrawal policy rule (H) at block **2263** and the corrected proof circuits (S) at block **2264** on 3 December 2026. The 4 December handoff identifies validator release `train-a-r10` on six validators and records replay through block 2259 plus a separate rehearsal. No live deposit, swap or private withdrawal under the new rules is recorded there or in a later receipt identified in the pinned tree. It predates #519 and therefore does not establish deployment of those client changes.

[Devnet-2 rollout and exercise record](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/handoffs/2026-12-04___claude__orchard_fixes_in_force_on_the_live_chain_and_validators_on_train_a_r10.md#L26)

The pinned repository records no H or S for another deployed chain, including mainnet. Local fixtures set their own heights. On 23 November all six validators had public shielded submission disabled. [Network status record](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/status/network-status.md#L245)

## Repairs merged to main and where the spec states them

Before H, a deposit could enter without a checked link between the burn and its new note. Before S, two circuit gates lacked constraints between consecutive accumulator rows. H binds new deposits to public value. S enforces the intended range and commitment checks on new proofs. Earlier notes remain in the tree. The register covers 20 November through 5 December 2026.

<details markdown="1">
<summary>Show changes, rules, activation heights, source lines and tests</summary>

| Change | What the rule requires | Activation | Code on main | Test or record |
| --- | --- | --- | --- | --- |
| [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) | R19. Recompute the deposit commitment from the burned asset and amount. R29. Build new deposits with fresh note material. | H = 2263. Seed generation is independent. | `orchard_policy_actions.rs:3606,1051` | `asset_orchard_ingress_binding_tests.rs:276,1968` |
| [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) | R22–R23. Apply governed exit policy to disclosed withdrawals. | H = 2263 | `execution_actions.rs:4855,4904` | `asset_orchard_ingress_binding_tests.rs:873` |
| [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | R3, R7–R8. Bind each range and message-piece accumulator across rows. Enforce field canonicity and zero fee/padding cells. | S = 2264 | `asset_orchard_circuit.rs:1179,1200` · `asset_orchard_sinsemilla.rs:103` | `asset_orchard_soundness_review_tests.rs:186,880,1290,1370` |
| [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | R13, R21, R24. Select v5 swaps and v3 one-note proofs by including height. Check both primary proofs. | S = 2264 | `verify.rs:836,1174` | `asset_orchard_sound_circuits_cutover_tests.rs:447,1685` |
| [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) · [#489](https://github.com/postfiatorg/postfiatl1v2/pull/489) · [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | R30. Accept only a still-future height. Replay the previous governance state when checking supersessions and rollbacks. | H and S separately | `core_chain.rs:458` · `shielded_bridge_governance.rs:1957` · `execution_actions.rs:3843` | `asset_orchard_ingress_binding_tests.rs:1101` · `asset_orchard_sound_circuits_cutover_tests.rs:2668` · `governance_amendment_replay_tests.rs:611` |
| [#491](https://github.com/postfiatorg/postfiatl1v2/pull/491) · [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | R31. The status summary agrees with the store. Prepare keys for the generation due next. | Tip for status. Next block for proving. | `rpc_read_summary.rs:254` · `asset_orchard_local_service.rs:654` | `rpc_read_summary_commit_tests.rs:654,711` · `asset_orchard_sound_circuits_cutover_tests.rs:1510` |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | R32. Validate all proofs in local atomic batches. Rebind cached deposits, discard stale proof responses and preserve earlier note files. | Next block under H and S | `shielded_batch_actions.rs:271,337` · `asset_orchard_local_service.rs:1546` | `asset_orchard_sound_circuits_cutover_tests.rs:372` · `pftl_swapd.rs:3888` |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | R33. After re-proving, only the certified primary output can be spendable or egressed. Recover from the durable prepared batch. | Client rule. No new height. | `pftl_swapd.rs:1063,1198` | `pftl_swapd.rs:3441,3446,3451` |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | R34–R35. Reconcile ambiguous receipts. Validate local prover readiness and SDK file inputs against the applicable generation. | Next block under H and S | `private-actions.js:240,537` · `navswap-shielded.js:1110` (client retry) · `rpc_sdk/src/main.rs:645` | `test_private_actions.js` · `shielded-navswap.test.js:385` · `rpc_sdk/src/main.rs:4285` |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | R36. Verify the vendored manifest and lockfile. Honor the master and component prewarm switches. | Build and startup. No height. | verify-vendored-halo2:34,60 · `transport_cli.rs:746` | test-verify-vendored-halo2 · `transport_cli.rs:821` |
| [#501](https://github.com/postfiatorg/postfiatl1v2/pull/501) | R13, R19. Record when the two rules became binding. No new consensus behavior. | H = 2263. S = 2264. | `orchard_policy_actions.rs:3606` · `verify.rs:836` | [Rollout record](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/handoffs/2026-12-04___claude__orchard_fixes_in_force_on_the_live_chain_and_validators_on_train_a_r10.md#L26). Rehearsal only for the three actions. |
| [#245](https://github.com/postfiatorg/postfiatl1v2/pull/245) · [#290](https://github.com/postfiatorg/postfiatl1v2/pull/290) · [#424](https://github.com/postfiatorg/postfiatl1v2/pull/424) | R37. Public reads, remote batch creation and submission have distinct permissions. A live block loop refuses new private submissions. | Runtime switches. No height. | `rpc_cli.rs:2618` · `private_action_rpc.rs:155,328` | test-rpc-method-inventory · `private_action_rpc.rs:733` |
| [21 Nov main-branch integration](https://github.com/postfiatorg/postfiatl1v2/commit/90c02da76) · [#374](https://github.com/postfiatorg/postfiatl1v2/pull/374) · [#522](https://github.com/postfiatorg/postfiatl1v2/pull/522) · [#528](https://github.com/postfiatorg/postfiatl1v2/pull/528) | R38. Include Orchard family balances in applicable bridge claims and carry them into pending-ledger simulation. | `orchard_aware_bridge_claim_activation_height`. No new cache gate. | `nav_vault_asset_execution.rs:2856` · `admission_snapshot.rs:305` | `archive_bridge_supply.rs:8` · `mempool_admission_pending_view.rs:701` |
| [#212](https://github.com/postfiatorg/postfiatl1v2/pull/212) · [#217](https://github.com/postfiatorg/postfiatl1v2/pull/217) · [#223](https://github.com/postfiatorg/postfiatl1v2/pull/223) · [#234](https://github.com/postfiatorg/postfiatl1v2/pull/234) · [#236](https://github.com/postfiatorg/postfiatl1v2/pull/236) | R20, R24, R38. Check Solana backing across the primary transition. Use second-release accounting at its own height. | 1841 and 1890 on matching devnet-2 genesis | `types/src/solana_exit.rs:20,52` · `orchard_state_application.rs:2131` | `tests/solana_exit.rs:1877,2237` |
| [#295](https://github.com/postfiatorg/postfiatl1v2/pull/295) · [#368](https://github.com/postfiatorg/postfiatl1v2/pull/368) | R39. Apply issued-asset eligibility on entry and exit. Floor the private redemption base value under the new rounding rule. | `asset_gate_v1_activation_height` and `navcoin_vault_safety_v1_activation_height` | `issued_asset_ledger_helpers.rs:791,844` · `nav_vault_asset_execution.rs:5631` | `train_a_regression_tests.rs:282` · `test-navcoin-private-redeem-output.py:26` |
| [21 Nov main-branch integration](https://github.com/postfiatorg/postfiatl1v2/commit/90c02da76) | R41. Require public redemption on opted-in B23 facilities. R37. Check local proposer status before dispatch. | Route opt-in and runtime status | `nav_vault_asset_execution.rs:5568` · `private_action_rpc.rs:387` | `b23_facility_revision3_tests.rs:397`. No separate proposer test identified. |
| [#280](https://github.com/postfiatorg/postfiatl1v2/pull/280) · [#299](https://github.com/postfiatorg/postfiatl1v2/pull/299) | R40. Keep the post-quantum (PQ) pool separate. Migration uses two approved transfers through a public account. #280 also adds a value-only proving benchmark. | No new Orchard height | `orchard_policy_actions.rs:3321` · `pq_browser.py:100` | `pq_browser_merge.rs:7` · `orchard_proving_and_batch_budget.rs:54` (benchmark only) |
| [#204](https://github.com/postfiatorg/postfiatl1v2/pull/204) · [#304](https://github.com/postfiatorg/postfiatl1v2/pull/304) | Record secret-buffer limits and split out the Orchard node CI job. These changes add no payment rule. | Documentation and CI | `asset_orchard_note_encryption.rs:39` · `rust-ci.yml:134` | `orchard-secret-zeroization-followups.md` · `rust-ci.yml:172` |
| [Pool report](https://github.com/postfiatorg/postfiatl1v2/commit/2eeae67c1) · [Submission record](https://github.com/postfiatorg/postfiatl1v2/commit/17a4221a3) · [#247](https://github.com/postfiatorg/postfiatl1v2/pull/247) | Document public counters, privacy limits and the November admission switch. | Dated observation | `orchard_state_application.rs:1270` | `network-status.md:244`. No new test. |

</details>

## Terms

- **NAVCoin:** the issued asset of a governed net-asset-value route.
- **Ingress:** a public asset burn that creates a private note.
- **Egress:** a private or disclosed note withdrawal to a public account.
- **Primary:** a NAVCoin issue or redemption action that spends one note and proves one new note.
- **Route:** the governed configuration for a NAVCoin issue or redemption.
- **Epoch:** a numbered governance or pricing period.
- **Reserve packet:** the governed data packet supporting an at-NAV price.
- **Band:** the maximum permitted difference, in basis points, between a claimed and governed price.
- **FX fix:** a recorded negotiated rate with an asset pair, validity window and fill limit.
- **Atomic batch:** a certified group whose state changes either all commit or all fail.
- **B23:** a NAVCoin facility that records a management credit on public redemption.
- **PQ:** the separate post-quantum payment pool.
- **Turnstile:** public-value accounting for value entering or leaving the upstream Orchard pool.
- **Recorded circuit ID:** the generation-specific identifier signed by an action.
- **Proof-context label:** a stable circuit label inside the public instance. It can remain unchanged across proof generations.
- **H:** `orchard_ingress_binding_v1_activation_height`.
- **S:** `asset_orchard_sound_circuits_v1_activation_height`.

## Activation and version selection

An activation at height N applies starting with block N. Replay uses the action’s original including height.

H and S are independent:

- **H** makes an ingress-v2 opening mandatory and enables the governed-policy check for disclosed withdrawals.
- **S** selects the corrected swap and one-note proof generations.
- Neither activation reopens or revalues notes already accepted into the tree.

### Deposit opening at H

| H state and including height | Opening requirement |
| --- | --- |
| H unset | An attached opening is refused. |
| H set, height < H | The opening may be omitted. If supplied, it must verify. |
| Height ≥ H | The opening must be present and verify. |

### Proof generation at S

The private-primary entry applies to both its input-spend and output-validity proofs.

| Including height and execution mode | Swap | Private withdrawal | Private primary |
| --- | --- | --- | --- |
| S unset or height < S, ordinary execution | v4 | v2 | v2 + v2 |
| S unset or height < S, archive replay | v3 or v4 | v1 or v2 | v2 + v2 |
| Height ≥ S, ordinary execution, catch-up or replay | v5 | v3 | v3 + v3 |

On the recorded devnet-2 schedule, a wallet at tip 2262 builds for block 2263. Its deposit requires an opening, while its swap still uses v4. At tip 2263 it builds for block 2264 and must use swap v5. A cached private-primary response for the older generation is not reusable.

“MUST” and “MUST NOT” describe acceptance boundaries. A cited test is representative local evidence, not live-chain evidence. A dagger marks a test that requires an explicit ignored-test run.

## Constructing notes and identifiers

### R1 — Asset tag

A node MUST compute the asset tag with the asset-tag encoding under “Asset tag”. It MUST reject a zero limb pair and noncanonical asset text.

- **Code:** [`asset_orchard.rs:2136`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2136)
- **Test:** [`asset_tag_uses_first_256_bits_and_rejects_noncanonical_text`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5137)

### R2 — Pool domain

An action MUST bind chain ID, the 32-byte genesis adapter, protocol version, pool ID and note version. Both text fields use four-byte little-endian length prefixes. The action domain MUST equal the node’s local domain.

- **Code:** [`asset_orchard.rs:2322`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2322); [`verify.rs:787`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L787)
- **Test:** [`pool_domain_binds_chain_genesis_protocol_pool_and_note_version`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5154)

### R3 — Note commitment

A note commitment MUST use Sinsemilla under `postfiat.asset_orchard.note_commit.v1` with blinding `rcm`. Its x-coordinate is `cmx`.

The message order and widths are:

```text
pool_domain: 255
asset_tag.lo: 128
asset_tag.hi: 128
g_d: 256
pk_d: 256
value: 64
rho: 255
psi: 255
```

The host MUST reject zero value, zero blinding and identity points. From S, the circuit MUST bind consecutive bit and message-piece accumulator rows, require the first sum to be zero, and require each 255-bit field encoding to be below the Pallas modulus.

- **Code:** [`asset_orchard.rs:3920`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L3920); [`asset_orchard_sinsemilla.rs:103`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_sinsemilla.rs#L103); [`asset_orchard_circuit.rs:1179`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1179)
- **Test:** [`asset_note_commitment_binds_pool_asset_value_and_points`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5256)

The reference wallet derives note randomness from a 32-byte seed. For `psi` and `rcm` the message is `rseed || field_enc(rho)`. Hash it to a base element under `postfiat.asset_orchard.rseed.psi.v1` and to a nonzero scalar under `postfiat.asset_orchard.rseed.rcm.v1`. Scalar hashing follows the pool-domain counter scheme with the raw domain `postfiat.hash_to_pallas_scalar.v1` and accepts the first canonical nonzero scalar. The wallet derives `rseed` as the first 32 bytes of SHA3-512 over raw ASCII `postfiat.asset_orchard.derive_bytes.v1`, `L("postfiat.asset_orchard.wallet_note.rseed.v1")` and `L(seed)`. See `asset_orchard.rs:709,839,2374,2384`.

### R4 — Nullifier

A spend MUST publish the first Poseidon output under `postfiat.asset_orchard.nullifier.v1` over:

```text
note_version_constant,
pool_domain,
nk,
rho,
psi,
cmx
```

The same note therefore has the same nullifier in every attempted spend.

- **Code:** [`asset_orchard.rs:2426`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2426)
- **Test:** [`asset_nullifier_and_output_rho_are_domain_separated`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5217)

## Proving and authorizing a swap

### R5 — Membership

Each input MUST provide a depth-32 Orchard Merkle path from its commitment to the public anchor.

- **Code:** [`asset_orchard_circuit.rs:2040`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2040)
- **Test:** [`swap_circuit_rejects_wrong_merkle_path`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1454) †

### R6 — Spend authority

Each input MUST satisfy:

```text
rk = ak + [alpha]SpendAuthG
pk_d = [CommitIvk(ak, nk, rivk)]g_d
```

The nullifier key MUST be the key used by R4. The node MUST verify the R12 signature under `rk`.

- **Code:** [`asset_orchard_circuit.rs:1869`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1869)
- **Test:** [`swap_circuit_rejects_wrong_spend_authority_relation`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1530) †

### R7 — Whole-note conservation

One private selector bit chooses the order of the two outputs. Each output MUST preserve one complete input triple: both asset-tag limbs and its value.

Values MUST be in `[1, 2⁶⁴−1]`. Each tag limb MUST fit 128 bits, and the limb pair MUST be nonzero. From S, swap v5 MUST bind those range checks.

- **Code:** [`asset_orchard_circuit.rs:1101`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1101)
- **Test:** [`conservation_core_rejects_split_private_swap_selectors`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1044)

### R8 — Floor-rounded price

In base–quote order:

```text
q = floor(b × n / d)
r = b × n − q × d
```

The circuit MUST require:

- the R7 value bounds;
- `r` to fit an unsigned 32-bit integer;
- `d − r − 1` to fit an unsigned 32-bit integer.

For a representable pair, the remainder constraint always holds when `d ≤ 2³²`, depends on `r` above that, and cannot hold when `d > 2³³−1`.

- **Code:** [`asset_orchard_circuit.rs:1224`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1224); [`asset_orchard_circuit.rs:2411`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2411)
- **Test:** [`pricing_binding_accepts_deterministic_floor_rounding`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L878)

### R9 — Output randomness

For output index `j`, derive `rho` from the first Poseidon output under `postfiat.asset_orchard.output_rho.v1` over:

```text
pool_domain,
anchor,
nullifier[0],
nullifier[1],
rk[0].x,
rk[0].y,
rk[1].x,
rk[1].y,
j
```

- **Code:** [`asset_orchard.rs:2498`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2498)
- **Test:** [`production_helpers_encoded_note_point_and_output_rho_reject_tampered_witnesses`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs#L2729)

### R10 — Distinctness and fee

A swap MUST have:

- distinct input nullifiers;
- distinct output commitments;
- a zero proof fee.

Both host and circuit MUST check these conditions. Public ingress fees remain ordinary public transaction fees.

- **Code:** [`asset_orchard_circuit.rs:1214`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1214); [`asset_orchard.rs:1300`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L1300)
- **Test:** [`conservation_core_rejects_duplicate_public_nullifiers_and_outputs`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1163)

### R11 — Action binding

The circuit MUST bind the two Poseidon outputs of the 32-field action-hash sequence to instance rows 26 and 27. The host MUST recompute and compare the same hash.

- **Code:** [`asset_orchard_circuit.rs:2240`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2240); [`asset_orchard.rs:2703`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2703)
- **Test:** [`h_action_and_swap_binding_hash_are_consistent`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5276)

### R12 — Spend signatures

Both randomized verification keys MUST verify RedPallas signatures over the swap SHA3-256 signature hash. The preimage MUST follow “Swap spend signature” under “Signature preimages” and bind the recorded circuit ID, domain, public data, raw ciphertexts, accounting records and swap binding.

- **Code:** [`asset_orchard.rs:1442`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L1442); [`asset_orchard.rs:3273`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L3273)
- **Test:** [`asset_orchard_spend_authorizations_verify_and_bind_h_sig`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5379)

### R13 — Verifying-key generation

The node MUST select the proof generation from the S table for the action’s including height and execution mode. It MUST load the pinned verifying-key artifact and validate cached metadata before verification.

A primary action MUST use the required generation for both proofs. A correctly encoded proof for another generation MUST be rejected.

- **Code:** [`verify.rs:836`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L836); [`verify.rs:1174`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1174)
- **Test:** [`asset_orchard_sound_circuits_activation_gates_swap_egress_and_primary_live_and_replay_identically`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L447)

### R14 — Governed price

The claim MUST match the governed asset pair, epoch, reserve packet and band. For claimed ratio `n/d`, governed ratio `N/D` and band `band_bps`, require checked unsigned-128-bit evaluation of:

```text
abs(nD − Nd) × 10,000 ≤ Nd × band_bps
```

The action MUST also satisfy either the at-NAV or negotiated-price policy described below.

- **Code:** [`verify.rs:427`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L427); [`execution_actions.rs:5511`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L5511)
- **Test:** [`pricing_policy_is_provenance_neutral_and_fails_closed_on_band_epoch_packet`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L3488)

### R15 — No double spend

The node MUST reject a nullifier already recorded in the pool or repeated within the action. It MUST append nullifiers only if the complete state transition succeeds.

- **Code:** [`orchard_state_application.rs:994,1038`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L994); [`orchard_state_application.rs:1591`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1591); [`orchard_state_application.rs:1787`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1787); [`orchard_state_application.rs:2037`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2037)
- **Test:** [`asset_orchard_ingress_and_disclosed_egress_round_trip_issued_asset`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_issued_tests.rs#L290)
- **Evidence limit:** the cited test reaches disclosed egress but does not cover duplicate-nullifier replay for every spend path.

### R16 — Fresh output commitments

Every new output commitment MUST be absent from the pool. Private and disclosed egress create no note. R10 separately checks duplicate outputs within one swap.

- **Code:** [`orchard_state_application.rs:1001,1050`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1001); [`orchard_state_application.rs:1438`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1438); [`orchard_state_application.rs:2046`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2046)
- **Test evidence:** no direct state-level regression using fresh nullifiers was identified.

### R17 — Retained anchor

The anchor MUST be in the pool’s retained-root history. If no history exists, use the current root, or the empty root when the pool has no outputs. The implementation does not prune this history.

- **Code:** [`orchard_state_application.rs:2245`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2245)
- **Test:** [`six_validators_refuse_pricing_rule_and_stale_anchor_swaps`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/main_parts/tests/private_action_pricing_six_validator_tests.rs#L93) †

### R18 — Public accounting records

Each of the two input and two output records MUST contain:

- a 32-byte lowercase-hex output commitment;
- a valid value-commitment point.

References MUST be distinct within the input set and within the output set. Output references MUST match the proof outputs. Input and output value-commitment point sums MUST agree.

R7 proves private value conservation. These records do **not** authenticate the claimed input references.

- **Code:** [`asset_orchard.rs:1532`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L1532); [`orchard_state_application.rs:1139`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1139)
- **Test:** [`asset_orchard_swap_accounting_rejects_per_asset_total_change_even_if_verified`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/helpers_orchard_transfer_escrow.rs#L2569)

## Applying deposits, withdrawals and primary actions

### R19 — Bound deposit

A signed public burn MUST spend exactly the declared asset and amount. The same transition MUST append the commitment and ciphertext and credit the pool balance.

Ingress v2 follows the H table. Its opening contains:

```text
g_d, pk_d, rho, psi, rcm
```

`g_d` and `pk_d` MUST be canonical nonidentity points. `rho` and `psi` MUST be canonical field elements. `rcm` MUST be a nonzero scalar. The node MUST recompute the commitment using the local pool domain, the burned asset’s R1 tag and the burned amount.

- **Code:** [`orchard_policy_actions.rs:3542`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3542); [`orchard_policy_actions.rs:3606`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3606); [`orchard_state_application.rs:1401`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1401)
- **Test:** [`asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L276)

### R20 — Per-asset balance

For each asset:

- ingress and primary output increase `ingress_total` and `live_total`;
- egress and primary input increase `egress_total` and decrease `live_total`;
- a swap does not change these counters;
- an underfunded debit MUST fail.

The invariant is:

```text
live_total = ingress_total − egress_total
```

- **Code:** [`orchard_state_application.rs:1270`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1270); [`orchard_state_application.rs:1316`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1316)
- **Test:** [`debit_asset_orchard_balance_enforces_per_asset_accounting_and_underflow`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L1726)

### R21 — Private withdrawal

A private withdrawal MUST:

1. prove R3–R6 for one note;
2. expose the asset tag and amount;
3. bind the tag to the public asset ID;
4. bind the domain, recorded circuit ID, recipient, amount, fee, policy and disclosure hash;
5. satisfy R22;
6. use a retained anchor and fresh nullifier;
7. commit the public credit and pool debit atomically.

Its public instance is the 13-row one-note instance. Its spend signature uses the private-withdrawal preimage under “Signature preimages”.

- **Code:** [`verify.rs:1143`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1143); [`asset_orchard.rs:2953`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2953); [`orchard_state_application.rs:1650`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1650)
- **Test:** [`production_private_egress_full_witness_negative_mock_prover_cases`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs#L2934)

### R22 — Withdrawal policy

All ordinary ownership, signature, nullifier, balance and state checks apply regardless of this policy table.

| Withdrawal form | Effective asset policy record? | Global registry active? | Including height | Policy result |
| --- | ---: | ---: | ---: | --- |
| Private | Yes | Either | Any | Require exact policy ID and disclosure hash. |
| Private | No | Yes | Any | Refuse. |
| Private | No | No | Any | No policy refusal. |
| Disclosed | Yes | Either | H unset or height < H | Skip the governed-policy check. |
| Disclosed | Yes | Either | Height ≥ H | Refuse because disclosed egress carries no policy ID or disclosure hash. |
| Disclosed | No | Yes | H unset or height < H | Skip the governed-policy check. |
| Disclosed | No | Yes | Height ≥ H | Refuse. |
| Disclosed | No | No | Any | No policy refusal. |

“Effective” means the record’s effective height has been reached.

- **Code:** [`execution_actions.rs:4855`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4855); [`execution_actions.rs:4904`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4904)
- **Tests:** [`asset_orchard_egress_policy_is_enforced_from_the_record_effective_height`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_egress_policy_tests.rs#L96) (asset policy) and [`asset_orchard_disclosed_egress_runs_governed_policy_check_after_activation`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L873) (H)

### R23 — Disclosed withdrawal

A disclosed withdrawal MUST recompute the commitment, nullifier, diversified key and randomized verification key from the disclosed note data. It MUST verify the spend signature, locate the typed output in the pool, and apply R15, R20 and the R22 decision table.

This path proves ownership by opening the note. It uses no Merkle proof.

- **Code:** [`asset_orchard.rs:3726`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L3726); [`orchard_state_application.rs:1545`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1545)
- **Test:** [`disclosed_egress_authorization_verifies_and_binds_recipient`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5406)

### R24 — Private primary issue or redemption

A private primary action MUST contain two one-note proofs:

1. an input proof for the paying note at its public tag and amount;
2. an output-validity proof for the new note at its public tag and amount, under a one-leaf anchor containing that commitment.

The signed action MUST bind the route, policy, epochs, amounts, expiry, output commitment, ciphertext and output-validity action. The route transition, spent nullifier, new output, both asset balances, and applicable bridge and global-supply checks MUST commit atomically.

- **Code:** [`verify.rs:1174`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1174); [`orchard_state_application.rs:1941`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1941)
- **Test:** [`private_primary_issue_builder_proves_exact_output_and_verifies_both_proofs`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L289) †

### R25 — Pause

Before atomic-batch activation, an atomic batch MUST fail at the activation check; pause evaluation is not reached.

After atomic-batch activation, `orchard_pool_paused` MUST refuse every shielded batch except an atomic batch containing only PQ payments. No rejected batch may mutate state.

- **Code:** [`execution_actions.rs:4127`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4127); [`execution_actions.rs:4241`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4241)
- **Test:** [`governance_pause_rejects_all_shielded_actions_before_mutation`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/helpers_orchard_transfer_escrow.rs#L4359)

### R26 — Historical actions

Cleartext mint and spend and Asset-Orchard ingress v1 are replay-only. The transcript-only swap verifier MUST always refuse new submissions. Exact devnet replay exceptions are limited to the qualified historical lists below.

- **Code:** [`execution_actions.rs:4300`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4300); [`execution_actions.rs:4428`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4428); [`verify.rs:1519`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1519)
- **Test:** [`legacy_cleartext_shielded_actions_are_historical_replay_only`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/helpers_orchard_transfer_escrow.rs#L4465)

### R27 — Debug-pool one-time spend

A debug note whose nullifier is recorded MUST NOT be spent or migrated again.

- **Code:** [`privacy/src/lib.rs:198`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L198); [`privacy/src/lib.rs:299`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L299)
- **Test:** [`mint_scan_disclose_and_spend`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L772)

### R28 — Debug-pool value conservation

Debug mint adds one note. Debug spend replaces it with a recipient note and optional change of equal total value. Migration removes that note’s value from the debug pool.

- **Code:** [`privacy/src/lib.rs:114`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L114); [`privacy/src/lib.rs:198`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L198); [`privacy/src/lib.rs:299`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L299)
- **Test:** [`rejects_bad_values`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L851)

## Building, retrying and submitting actions

### R29 — Fresh deposit material

Without an explicit note seed, the deposit builder MUST generate a fresh seed. With H unset it MUST omit the opening. Once H is known, it MUST include the opening even if the next block is below H; consensus accepts it in that window only when it verifies.

A retry of the same deposit MUST preserve its burn and note.

- **Code:** [`orchard_policy_actions.rs:1051,3606`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L1051)
- **Test:** [`asset_orchard_ingress_binding_tests.rs:276,1968`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L276)

### R30 — Scheduling H and S

An amendment for H or S MUST specify a positive height later than the amendment block. A paused amendment is invalid.

Governance may move a schedule to an earlier but still-future block. It MUST NOT move it later, remove it, or disable an activated rule. For H, use the earlier of the genesis setting and governed height when both exist. S comes from governance. Replay MUST evaluate supersessions and rollbacks against the governance state at the amendment.

- **Code:** [`core_chain.rs:458`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/core_chain.rs#L458); [`shielded_bridge_governance.rs:1957`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/shielded_bridge_governance.rs#L1957); [`execution_actions.rs:3843`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L3843)
- **Tests:** [`asset_orchard_ingress_binding_tests.rs:1101`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L1101); [`asset_orchard_sound_circuits_cutover_tests.rs:2668`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L2668); [`governance_amendment_replay_tests.rs:611`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/governance_amendment_replay_tests.rs#L611)

### R31 — Boundary reporting and key readiness

Status reports whether H and S are active at the committed tip. Readiness reports which rules and proof generations apply to the next block.

The status summary MUST agree with a direct store read. If an older summary lacks the circuit-height field, use the store. A local prover may prepare next-generation keys while serving the old generation and MUST retire old keys at cutover.

- **Code:** [`rpc_read_summary.rs:254`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/rpc_read_summary.rs#L254); [`asset_orchard_local_service.rs:654`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L654)
- **Tests:** [`rpc_read_summary_commit_tests.rs:654,711`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/rpc_read_summary_commit_tests.rs#L654); [`asset_orchard_sound_circuits_cutover_tests.rs:1510`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L1510)

### R32 — Batch assembly and retry

Both local atomic builders MUST validate, for the intended height:

- ingress opening requirements;
- swap circuit ID;
- private-egress circuit ID;
- inner and outer private-primary circuit IDs.

If a cached deposit now needs an opening, the builder MUST recover it from the retained original note, verify it and rebuild the batch ID. A cached primary response MUST match the required generation. Re-proving MUST preserve earlier note paths.

Before replacing a stale cached swap, the client MUST reconcile inclusion and explicitly finalize the old attempt. It may treat the old attempt as absent only after confirming that outcome.

- **Code:** [`shielded_batch_actions.rs:271,337`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/shielded_batch_actions.rs#L271); [`asset_orchard_local_service.rs:1546`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L1546)
- **Tests:** [`asset_orchard_sound_circuits_cutover_tests.rs:372`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L372); [`pftl_swapd.rs:3888`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L3888)

### R33 — Certified output selection

After certification, the wallet MUST match the primary output commitment in the certified batch to its note index. Only that output may become spendable, or be marked egressed when the same batch contains its private exit.

The wallet MUST discard outputs from superseded attempts. If it cannot identify the certified output, reconciliation MUST stop. Recovery MUST use the durable prepared batch. A prover response alone never makes a note spendable.

- **Code:** [`pftl_swapd.rs:1063,1198`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L1063)
- **Tests:** [`pftl_swapd.rs:3441,3446,3451`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L3441)

### R34 — Permanent gateway refusals

Before dispatch, the gateway MUST check required opening presence and circuit generation. Consensus remains responsible for checking opening contents.

If every configured source returns the same permanent Orchard refusal, return HTTP 409. Permanent codes are:

```text
asset_orchard_legacy_circuit_replay_only
asset_orchard_private_egress_legacy_circuit_replay_only
asset_orchard_ingress_v2_missing_commitment_opening
```

On retry, the client MUST check the receipt before classifying a request as stale. If a source reports an unknown or abandoned reservation, resend the originally reserved bytes so a node can check peer-confirmed inclusion.

- **Code:** [`private-actions.js:240,537`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/private-actions.js#L240); [`navswap-shielded.js:1110`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/navswap-shielded.js#L1110) (client retry)
- **Tests:** [`test_private_actions.js`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/test_private_actions.js); [`shielded-navswap.test.js:385`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.test.js#L385)

### R35 — Prover readiness

The client MUST compare the local prover’s schedule and active-at-next-height result with trusted RPC state. Different tips are acceptable only when both select the same generation for their respective next blocks and have the same effective S.

An upgraded prover MUST report valid IDs for swap, private egress and private primary and report no readiness error. A legacy prover may omit generation metadata only when trusted status confirms S is unset. Missing chain status means readiness is unverified.

The RPC SDK MUST validate a swap file locally against its height inputs before sending the original path to the server.

- **Code:** [`shielded-navswap.js:695,701`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.js#L695) (browser readiness) and [`rpc_sdk/src/main.rs:645`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/rpc_sdk/src/main.rs#L645)
- **Tests:** [`shielded-navswap.test.js:385`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.test.js#L385) (browser) and [`rpc_sdk/src/main.rs:4285`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/rpc_sdk/src/main.rs#L4285) (SDK)

### R36 — Dependency and startup checks

The build check MUST compare the vendored Halo2 file inventory and patch with pinned upstream code. It MUST also check the packaged Cargo manifest and lockfile.

Verifier prewarming is optional. Disabling the master switch skips both keys even when component switches are enabled. When the master switch is enabled, each component switch controls its own key.

- **Code:** [`verify-vendored-halo2:34,60`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/scripts/verify-vendored-halo2#L34); [`transport_cli.rs:746`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/transport_cli.rs#L746)
- **Tests:** `test-verify-vendored-halo2`; [`transport_cli.rs:821`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/transport_cli.rs#L821)

### R37 — RPC permissions

The public admission method accepts ingress v2, swap and private egress. Disclosed egress and private-primary actions use the batch executor. Remote batch creation requires a separate permission.

A live validator block loop MUST refuse `private_action_submit` before reserving anything, including submissions through the local RPC CLI. Receipt reads remain available when enabled. For a reserved action, the round service MUST verify local proposer status before dispatch.

- **Code:** [`rpc_cli.rs:2618`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/rpc_cli.rs#L2618); [`private_action_rpc.rs:155,328,387`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/private_action_rpc.rs#L155)
- **Tests:** `test-rpc-method-inventory`; [`private_action_rpc.rs:733`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/private_action_rpc.rs#L733)
- **Evidence limit:** no separate proposer-status regression was identified.

## Applying public-ledger constraints

### R38 — Bridge supply

From `orchard_aware_bridge_claim_activation_height`, the applicable bridge-claim supply check MUST add the issued family’s live Orchard balances to public supply before counting the new claim. Pending-transaction admission and fee quotes MUST retain this input when reusing the pending ledger.

For the matching devnet-2 chain and genesis, Solana exit accounting on private-primary transitions begins at height 1841. Its second accounting release begins at 1890. Test overrides do not schedule other chains.

- **Code:** [`nav_vault_asset_execution.rs:2856`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L2856); [`admission_snapshot.rs:305`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/admission_snapshot.rs#L305); [`types/src/solana_exit.rs:20,52`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/solana_exit.rs#L20); [`orchard_state_application.rs:2131`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2131)
- **Tests:** [`archive_bridge_supply.rs:8`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/archive_bridge_supply.rs#L8); [`mempool_admission_pending_view.rs:701`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/mempool_admission_pending_view.rs#L701); [`tests/solana_exit.rs:1877,2237`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/solana_exit.rs#L1877)

### R39 — Issued-asset entry, exit and rounding

From `asset_gate_v1_activation_height`, issued-asset rules MUST check the sender on shielded entry and govern credit to the public recipient on exit. Entry MUST NOT use a return-only exception.

For private NAVCoin redemption, `navcoin_vault_safety_v1_activation_height` changes base-value rounding from ceiling to floor. The later redemption multiplier still rounds down. The quote helper MUST refuse an inclusion window that crosses the rounding change.

These heights do not select an Orchard proof generation.

- **Code:** [`issued_asset_ledger_helpers.rs:791,844`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/issued_asset_ledger_helpers.rs#L791); [`nav_vault_asset_execution.rs:5631`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L5631)
- **Tests:** [`train_a_regression_tests.rs:282`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/train_a_regression_tests.rs#L282); [`test-navcoin-private-redeem-output.py:26`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/scripts/test-navcoin-private-redeem-output.py#L26)

### R40 — PQ pool separation

The PQ pool has a separate domain and ledger. An Orchard action MUST NOT select the PQ pool ID.

Supported migration consists of two approved transfers: withdraw Orchard value to a public account, then deposit it into PQ. The public intermediate leg is visible.

- **Code:** [`orchard_policy_actions.rs:3321`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3321); [`pq_browser.py:100`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/python/postfiat_rpc/pq_browser.py#L100)
- **Tests:** [`pq_browser_merge.rs:7`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/pq_browser_merge.rs#L7); [`orchard_proving_and_batch_budget.rs:54`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/examples/orchard_proving_and_batch_budget.rs#L54) is a benchmark only.

### R41 — B23 facility redemption

A route opted into a B23 facility MUST refuse private redemption with:

```text
pftl_uniswap_private_redemption_disabled
```

Redemption must use the facility’s public path so the management credit can be recorded. A route not opted into B23 follows its governed issue and redemption policy.

- **Code:** [`nav_vault_asset_execution.rs:5568`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L5568)
- **Test:** [`b23_facility_revision3_tests.rs:397`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/b23_facility_revision3_tests.rs#L397)

## At-NAV pricing

The base asset must match one NAV asset and the quote must match one registered settlement asset. The policy ratio is NAV per unit divided by 100,000,000, or by 1,000,000 before height 608.

From the governed pricing-enforcement height:

- the settlement asset must match the route;
- the mode must be `at_nav_with_band`;
- the finalized epoch must satisfy the governed age limit;
- R14 must pass.

## Negotiated pricing

The packet must identify one FX fix that:

- matches the asset pair;
- is active, unpaused and unexpired;
- has spare fill capacity;
- charges zero fee;
- has an active reservation for this swap binding.

An accepted swap consumes the reservation once. R14 still applies.

## Worked swap

For:

```text
base amount b = 1,000,000
price n/d = 101,234,567 / 100,000,000
```

the required quote is:

```text
q = 1,012,345
r = 67,000,000
d − r − 1 = 32,999,999
```

Both remainder terms fit 32 bits. A quote amount of 1,012,346 fails R8.

Against the governed ratio `101,234,567 / 100,000,000`, a claim of `101,500,000 / 100,000,000` differs by about 26.2 basis points. It passes a 50-basis-point band and fails a 25-basis-point band.

## Worked balance transition

An accepted ingress of 1,000 atoms raises that asset’s `live_total` by 1,000. Withdrawing the whole note lowers `live_total` by 1,000 and credits the public recipient.

A debit of 1,001 against a live balance of 1,000 fails R20. Another note worth 1,001 cannot be justified by the 1,000-atom ingress. No rounding or change output repairs the mismatch.

## Public information

| Action | Public record | Direct consequence |
| --- | --- | --- |
| Ingress | Sender, asset, amount, commitment and ciphertext; bound ingress also exposes `g_d, pk_d, rho, psi, rcm`. | The opening links that note commitment to the public burn. It omits the spend key, nullifier key and note seed. |
| Swap | Pair, ratio, mode, band, epoch, packet, nullifiers, randomized keys, accounting records, commitments and ciphertexts. | Amounts remain private unless inferred externally. The reference builder names inputs in base–quote order and places the quote output first. A known base amount determines both values. |
| Private egress | Recipient, asset, amount, nullifier, randomized key, anchor, policy ID and disclosure hash. | The opening remains private. Reuse of a nullifier already exposed by a primary output links the actions. |
| Disclosed egress | Opening, commitment, recipient, asset, amount, nullifier, `nk`, `rivk`, `ak`, `alpha`, `rk` and signature. | Anyone can verify the opened note. The action does not publish the spend signing key or seed. |
| Primary issue or redemption | Route, accounts, both assets and amounts, paying nullifier and new commitment. | The output-validity proof exposes the new note’s nullifier and randomized key, making its later spend linkable. |

The reference wallet derives spending material from one 32-byte seed. A party that constructs a note knows its spending material unless custody is separately controlled. The swap builder receives both input notes and their spend keys.

The chain validates ciphertext envelopes and action bindings but does not decrypt ciphertexts. A saved valid wallet note is sufficient to spend even if its on-chain ciphertext cannot be recovered. Proof verification does not establish successful encryption, ciphertext availability, exclusive seed custody, recipient control of address bits, or builder deletion of secret material.

Source references:

- [Output order](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_action_builders.rs#L2027)
- [Input references](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2261)
- [Note derivation](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L657)
- [Encryption and temporary buffers](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_note_encryption.rs#L39)

## Security assumptions

Consensus independently verifies submitted actions even when a wallet, prover or gateway supplies incorrect data. The value rules depend on:

- soundness of the pinned Halo2 circuits;
- collision resistance of the specified hashes and commitments;
- unforgeability of RedPallas signatures;
- correct execution of the atomic state transitions.

A proof alone never authorizes a state change. The node must also validate shape, domain, circuit generation, signatures, policy, anchor, nullifiers, commitments, balances and public-ledger effects.

Public counters bound withdrawals for each asset. They do not prove the total value of unopened historical notes. The repository contains no determination that the earlier circuit defect was or was not used.

No recorded third-party circuit audit or production Orchard refinement proof is part of this evidence. State-level regression coverage remains incomplete for R15 and R16.

## Pre-activation notes

Later activation does not reopen commitments already in the tree. An accepted ingress v1 or matching disclosed egress may establish the amount of that specific note. Reproducing counters and Merkle roots cannot determine the value of another unopened historical note. Private reconciliation requires saved notes or equivalent openings.

## Qualified archive replay

Two devnet-2 allowlists identify exact certified historical batches by chain ID, height and batch ID:

- 31 pre-pricing swaps at heights 17–596;
- 28 pre-repin private withdrawals at heights 82–597.

Replay applies historical state checks and relies on the existing certificate for proof validity. These exceptions grant no authority to new submissions.

- [Historical swap and egress lists](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/block_replay_wallet.rs#L666)
- [Exact-match conditions](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/block_replay_wallet.rs#L921)

## Upstream Orchard and debug pool

Upstream value-only Orchard bundles contain at most eight actions. Their verifier checks the proof, binding signature and spend signatures.

The turnstile records public value entering or leaving that pool. A bare deposit uses earlier turnstile funding. A funded deposit burns its own public funding and supplies its budget in the same state transition.

The debug pool contains cleartext notes. Debug mint and spend are archive-only on allowed test chains. Debug migration also requires an allowed chain. Devnet-2 is not on that list.

- [Upstream verifier](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1886)
- [Turnstile budget](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L140)
- [Funded deposit](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L723)
- [Debug chain gate](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/proofs/src/lib.rs#L186)

## Formal-model boundary

The debug Lean package contains 13 theorem statements for a hand-written debug-pool model. It covers one-time spending, monotonically recorded nullifiers, well-formed note IDs and aggregate conservation across debug spend, mint and migration.

It does not model per-asset sums, Rust partial-failure behavior, fixed-width overflow, cryptographic hashes or production Orchard. It has no refinement proof connecting the model to the Rust implementation.

## Common encodings

Unless stated otherwise:

- integers use fixed-width little-endian encoding;
- field elements and compressed nonidentity Pallas points use 32 bytes;
- `L(x)` means `u32_le(byte_length(x)) || x`;
- JSON hex fields are decoded only where the preimage calls for bytes; accounting references remain length-prefixed text;
- a ciphertext is an opaque encoded byte string to consensus and is limited to 4,096 bytes;
- a proof is limited to 1 MiB.

### Asset tag

R1 computes:

```text
SHA3-384(
    ASCII("postfiat.asset_orchard.asset_tag.v1") ||
    u32_le(len(asset_id_bytes)) ||
    asset_id_bytes
)
```

Bytes 0–15 and 16–31 are interpreted as little-endian 128-bit limbs. The pair must not be zero.

Complete example for asset ID `a651`:

```text
asset bytes:       61 36 35 31
length prefix:     04 00 00 00
SHA3-384 digest:   2a1b2c06b83e0e5de291d9e2ebc1189f
                   a3891a7c89864eb455ea4891a9523986
                   aa29c106d90668f25c20679c0afc6e14
tag.lo numeric:    9f18c1ebe2d991e25d0e3eb8062c1b2a
tag.hi numeric:    863952a99148ea55b44e86897c1a89a3
```

### Pool domain

The 32-byte genesis adapter is:

```text
SHA3-256(
    ASCII("postfiat.asset_orchard.chain_genesis_32.v1") ||
    u32_le(48) ||
    raw_genesis_hash_48
)
```

The pool-domain input is:

```text
L(chain_id) ||
genesis32 ||
u32_le(protocol_version) ||
L(pool_id) ||
u16_le(note_version)
```

Call this input `msg`. Set `dst` to the ASCII bytes of `postfiat.asset_orchard.pool_domain.v1`. Starting at counter 0, compute SHA3-512 over the raw ASCII domain `postfiat.hash_to_pallas_base.v1`, then `L(dst) || L(msg) || u32_le(counter)`. Read the first 32 digest bytes as a little-endian integer. Return the first candidate below the Pallas base modulus `40000000000000000000000000000000224698fc094cf91b992d30ed00000001`. See `asset_orchard.rs:4143,4187`.

For chain `postfiat-local`, 48 zero genesis bytes, pool `asset-orchard-v1` and both versions set to 1, the expected bytes are:

```text
genesis32   eed43546cd054af866d57e471c65f9710595f80869d17a346d6d03d0b0489d29
pool domain bbdc6b5c57a0c2c71d2d9fe6ea448cf01f561847e909ebb5d2f1a49eb7d4cf34
counter     1
```

### Poseidon convention

Use P128Pow5T3 over the Pallas base field, width 3 and rate 2, starting from zero. Absorb:

1. the field encoding of the hash name;
2. the field count;
3. the fields in order.

Pad an odd final rate block with one zero. The name constant is:

```text
HashToPallasBase("postfiat.asset_orchard.const.v1", name)
```

R4 uses `asset_orchard_note_version_1`. R11 uses `postfiat.asset_orchard.h_action.v1` and takes both rate outputs.

## Binding hashes and key derivation

### Shared primitives and literals

Use the length prefix, field encoding and SHA3-512 counter defined under “Pool domain”. Use FIPS SHA-3 for all SHA3 hashes.

`const_field(name) = HashToPallasBase("postfiat.asset_orchard.const.v1", ASCII(name))`.
`text_to_field(label,text) = HashToPallasBase(label, UTF8(text))`.
`bytes_to_field(label,bytes) = HashToPallasBase(label, bytes)`.

`Poseidon2` returns both fields under the Poseidon convention above.

Exact identifiers are:

| Kind | Literal |
| --- | --- |
| Pool | `asset-orchard-v1` |
| Proof system | `postfiat.privacy.asset-orchard-halo2.v1` |
| Swap schema | `postfiat-asset-orchard-swap-action-v2` |
| Disclosed-egress schema | `postfiat-asset-orchard-disclosed-egress-v1` |
| Private-egress schema | `postfiat-asset-orchard-private-egress-action-v1` |
| Primary issue schema | `postfiat-asset-orchard-private-primary-issue-action-v1` |
| Primary redemption schema | `postfiat-asset-orchard-private-primary-redeem-action-v1` |
| Swap circuit IDs | `asset_orchard.swap.pricing_bound.v3`, `.v4`, `.v5` |
| Private-egress and primary circuit IDs | `asset_orchard.private_egress.v1`, `.v2`, `.v3` |

The frozen proof-binding IDs are swap `.v3` and private-egress `.v1`, independently of the generation-specific recorded circuit ID signed by the action.

### Ciphertext and pricing commitments

For output index `i ∈ {0,1}`:

```text
digest = SHA3-384(
  ASCII("postfiat.asset_orchard.encrypted_output_hash.v1") ||
  u8(i) || L(raw_ciphertext)
)
```

The three fields are the little-endian `u128` values of `digest[0..16]`, `digest[16..32]`, and `digest[32..48]`.

The pricing-claim digest is:

```text
SHA3-384(
  ASCII("postfiat.asset_orchard.pricing_claim.v1") ||
  u64_le(nav_epoch) ||
  raw_48_bytes(reserve_packet_hash) ||
  u64_le(ratio_numerator) ||
  u64_le(ratio_denominator) ||
  L(UTF8(mode)) ||
  u16_le(band_bps) ||
  u128_le(base_asset_tag_lo) ||
  u128_le(base_asset_tag_hi) ||
  u128_le(quote_asset_tag_lo) ||
  u128_le(quote_asset_tag_hi)
)
```

Its three fields are consecutive little-endian 128-bit digest limbs. Epoch and ratio terms are nonzero; `mode` is `at_nav`, `at_nav_with_band`, or `negotiated`; `band_bps ≤ 10000`.

### Swap and private-egress action bindings

The swap action sequence is, in order:

```text
const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
const_field("circuit:asset_orchard.swap.pricing_bound.v3")
const_field("schema:postfiat-asset-orchard-swap-action-v2")
const_field("pool:asset-orchard-v1")
const_field("note_version:1")
swap_instance[0] ... swap_instance[25]
const_field("pricing_claim_version:1")
```

Apply `Poseidon2("postfiat.asset_orchard.h_action.v1", sequence)`. The two outputs occupy swap rows 26–27. The 64-byte swap-binding hash is `field_enc(output[0]) || field_enc(output[1])`.

The private-egress action-context sequence is:

```text
const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
const_field("circuit:asset_orchard.private_egress.v1")
const_field("schema:postfiat-asset-orchard-private-egress-action-v1")
const_field("pool:asset-orchard-v1")
const_field("note_version:1")
one_note_instance[0] ... one_note_instance[10]
```

Apply `Poseidon2("postfiat.asset_orchard.private_egress.h_action.v1", sequence)`. Its outputs are one-note rows 11–12; their concatenated field encodings form the 64-byte private-egress action-binding hash.

The private-egress exit-binding sequence is:

```text
const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
const_field("circuit:" || supported_recorded_circuit_id)
const_field("schema:postfiat-asset-orchard-private-egress-action-v1")
const_field("pool:" || pool_id)
const_field("note_version:1")
text_to_field("private_egress.chain_id", chain_id)
bytes_to_field("private_egress.genesis_hash", genesis32)
Base(protocol_version)
pool_domain
text_to_field("private_egress.to", recipient)
text_to_field("private_egress.asset_id", asset_id)
Base(amount)
Base(fee)
text_to_field("private_egress.policy_id", policy_id)
text_to_field("private_egress.disclosure_hash", disclosure_hash)
```

Apply `Poseidon2("postfiat.asset_orchard.private_egress.exit_binding.v1", sequence)`. Concatenate its two field encodings to obtain the 64-byte exit-binding hash used in rows 9–10 and the private-withdrawal signature.

### Private-primary output action and binding

`output_validity_action` is compact `serde_json::to_vec` output with this exact field order:

```text
version
schema
pool_id
proof_system_id
circuit_id
pool_domain
anchor
nullifier
randomized_verification_key
asset_tag_lo
asset_tag_hi
amount
fee
exit_binding_hash
proof
spend_authorization_signature
```

Consensus serializes the parsed action in declaration order without whitespace for this hash. The outer transport JSON may have different formatting. Each value uses its declared Rust serde representation; `asset_tag_lo` and `asset_tag_hi` use the hexadecimal `u128` serializer. The resulting complete JSON byte string, not a parsed or normalized object, is bound below and included length-prefixed in the signature preimage.

The primary binding contains these fields in exact order:

```text
1  const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
2  const_field("circuit:" || recorded_circuit_id)
3  const_field("schema:" || primary_schema)
4  const_field("pool:" || pool_id)
5  const_field("note_version:1")
6  text_to_field("private_primary_issue.chain_id", chain_id)
7  bytes_to_field("private_primary_issue.genesis_hash", genesis32)
8  Base(protocol_version)
9  pool_domain
10 text_to_field("private_primary_issue.route_id", route_id)
11 text_to_field("private_primary_issue.settlement_asset_id", settlement_asset_id)
12 text_to_field("private_primary_issue.native_nav_asset_id", native_nav_asset_id)
13 text_to_field("private_primary_issue.subscriber", subscriber)
14 text_to_field("private_primary_issue.ethereum_recipient", ethereum_recipient)
15 bytes_to_field("private_primary_issue.reservation_id", raw_48_bytes(reservation_id))
16 bytes_to_field("private_primary_issue.subscription_nonce", raw_32_bytes(subscription_nonce))
17 Base(route_epoch)
18 Base(policy_epoch)
19 bytes_to_field("private_primary_issue.policy_hash", raw_48_bytes(policy_hash))
20 Base(pricing_nav_epoch)
21 bytes_to_field("private_primary_issue.pricing_reserve_packet_hash",
                  raw_48_bytes(pricing_reserve_packet_hash))
22 Base(mint_amount_atoms)
23 Base(settlement_value_atoms)
24 Base(expires_at_height)
25 output_commitment
26 encrypted_output_hash[0]
27 encrypted_output_hash[1]
28 encrypted_output_hash[2]
29 Base(settlement_asset_tag_lo)
30 Base(settlement_asset_tag_hi)
31 Base(native_nav_asset_tag_lo)
32 Base(native_nav_asset_tag_hi)
33 bytes_to_field("private_primary_issue.output_validity_action",
                  compact_output_validity_action_json)
```

Compute the three ciphertext limbs at output index 0. Use `Poseidon2("postfiat.asset_orchard.private_primary_issue.binding.v1", fields)` for issue and `Poseidon2("postfiat.asset_orchard.private_primary_redeem.binding.v1", fields)` for redemption. The 64-byte expected binding is the two output field encodings in order.

### Disclosed-withdrawal authorization

The disclosed signature preimage is:

```text
ASCII("postfiat.asset_orchard.disclosed_egress.sighash.v1") ||
u16_le(1) ||
L("postfiat-asset-orchard-disclosed-egress-v1") ||
L(chain_id) || genesis32 || u32_le(protocol_version) ||
L(pool_id) || pool_domain ||
L(recipient) || L(asset_id) || u64_le(amount) ||
output_commitment || nullifier ||
compressed_ak || scalar_enc(alpha) || compressed_rk
```

Hash once with SHA3-256 and verify under `rk`.

### CommitIvk and accounting commitments

For nonidentity `ak`, let `ak_x` be its affine x-coordinate. Orchard `CommitIvk` is Sinsemilla `CommitDomain("z.cash:Orchard-CommitIvk").short_commit` over the first 255 little-endian bits of `ak_x`, followed by the first 255 little-endian bits of `nk`, with blinding scalar `rivk`. The result is `ivk`, and:

```text
pk_d = [ivk]g_d
```

For accounting tag `tag`, amount `v > 0`, and scalar blinding `r`:

```text
G_tag = PallasHashToCurve(
  "postfiat.asset_orchard.swap_accounting.value_commitment_g.v1",
  u128_le(tag.lo) || u128_le(tag.hi)
)
H = PallasHashToCurve(
  "postfiat.asset_orchard.swap_accounting.value_commitment_h.v1",
  ASCII("H")
)
ValueCommitment = [v]G_tag + [r]H
```


### Public interoperability example

These are encoding inputs. They do not describe a payment. Use the Orchard SpendAuth generator for all public points, pool domain 1, anchor 2, nullifiers 3 and 4, output commitments 5 and 6, and the single-byte ciphertexts ASCII A and B. Use the tag limbs (1, 2) and (3, 4), a unit price, epoch 1, a zero 48-byte reserve packet, mode `at_nav`, band 0 and fee 0. Amount and blinding for the value commitment are both 1. For CommitIvk use `ak = SpendAuthG`, `nk = rivk = 1`.

For the one-note example, use the first key, tag and nullifier with amount 1. For its exit binding, use chain `postfiat-local`, an all-zero 32-byte genesis adapter, protocol version 1, the v1 pool ID and v3 egress ID, recipient `alice`, asset `a651`, policy `default` and a disclosure hash of 96 ASCII zeros. The tag and asset ID are independent inputs to these individual functions. Compare the following lowercase hex bytes. Each long binding line is two consecutive field encodings.

```text
Pricing SHA3-384  ee55fbf5ad0c872f6dd49aba1e31d79b8a94c61d168a5843a94d324d828a10094a02fbebdbdf06ec60f2e144e47118dd
Swap binding      612a4fb5222f79ba8750e126325827e260e02229c4479409c915192071fc1d2ba23f128cd99c5af170de1c4e72c85a62608fb1a67ac80ea5dbc4cfabc6b4502f
Exit binding      bc6115dc743109a38d067e5dc7e28e3af01574c4d3ff78f3ca8219a0eab21f044fed4ed56213e88f1798a9f0b1237674bf7eae8536b5fa328587dd4b3cf24e33
One-note context  231c8d801fcebd1521ac969562809e8851f049a373982da41a5b770cb779b21ffe5b19caa87c6b99c2334219bbeb83fcb411398d83e36b80854a647196813626
Value commitment  1765db33559daf1dc818539992e572e729a214856bf2478cadb5c059435c7386
CommitIvk         9e2eae8b486e60a89e10fb4af2dc72be8c277c533afd93da8c66858ae0e57710
```

## Public proof instances

Both production circuits use Halo2 with `k = 15`.

### Swap instance: 28 rows

| Rows | Bound fields |
| --- | --- |
| 0–1 | Pool domain; anchor |
| 2–7 | Two nullifiers; then x and y for each randomized verification key |
| 8–15 | Two output commitments; then three 128-bit ciphertext-hash limbs for each output |
| 16–22 | Zero fee; two limbs for each public asset tag; price numerator; price denominator |
| 23–25 | Three pricing-claim-hash limbs |
| 26–27 | Two action-hash elements |

The R11 action hash absorbs exactly 32 fields: five proof-context constants, rows 0–25, and the pricing-claim version constant. The host and circuit must construct the same sequence. See `asset_orchard.rs:2774,4021`.

### One-note instance: 13 rows

| Row | Bound field |
| --- | --- |
| 0 | Pool domain |
| 1 | Anchor |
| 2 | Nullifier |
| 3 | Randomized verification key x-coordinate |
| 4 | Randomized verification key y-coordinate |
| 5 | Public asset-tag low limb |
| 6 | Public asset-tag high limb |
| 7 | Public amount |
| 8 | Fee |
| 9 | Exit-binding hash element 0 |
| 10 | Exit-binding hash element 1 |
| 11 | Action-context element 0 |
| 12 | Action-context element 1 |

Current implementation: `asset_orchard.rs:2679`.

The proof-context label remains stable where the public row shape is unchanged. Swap v5 retains `circuit:asset_orchard.swap.pricing_bound.v3`. Private-withdrawal v3 retains `circuit:asset_orchard.private_egress.v1`. The signed recorded circuit ID remains generation-specific.

## Signature preimages

### Swap spend signature

Hash the following concatenation once with SHA3-256:

1. Raw ASCII `postfiat.asset_orchard.swap.sighash.v1`, `u16_le(1)`, `L(chain_id)`, `genesis32`, `u32_le(protocol_version)`.
2. `L(pool_id)`, `L(proof_system_id)`, `L(recorded_circuit_id)`, `L(action_schema)`.
3. Pool domain, anchor, both nullifiers, both compressed randomized keys, both output commitments.
4. `L(first_raw_ciphertext)`, `L(second_raw_ciphertext)`.
5. Two input accounting records, then two output accounting records. Each record is `L(output_commitment_hex_text) || L(value_commitment_hex_text)`.
6. Raw 64-byte swap-binding hash and `u64_le(fee)`. The fee must be zero.

Current implementation: `asset_orchard.rs:3273`.

### Private-withdrawal spend signature

Hash the following concatenation once with SHA3-256:

1. Raw ASCII `postfiat.asset_orchard.private_egress.sighash.v1`.
2. `u16_le(1)`.
3. `L(ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA_V1)`.
4. `L(chain_id)`, `genesis32`, `u32_le(protocol_version)`.
5. `L(pool_id)`, `L(ASSET_ORCHARD_PROOF_SYSTEM_ID_V1)`, `L(supported recorded circuit ID)`.
6. Pool domain, anchor.
7. `L(recipient)`, `L(asset_id)`, `u64_le(amount)`, `u64_le(fee)`.
8. `L(policy_id)`, `L(disclosure_hash)`.
9. Nullifier and compressed randomized verification key.
10. `u128_le(asset_tag_lo)`, `u128_le(asset_tag_hi)`.
11. Raw exit-binding hash.

Verify under the public randomized verification key. See `asset_orchard.rs:3366`.

### Private-primary spend signature

Use the ASCII domain `postfiat.asset_orchard.private_primary_redeem.sighash.v1` for redemption or `postfiat.asset_orchard.private_primary_issue.sighash.v1` for issue. Hash this concatenation once with SHA3-256:

1. Selected domain and `u16_le(1)`.
2. `L(action_schema)`, `L(chain_id)`, `genesis32`, `u32_le(protocol_version)`.
3. `L(pool_id)`, `L(proof_system_id)`, `L(recorded_circuit_id)`.
4. Pool domain, anchor, nullifier and compressed randomized verification key.
5. `L(route_id)`, `L(settlement_asset_id)`, `L(native_nav_asset_id)`.
6. `L(subscriber)`, `L(ethereum_recipient)`, `L(reservation_id)`, `L(subscription_nonce)`.
7. `u64_le(route_epoch)`, `u64_le(policy_epoch)`, `L(policy_hash)`.
8. `u64_le(pricing_nav_epoch)`, `L(pricing_reserve_packet_hash)`.
9. `u64_le(mint_amount_atoms)`, `u64_le(settlement_value_atoms)`, `u64_le(expires_at_height)`.
10. Output commitment.
11. `L(encrypted_output)`, `L(output_validity_action)`.
12. Settlement asset-tag low and high limbs, then native NAV asset-tag low and high limbs, each as little-endian 128-bit integers.
13. Raw expected binding.

The encrypted output contributes decoded bytes. The output-validity action contributes its compact Rust `serde_json::to_vec` serialization, including the defined field order. See `asset_orchard.rs:3425`.

## Evidence for this revision

Use the named main commit for implementation tests. The specification branch `superstructure/manifests` contains the component checker and the debug Lean package. Earlier code on that branch can return success from a Cargo filter with **zero matching tests**. Check the reported count.

| Evidence | Where to check it |
| --- | --- |
| Deposit and disclosed-exit boundary | `cargo test -p postfiat-node --lib asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before` and `cargo test -p postfiat-node --lib asset_orchard_disclosed_egress_runs_governed_policy_check_after_activation` |
| Gate constraints and cutover | `cargo test -p postfiat-privacy-orchard --lib soundness_review_tests` and `cargo test --release -p postfiat-node --lib asset_orchard_sound_circuits_cutover_tests` |
| Full primary proof, explicitly enabled | `cargo test --release -p postfiat-privacy-orchard --lib private_primary_issue_builder_proves_exact_output_and_verifies_both_proofs -- --ignored` |
| Wallet readiness and the two activation boundaries | `node --test wallet-web/src/lib/shielded-navswap.test.js` |
| Map structure and checker tests | `scripts/check-superstructure` and `python3 scripts/test-check-superstructure.py` |

Five selected node tests exercised deposit binding, disclosed withdrawal policy, atomic circuit selection, replay version selection and status parity. All 15 focused circuit-constraint tests passed. A release-mode private primary issue produced and verified both proofs. The 16 key-pin checks, 19 browser tests, gateway admission regression, vendor-provenance regression and 56 checker tests passed. These are local results. No live action or archived-chain replay was run for this revision.

**Independent review, 5 December 2026.** The checker reports **0 of 3** required reviews passed. The spec fact-check and constraint-soundness review have no passing record. The recorded code review is marked non-independent. There is no recorded third-party circuit audit or Lean proof for Asset-Orchard. The debug model and writing score do not fill those review slots. [Component requirements](https://github.com/postfiatorg/postfiatl1v2/blob/af17ad9ed0fa93aa0eab924961e39a2cd2fb7103/superstructure/orchard/component.toml)
