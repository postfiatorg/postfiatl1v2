# Orchard private payments specification v1.1

Asset-Orchard accepts public deposits, swaps between two whole notes, withdrawals, and private NAVCoin issue or redemption. Each note commits to one asset, one nonzero amount and the owner’s spending authority. The node stores its commitment and ciphertext. To spend it privately, a holder proves membership under a retained tree root (the **anchor**) and publishes a **nullifier** the node records once.

**H** is the first block requiring a deposit opening and a policy check on disclosed withdrawals. **S** is the first block requiring the repaired circuits. Both apply to the including block. A wallet builds for the next block. An archive reader uses the height of the original block.

A **primary action** exchanges one settlement note for a newly issued NAVCoin note, or redeems one NAVCoin note for settlement. A **one-note proof** verifies a single note and its spending authority. A primary action carries two proofs: one for the note it consumes and an **output-validity proof** bound to the note it creates. **PQ** names a separate post-quantum pool; it has different keys and rules.

H closes the gap between a public burn and the value committed in a deposit. S corrects two circuit gates: each range accumulator and each commitment-message accumulator must carry its result into the next row. A proof for a new block must use the generation that enforces these links. Neither change rechecks notes that earlier blocks already accepted.

## Guarantees and limits

- **Value.** A successful deposit raises the pool balance for the burned asset. Swaps preserve both whole-note values. A withdrawal must fit that asset’s recorded balance. The public counters cannot establish the value of unopened historical notes.
- **Privacy.** A deposit publishes its asset and amount. Its opening links it to a particular commitment. A private withdrawal publishes the recipient and amount. A disclosed withdrawal also publishes the opening and authorization data. A swap hides its amounts in the proof, but its public price and a known input can identify them. The validity proof for a primary output publishes its nullifier, so a later spend can be linked.
- **Custody.** The reference builder can know spending material for both parties. Encryption protects an output in transit. A valid proof does not establish that a recipient recovered a note or that other copies were erased.
- **Assurance.** These claims depend on the circuits, signatures, hashes and atomic ledger updates. The Orchard component lists zero of three required reviews as passed. The recorded code review is non-independent. The spec fact-check and circuit-soundness review have no passing record. [Review requirements](https://github.com/postfiatorg/postfiatl1v2/blob/af17ad9ed0fa93aa0eab924961e39a2cd2fb7103/superstructure/orchard/component.toml)

## Reading the rules

Use R1–R26 to check a payment. R27–R28 cover the cleartext debug pool. R29–R37 describe the governance, wallet and RPC checks outside the proof. R38–R41 cover the public ledger. Each rule has a source and regression entry in the [conformance index](#source-and-regression-index). “Must” states a requirement for the actor named in the rule. A dagger (†) marks a test that needs the ignored-test option.

**Terms.** An atom is the smallest integer unit of an asset. Ingress means deposit and egress means withdrawal. A NAVCoin route defines the assets and terms for issue and redemption. Its reserve packet supports a net-asset-value price for an epoch, or pricing period. A band is an allowed deviation in basis points. An FX fix records an exchange rate, validity window and fill limit. A disclosure hash identifies the governed disclosure schema. The genesis adapter is the 32-byte digest of the chain’s 48-byte genesis hash.

| Action | What the node checks | What commits together |
| --- | --- | --- |
| Deposit (R19–R20) | Signed public burn, asset, amount, opening at H and fresh commitment | Burn, new note and credit to that asset’s pool balance |
| Swap (R3–R18) | Proof generation at S, two owners’ signatures, governed price, anchor, fresh nullifiers and outputs | Two spent notes and two new notes; per-asset balances stay the same |
| Private withdrawal (R13, R15, R17, R20–R22) | One-note proof at S, signature, bound recipient and amount, governed policy and available balance | Spent note, pool debit and public credit |
| Disclosed withdrawal (R15, R20, R22–R23) | Published opening, signature, recorded note, governed policy from H and available balance | Spent note, pool debit and public credit |
| Primary issue or redemption (R13, R15–R17, R20, R24) | Two one-note proofs at S, signed route, epochs, policy, price, expiry and certified output | Input spend, new output, both pool balances and public-ledger effects |

A failed action commits none of its effects. In an atomic batch, a failure rolls back the entire batch. R25 specifies pause ordering for shielded batches, including the PQ-only exception.

**Worked boundary.** A wallet deposits 1,000 atoms in block 2263 on the devnet-2 schedule. The node checks its opening. At tip 2263 the wallet prepares a private withdrawal for block 2264 using a v3 one-note proof. If authorized, the pool loses and the recipient gains 1,000 atoms. This is a calculation using recorded heights, not a recorded payment.

## Activation and version selection

An activation at height N applies starting with block N. Replay uses the action’s original including height.

H (`orchard_ingress_binding_v1_activation_height`) and S (`asset_orchard_sound_circuits_v1_activation_height`) are independent:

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

## Repairs merged to main and where the spec states them

This index covers 20 November through 5 December 2026. On devnet-2, H = 2263 and S = 2264. Other switches govern the rows that name them. All code and test lines use [the same main commit](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210).

<details markdown="1">
<summary>Repair index by change, rule, activation, code and test</summary>

| Change | What the rule requires | Activation | Code on main | Test or record |
| --- | --- | --- | --- | --- |
| [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) | [R19](#rule-r19) links burn to note. [R29](#rule-r29) creates fresh note material. | H. Seed generation has no height. | `orchard_policy_actions.rs:3606,1051` | `asset_orchard_ingress_binding_tests.rs:276,1968` |
| [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) | [R22](#rule-r22)–[R23](#rule-r23) enforce policy on disclosed withdrawal. | H | `execution_actions.rs:4855,4904` | `asset_orchard_ingress_binding_tests.rs:873` |
| [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | [R3](#rule-r3), [R7](#rule-r7)–[R8](#rule-r8), [R10](#rule-r10) bind accumulator rows, canonical fields, padding and zero fee. | S | `asset_orchard_circuit.rs:1179,1200` · `asset_orchard_sinsemilla.rs:103` | `asset_orchard_soundness_review_tests.rs:186,880,1290,1370` |
| [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | [R13](#rule-r13), [R21](#rule-r21), [R24](#rule-r24) select swap v5 and one-note v3, including both primary proofs. | S | `verify.rs:836,1174` | `asset_orchard_sound_circuits_cutover_tests.rs:447,1685` |
| [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) · [#489](https://github.com/postfiatorg/postfiatl1v2/pull/489) · [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | [R30](#rule-r30) checks schedules against the governance state at amendment. | H and S separately | `core_chain.rs:458` · `shielded_bridge_governance.rs:1957` · `execution_actions.rs:3843` | `asset_orchard_ingress_binding_tests.rs:1101` · `asset_orchard_sound_circuits_cutover_tests.rs:2668` · `governance_amendment_replay_tests.rs:611` |
| [#491](https://github.com/postfiatorg/postfiatl1v2/pull/491) · [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | [R31](#rule-r31) reports the committed tip and prepares next-block keys. | Tip for status. Next block for proving. | `rpc_read_summary.rs:254` · `asset_orchard_local_service.rs:654` | `rpc_read_summary_commit_tests.rs:654,711` · `asset_orchard_sound_circuits_cutover_tests.rs:1510` |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | [R32](#rule-r32) checks both builders and preserves note files during a retry. | Next block under H and S | `shielded_batch_actions.rs:271,337` · `asset_orchard_local_service.rs:1546` | `asset_orchard_sound_circuits_cutover_tests.rs:372` · `pftl_swapd.rs:3888` |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | [R33](#rule-r33) accepts only the certified primary output. | Client rule. No new height. | `pftl_swapd.rs:1063,1198` | `pftl_swapd.rs:3441,3446,3451` |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | [R34](#rule-r34) reconciles retries. [R35](#rule-r35) checks prover readiness and SDK files. | Next block under H and S | `private-actions.js:240,537` · `navswap-shielded.js:1110` (client retry) · `shielded-navswap.js:695,701` (browser readiness) · `rpc_sdk/src/main.rs:645` | `test_private_actions.js` · `shielded-navswap.test.js:385` · `rpc_sdk/src/main.rs:4285` |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | [R36](#rule-r36) verifies vendored dependencies and honors prewarm settings. | Build and startup. No height. | verify-vendored-halo2:34,60 · `transport_cli.rs:746` | test-verify-vendored-halo2 · `transport_cli.rs:821` |
| [#501](https://github.com/postfiatorg/postfiatl1v2/pull/501) | [R13](#rule-r13), [R19](#rule-r19) date the rollout. | H. S. | `orchard_policy_actions.rs:3606` · `verify.rs:836` | [Rollout record](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/handoffs/2026-12-04___claude__orchard_fixes_in_force_on_the_live_chain_and_validators_on_train_a_r10.md#L26). Rehearsal only for the three actions. |
| [#245](https://github.com/postfiatorg/postfiatl1v2/pull/245) · [#290](https://github.com/postfiatorg/postfiatl1v2/pull/290) · [#424](https://github.com/postfiatorg/postfiatl1v2/pull/424) | [R37](#rule-r37) separates reads, batch creation and submission. | Runtime switches. No height. | `rpc_cli.rs:2618` · `private_action_rpc.rs:155,328` | test-rpc-method-inventory · `private_action_rpc.rs:733` |
| [21 Nov main-branch integration](https://github.com/postfiatorg/postfiatl1v2/commit/90c02da76) · [#374](https://github.com/postfiatorg/postfiatl1v2/pull/374) · [#522](https://github.com/postfiatorg/postfiatl1v2/pull/522) · [#528](https://github.com/postfiatorg/postfiatl1v2/pull/528) | [R38](#rule-r38) counts Orchard balances in bridge claims and pending state. | `orchard_aware_bridge_claim_activation_height`. No new cache gate. | `nav_vault_asset_execution.rs:2856` · `admission_snapshot.rs:305` | `archive_bridge_supply.rs:8` · `mempool_admission_pending_view.rs:701` |
| [#212](https://github.com/postfiatorg/postfiatl1v2/pull/212) · [#217](https://github.com/postfiatorg/postfiatl1v2/pull/217) · [#223](https://github.com/postfiatorg/postfiatl1v2/pull/223) · [#234](https://github.com/postfiatorg/postfiatl1v2/pull/234) · [#236](https://github.com/postfiatorg/postfiatl1v2/pull/236) | [R20](#rule-r20), [R24](#rule-r24), [R38](#rule-r38) check Solana backing across a primary transition. | 1841 and 1890 on matching devnet-2 genesis | `types/src/solana_exit.rs:20,52` · `orchard_state_application.rs:2131` | `tests/solana_exit.rs:1877,2237` |
| [#295](https://github.com/postfiatorg/postfiatl1v2/pull/295) · [#368](https://github.com/postfiatorg/postfiatl1v2/pull/368) | [R39](#rule-r39) checks asset eligibility and floors NAV redemption value. | `asset_gate_v1_activation_height` and `navcoin_vault_safety_v1_activation_height` | `issued_asset_ledger_helpers.rs:791,844` · `nav_vault_asset_execution.rs:5631` | `train_a_regression_tests.rs:282` · `test-navcoin-private-redeem-output.py:26` |
| [21 Nov main-branch integration](https://github.com/postfiatorg/postfiatl1v2/commit/90c02da76) | [R41](#rule-r41) requires public redemption for B23. [R37](#rule-r37) checks the proposer. | Route opt-in and runtime status | `nav_vault_asset_execution.rs:5568` · `private_action_rpc.rs:387` | `b23_facility_revision3_tests.rs:397`. No separate proposer test identified. |
| [#280](https://github.com/postfiatorg/postfiatl1v2/pull/280) · [#299](https://github.com/postfiatorg/postfiatl1v2/pull/299) | [R40](#rule-r40) separates Orchard and PQ. Migration uses a public account. | No new Orchard height | `orchard_policy_actions.rs:3321` · `pq_browser.py:100` | `pq_browser_merge.rs:7` · `orchard_proving_and_batch_budget.rs:54` (benchmark only) |
| [#204](https://github.com/postfiatorg/postfiatl1v2/pull/204) · [#304](https://github.com/postfiatorg/postfiatl1v2/pull/304) | Secret-buffer review and CI split. No consensus change. | Documentation and CI | `asset_orchard_note_encryption.rs:39` · `rust-ci.yml:134` | `orchard-secret-zeroization-followups.md` · `rust-ci.yml:172` |
| [Pool report](https://github.com/postfiatorg/postfiatl1v2/commit/2eeae67c1) · [Submission record](https://github.com/postfiatorg/postfiatl1v2/commit/17a4221a3) · [#247](https://github.com/postfiatorg/postfiatl1v2/pull/247) | Pool and submission records. No consensus change. | Dated observation | `orchard_state_application.rs:1270` | `network-status.md:244`. No new test. |

</details>

## Constructing notes and identifiers

The cryptographic rules use the pinned implementations of Pallas point encoding and hash-to-curve, Sinsemilla, Orchard Merkle hashing and Halo2 Poseidon. Their parameters are part of the protocol. The normative wire reference gives the exact Post Fiat domains, field order, public instances and signed bytes. [Dependency versions and checksums](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/Cargo.lock)

<a id="rule-r1"></a>

### R1 — Asset tag

A node must compute the asset tag using the [asset-tag encoding](orchard-private-payments-v1-wire.md#asset-tag). It must reject a zero limb pair and noncanonical asset text.

<a id="rule-r2"></a>

### R2 — Pool domain

An action must bind chain ID, the 32-byte genesis adapter, protocol version, pool ID and note version. Both text fields use four-byte little-endian length prefixes. The action domain must equal the node’s local domain.

<a id="rule-r3"></a>

### R3 — Note commitment

A note commitment must use Sinsemilla under `postfiat.asset_orchard.note_commit.v1` with blinding `rcm`. Its x-coordinate is `cmx`.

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

Read each component least-significant bit first. The 1,597-bit message ends in three fixed zero bits, giving 160 ten-bit Sinsemilla words. See `asset_orchard_sinsemilla.rs:193` and `asset_orchard_circuit.rs:2125`. The host must reject zero value, zero blinding and identity points. From S, the circuit must bind consecutive bit and message-piece accumulator rows, require the first sum to be zero, and require each 255-bit field encoding to be below the Pallas modulus.

<a id="rule-r4"></a>

### R4 — Nullifier

A spend must publish the first Poseidon output under `postfiat.asset_orchard.nullifier.v1` over:

```text
note_version_constant,
pool_domain,
nk,
rho,
psi,
cmx
```

The same note therefore has the same nullifier in every attempted spend.

## Proving and authorizing a swap

<a id="rule-r5"></a>

### R5 — Membership

Each input must provide a depth-32 Orchard Merkle path from its commitment to the public anchor. At level 0 combine two leaves. At level 31 compute the root. Use the Orchard 0.14.0 Sinsemilla hash under `z.cash:Orchard-MerkleCRH` with the ten little-endian bits of the level, then the low 255 bits of the left and right canonical field encodings. A failed hash gives zero. The path position chooses the side at each level. [Pinned Orchard version](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/Cargo.lock#L2607)

<a id="rule-r6"></a>

### R6 — Spend authority

Each input must satisfy:

```text
rk = ak + [alpha]SpendAuthG
pk_d = [CommitIvk(ak, nk, rivk)]g_d
```

The nullifier key must be the key used by R4. The node must verify the R12 signature under `rk`.

<a id="rule-r7"></a>

### R7 — Whole-note conservation

One private selector bit chooses the order of the two outputs. Each output must preserve one complete input triple: both asset-tag limbs and its value.

Values must be in `[1, 2⁶⁴−1]`. Each tag limb must fit 128 bits, and the limb pair must be nonzero. From S, swap v5 must bind those range checks.

<a id="rule-r8"></a>

### R8 — Floor-rounded price

In base–quote order:

```text
q = floor(b × n / d)
r = b × n − q × d
```

The circuit must require:

- the R7 value bounds;
- `r` to fit an unsigned 32-bit integer;
- `d − r − 1` to fit an unsigned 32-bit integer.

For a representable pair, the remainder constraint always holds when `d ≤ 2³²`, depends on `r` above that, and cannot hold when `d > 2³³−1`.

<a id="rule-r9"></a>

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

<a id="rule-r10"></a>

### R10 — Distinctness and fee

A swap must have:

- distinct input nullifiers;
- distinct output commitments;
- a zero proof fee.

A swap has no change output or fee recipient. Its two outputs must carry the two complete input values, which leaves no value for a proof fee. Both host and circuit must check these conditions. Public ingress fees remain ordinary public transaction fees.

<a id="rule-r11"></a>

### R11 — Action binding

The circuit must bind the two Poseidon outputs of the 32-field action-hash sequence to instance rows 26 and 27. The host must recompute and compare the same hash.

<a id="rule-r12"></a>

### R12 — Spend signatures

Both randomized verification keys must verify RedPallas signatures over the swap SHA3-256 signature hash. The preimage must follow the [swap spend signature encoding](orchard-private-payments-v1-wire.md#swap-spend-signature) and bind the recorded circuit ID, domain, public data, raw ciphertexts, accounting records and swap binding.

<a id="rule-r13"></a>

### R13 — Verifying-key generation

The node must select the proof generation from the S table for the action’s including height and execution mode. It must load the pinned verifying-key artifact and validate cached metadata before verification.

A primary action must use the required generation for both proofs. A correctly encoded proof for another generation must be rejected.

<a id="rule-r14"></a>

### R14 — Governed price

The claim must match the governed asset pair, epoch, reserve packet and band. For claimed ratio `n/d`, governed ratio `N/D` and band `band_bps`, require checked unsigned-128-bit evaluation of:

```text
abs(nD − Nd) × 10,000 ≤ Nd × band_bps
```

The action must also satisfy either the at-NAV or negotiated-price policy below.

#### At-NAV pricing

The base asset must match one NAV asset and the quote must match one registered settlement asset. The policy ratio is NAV per unit divided by 100,000,000, or by 1,000,000 before height 608.

Starting at `asset_orchard_pricing_enforcement_activation_height`:

- the settlement asset must match the route;
- the mode must be `at_nav_with_band`;
- the finalized epoch must satisfy the governed age limit;
- R14 must pass.

#### Negotiated pricing

The packet must identify one FX fix that:

- matches the asset pair;
- is active, unpaused and unexpired;
- has spare fill capacity;
- charges zero fee;
- has an active reservation for this swap binding.

The FX packet also binds the operator, epoch, minimum fill, capacities, source observation commitment and governance policy hash. The fix and its reservation have separate state records. See `fx_fix_types.rs:27,198,229`. An accepted swap consumes the reservation once. R14 still applies.

#### Worked swap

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

<a id="rule-r15"></a>

### R15 — No double spend

The node must reject a nullifier already recorded in the pool or repeated within the action. It must append nullifiers only if the complete state transition succeeds.

<a id="rule-r16"></a>

### R16 — Fresh output commitments

Every new output commitment must be absent from the pool. Private and disclosed egress create no note. R10 separately checks duplicate outputs within one swap.

<a id="rule-r17"></a>

### R17 — Retained anchor

The anchor must be in the pool’s retained-root history. If no history exists, use the current root, or the empty root when the pool has no outputs. The implementation does not prune this history.

<a id="rule-r18"></a>

### R18 — Public accounting records

Each of the two input and two output records must contain:

- a 32-byte lowercase-hex output commitment;
- a valid value-commitment point.

References must be distinct within the input set and within the output set. Output references must match the proof outputs. Input and output value-commitment point sums must agree.

R7 proves private value conservation. These records do **not** authenticate the claimed input references.

## Applying deposits, withdrawals and primary actions

<a id="rule-r19"></a>

### R19 — Bound deposit

A signed public burn must spend exactly the declared asset and amount. The same transition must append the commitment and ciphertext and credit the pool balance.

Ingress v2 follows the H table. Its opening contains:

```text
g_d, pk_d, rho, psi, rcm
```

`g_d` and `pk_d` must be canonical nonidentity points. `rho` and `psi` must be canonical field elements. `rcm` must be a nonzero scalar. The node must recompute the commitment using the local pool domain, the burned asset’s R1 tag and the burned amount.

<a id="rule-r20"></a>

### R20 — Per-asset balance

For each asset:

- ingress and primary output increase `ingress_total` and `live_total`;
- egress and primary input increase `egress_total` and decrease `live_total`;
- a swap does not change these counters;
- an underfunded debit must fail.

The invariant is:

```text
live_total = ingress_total − egress_total
```

<a id="rule-r21"></a>

### R21 — Private withdrawal

A private withdrawal must:

1. prove R3–R6 for one note;
2. expose the asset tag and amount;
3. bind the tag to the public asset ID;
4. bind the domain, recorded circuit ID, recipient, amount, fee, policy and disclosure hash;
5. satisfy R22;
6. use a retained anchor and fresh nullifier;
7. commit the public credit and pool debit atomically.

Its public instance is the 13-row one-note instance. Its spend signature uses the private-withdrawal preimage in the [signature preimages](orchard-private-payments-v1-wire.md#signature-preimages).

<a id="rule-r22"></a>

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

A disclosed withdrawal cannot satisfy an effective policy because its format has no policy ID or disclosure hash. A policy record contains the version, asset ID, policy ID, disclosure-schema ID and hash, and effective height. Match the two withdrawal fields to the effective record at the including height. See `shielded_bridge_governance.rs:2828,2962`.

<a id="rule-r23"></a>

### R23 — Disclosed withdrawal

A disclosed withdrawal must recompute the commitment, nullifier, diversified key and randomized verification key from the disclosed note data. It must verify the spend signature, locate the typed output in the pool, and apply R15, R20 and the R22 decision table.

This path proves ownership by opening the note. It uses no Merkle proof.

<a id="rule-r24"></a>

### R24 — Private primary issue or redemption

A private primary action must contain two one-note proofs:

1. an input proof for the paying note at its public tag and amount;
2. an output-validity proof for the new note at its public tag and amount, under a one-leaf anchor containing that commitment.

The signed action must bind the route, policy, epochs, amounts, expiry, output commitment, ciphertext and output-validity action. The route transition, spent nullifier, new output, both asset balances, and applicable bridge and global-supply checks must commit atomically.

<a id="rule-r25"></a>

### R25 — Pause

Before `shielded_atomic_batch_activation_height`, an atomic batch must fail at the activation check; pause evaluation is not reached.

After atomic-batch activation, `orchard_pool_paused` must refuse every shielded batch except an atomic batch containing only PQ payments. No rejected batch may mutate state.

<a id="rule-r26"></a>

### R26 — Historical actions

Cleartext mint and spend and Asset-Orchard ingress v1 are replay-only. The transcript-only swap verifier must always refuse new submissions. Exact devnet replay exceptions are limited to the qualified historical lists below.

<a id="rule-r27"></a>

### R27 — Debug-pool one-time spend (debug pool)

A debug note whose nullifier is recorded must not be spent or migrated again.

<a id="rule-r28"></a>

### R28 — Debug-pool value conservation (debug pool)

Debug mint adds one note. Debug spend replaces it with a recipient note and optional change of equal total value. Migration removes that note’s value from the debug pool.

## Building, retrying and submitting actions

<a id="rule-r29"></a>

### R29 — Fresh deposit material (deposit builder)

Without an explicit note seed, the deposit builder must generate a fresh seed. With H unset it must omit the opening. Once H is known, it must include the opening even if the next block is below H; consensus accepts it in that window only when it verifies.

A retry of the same deposit must preserve its burn and note.

<a id="rule-r30"></a>

### R30 — Scheduling H and S (governance)

An amendment for H or S must specify a positive height later than the amendment block. A paused amendment is invalid.

Governance may move a schedule to an earlier but still-future block. It must not move it later, remove it, or disable an activated rule. For H, use the earlier of the genesis setting and governed height when both exist. S comes from governance. Replay must evaluate supersessions and rollbacks against the governance state at the amendment.

<a id="rule-r31"></a>

### R31 — Boundary reporting and key readiness (node and prover)

Status reports whether H and S are active at the committed tip. Readiness reports which rules and proof generations apply to the next block.

The status summary must agree with a direct store read. If an older summary lacks the circuit-height field, use the store. A local prover may prepare next-generation keys while serving the old generation and must retire old keys at cutover.

<a id="rule-r32"></a>

### R32 — Batch assembly and retry (batch builder)

Both local atomic builders must validate, for the intended height:

- ingress opening requirements;
- swap circuit ID;
- private-egress circuit ID;
- inner and outer private-primary circuit IDs.

If a cached deposit now needs an opening, the builder must recover it from the retained original note, verify it and rebuild the batch ID. A cached primary response must match the required generation. Re-proving must preserve earlier note paths.

Before replacing a stale cached swap, the client must reconcile inclusion and explicitly finalize the old attempt. It may treat the old attempt as absent only after confirming that outcome.

<a id="rule-r33"></a>

### R33 — Certified output selection (wallet)

After certification, the wallet must match the primary output commitment in the certified batch to its note index. Only that output may become spendable, or be marked egressed when the same batch contains its private exit.

The wallet must discard outputs from superseded attempts. If it cannot identify the certified output, reconciliation must stop. Recovery must use the durable prepared batch. A prover response alone never makes a note spendable.

<a id="rule-r34"></a>

### R34 — Permanent gateway refusals (gateway and wallet)

Before dispatch, the gateway must check required opening presence and circuit generation. Consensus remains responsible for checking opening contents.

If every configured source returns the same permanent Orchard refusal, return HTTP 409. Permanent codes are:

```text
asset_orchard_legacy_circuit_replay_only
asset_orchard_private_egress_legacy_circuit_replay_only
asset_orchard_ingress_v2_missing_commitment_opening
```

On retry, the client must check the receipt before classifying a request as stale. If a source reports an unknown or abandoned reservation, resend the originally reserved bytes so a node can check peer-confirmed inclusion.

<a id="rule-r35"></a>

### R35 — Prover readiness (client and SDK)

The client must compare the local prover’s schedule and active-at-next-height result with trusted RPC state. Different tips are acceptable only when both select the same generation for their respective next blocks and have the same effective S.

An upgraded prover must report valid IDs for swap, private egress and private primary and report no readiness error. A legacy prover may omit generation metadata only when trusted status confirms S is unset. Missing chain status means readiness is unverified.

The RPC SDK must validate a swap file locally against its height inputs before sending the original path to the server.

<a id="rule-r36"></a>

### R36 — Dependency and startup checks (build and verifier)

The build check must compare the vendored Halo2 file inventory and patch with pinned upstream code. It must also check the packaged Cargo manifest and lockfile.

Verifier prewarming is optional. Disabling the master switch skips both keys even when component switches are enabled. When the master switch is enabled, each component switch controls its own key.

<a id="rule-r37"></a>

### R37 — RPC permissions (RPC)

The public admission method accepts ingress v2, swap and private egress. Disclosed egress and private-primary actions use the batch executor. Remote batch creation requires a separate permission.

A live validator block loop must refuse `private_action_submit` before reserving anything, including submissions through the local RPC CLI. Receipt reads remain available when enabled. For a reserved action, the round service must verify local proposer status before dispatch.

## Applying public-ledger constraints

<a id="rule-r38"></a>

### R38 — Bridge supply (ledger)

From `orchard_aware_bridge_claim_activation_height`, the applicable bridge-claim supply check must add the issued family’s live Orchard balances to public supply before counting the new claim. Pending-transaction admission and fee quotes must retain this input when reusing the pending ledger.

For the matching devnet-2 chain and genesis, Solana exit accounting on private-primary transitions begins at height 1841. Its second accounting release begins at 1890. Test overrides do not schedule other chains.

<a id="rule-r39"></a>

### R39 — Issued-asset entry, exit and rounding (ledger)

From `asset_gate_v1_activation_height`, issued-asset rules must check the sender on shielded entry and govern credit to the public recipient on exit. Entry must not use a return-only exception.

For private NAVCoin redemption, `navcoin_vault_safety_v1_activation_height` changes base-value rounding from ceiling to floor. The later redemption multiplier still rounds down. The quote helper must refuse an inclusion window that crosses the rounding change.

These heights do not select an Orchard proof generation.

<a id="rule-r40"></a>

### R40 — PQ pool separation (wallet and ledger)

The post-quantum (PQ) pool has a separate domain and ledger. An Orchard action must not select the PQ pool ID.

Supported migration consists of two approved transfers: withdraw Orchard value to a public account, then deposit it into PQ. The public intermediate leg is visible.

<a id="rule-r41"></a>

### R41 — B23 facility redemption (ledger)

B23 is a facility that books a management credit on public redemption. A route opted into a B23 facility must refuse private redemption with:

```text
pftl_uniswap_private_redemption_disabled
```

Redemption must use the facility’s public path so the management credit can be recorded. A route not opted into B23 follows its governed issue and redemption policy.

## Public fields by action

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

## Wire conformance

Integers have fixed little-endian widths. Field elements and compressed nonidentity Pallas points occupy 32 bytes. Length-prefixed bytes start with a 32-bit little-endian byte count. A proof is limited to 1 MiB and a ciphertext to 4,096 bytes.

| What must agree across implementations | Construction | Normative encoding |
| --- | --- | --- |
| Asset tag and pool domain | SHA3-384 over the tag domain and framed asset ID gives two 128-bit limbs. The pool domain binds chain ID, genesis adapter, protocol version, pool ID and note version by SHA3-512 rejection sampling. | [Inputs and public vectors](orchard-private-payments-v1-wire.md#asset-tag) |
| Note, nullifier and authorization key | R3 commits to the canonical note opening with Sinsemilla. R4 derives the nullifier. R6 derives the diversified verification key. | [CommitIvk and accounting points](orchard-private-payments-v1-wire.md#commitivk-and-accounting-commitments) |
| Ciphertext and pricing-claim hashes | SHA3-384 over separate domains gives three little-endian 128-bit limbs per digest. Output index binds ciphertext order. Price binds the packet, epoch, ratio, mode, band and both tags. | [Ordered hash inputs](orchard-private-payments-v1-wire.md#ciphertext-and-pricing-commitments) |
| Swap and one-note statements | Two Poseidon outputs bind the public rows below under fixed proof-context labels. The exit binding additionally commits to the recipient, asset, amount, policy and recorded circuit ID. | [Binding sequences](orchard-private-payments-v1-wire.md#swap-and-private-egress-action-bindings) |
| Primary issue or redemption | Both bind the compact typed output-validity action. Redemption retains the issue field labels and uses separate binding and signature domains. | [Ordered fields and serialization](orchard-private-payments-v1-wire.md#private-primary-output-action-and-binding) |
| Spend signatures | RedPallas signs the SHA3-256 hash of the prescribed preimage. The swap binds both raw ciphertexts and four accounting records. Private withdrawal binds the public recipient and policy. Disclosed withdrawal binds the public opening’s authorization. | [Private action signatures](orchard-private-payments-v1-wire.md#signature-preimages) · [Disclosed authorization](orchard-private-payments-v1-wire.md#disclosed-withdrawal-authorization) |
| Reference wallet | The wallet derives the spending keys and opening from fresh note material. It encodes a typed note as compact JSON in a ChaCha20-Poly1305 envelope with magic `PFAOENC1`. The receiver checks decryption, the chain commitment and local spending authority. | [Wallet derivation, encryption and recovery](orchard-private-payments-v1-wire.md#reference-wallet-note-format) |

The [public examples](orchard-private-payments-v1-wire.md#public-interoperability-example) give expected bytes for six constructions. For an independent check on byte order, the ASCII asset ID `a651` produces numeric low limb `9f18c1ebe2d991e25d0e3eb8062c1b2a` and high limb `863952a99148ea55b44e86897c1a89a3`.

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

The turnstile is an accounting counter between public value and upstream Orchard. The debug pool contains cleartext notes. Debug mint and spend are archive-only on allowed test chains. Debug migration also requires an allowed chain. Devnet-2 is not on that list.

- [Upstream verifier](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1886)
- [Turnstile budget](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L140)
- [Funded deposit](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L723)
- [Debug chain gate](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/proofs/src/lib.rs#L186)

## Formal-model boundary

The [debug Lean package](../../formal/lean/debug-shielded-pool) contains 13 theorem statements for a hand-written debug-pool model. It covers one-time spending, monotonically recorded nullifiers, well-formed note IDs and aggregate conservation across debug spend, mint and migration.

It does not model per-asset sums, Rust partial-failure behavior, fixed-width overflow, cryptographic hashes or production Orchard. It has no refinement proof connecting the model to the Rust implementation.

## Which rules are in force

The repository records that `postfiat-wan-devnet-2` activated the deposit-opening and disclosed-withdrawal policy rule (H) at block **2263** and the corrected proof circuits (S) at block **2264** on 3 December 2026. The 4 December handoff identifies validator release `train-a-r10`, the validator software release, on six validators and records replay through block 2259 plus a separate rehearsal. No live deposit, swap or private withdrawal under the new rules is recorded there or in a later receipt identified in the pinned tree. It predates #519 and therefore does not establish deployment of those client changes.

[Devnet-2 rollout and exercise record](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/handoffs/2026-12-04___claude__orchard_fixes_in_force_on_the_live_chain_and_validators_on_train_a_r10.md#L26)

The pinned repository records no H or S for another deployed chain, including mainnet. Local fixtures set their own heights. On 23 November all six validators had public shielded submission disabled. [Network status record](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/status/network-status.md#L245)

## Source and regression index

All implementation and test lines refer to [main at cd480946c](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210). Named tests are representative. The dagger marks an ignored test. The debug-model reference points to the manifest branch.

| Rule | Implementation on main | Representative regression or evidence limit |
| --- | --- | --- |
| [R1](#rule-r1) · Asset tag | [`asset_orchard.rs:2136`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2136) | [`asset_tag_uses_first_256_bits_and_rejects_noncanonical_text`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5137) |
| [R2](#rule-r2) · Pool domain | [`asset_orchard.rs:2322`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2322) · [`verify.rs:787`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L787) | [`pool_domain_binds_chain_genesis_protocol_pool_and_note_version`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5154) |
| [R3](#rule-r3) · Note commitment | [`asset_orchard.rs:3920`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L3920) · [`asset_orchard_sinsemilla.rs:103`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_sinsemilla.rs#L103) · [`asset_orchard_circuit.rs:1179`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1179) | [`asset_note_commitment_binds_pool_asset_value_and_points`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5256) |
| [R4](#rule-r4) · Nullifier | [`asset_orchard.rs:2426`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2426) | [`asset_nullifier_and_output_rho_are_domain_separated`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5217) |
| [R5](#rule-r5) · Membership | [`asset_orchard_circuit.rs:2040`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2040) | [`swap_circuit_rejects_wrong_merkle_path`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1454) † |
| [R6](#rule-r6) · Spend authority | [`asset_orchard_circuit.rs:1869`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1869) | [`swap_circuit_rejects_wrong_spend_authority_relation`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1530) † |
| [R7](#rule-r7) · Whole-note conservation | [`asset_orchard_circuit.rs:1101`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1101) | [`conservation_core_rejects_split_private_swap_selectors`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1044) |
| [R8](#rule-r8) · Floor-rounded price | [`asset_orchard_circuit.rs:1224`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1224) · [`asset_orchard_circuit.rs:2411`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2411) | [`pricing_binding_accepts_deterministic_floor_rounding`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L878) |
| [R9](#rule-r9) · Output randomness | [`asset_orchard.rs:2498`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2498) | [`production_helpers_encoded_note_point_and_output_rho_reject_tampered_witnesses`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs#L2729) |
| [R10](#rule-r10) · Distinctness and fee | [`asset_orchard_circuit.rs:1214`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1214) · [`asset_orchard.rs:1300`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L1300) | [`conservation_core_rejects_duplicate_public_nullifiers_and_outputs`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1163) |
| [R11](#rule-r11) · Action binding | [`asset_orchard_circuit.rs:2240`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2240) · [`asset_orchard.rs:2703`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2703) | [`h_action_and_swap_binding_hash_are_consistent`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5276) |
| [R12](#rule-r12) · Spend signatures | [`asset_orchard.rs:1442`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L1442) · [`asset_orchard.rs:3273`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L3273) | [`asset_orchard_spend_authorizations_verify_and_bind_h_sig`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5379) |
| [R13](#rule-r13) · Verifying-key generation | [`verify.rs:836`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L836) · [`verify.rs:1174`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1174) | [`asset_orchard_sound_circuits_activation_gates_swap_egress_and_primary_live_and_replay_identically`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L447) |
| [R14](#rule-r14) · Governed price | [`verify.rs:427`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L427) · [`execution_actions.rs:5511`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L5511) | [`pricing_policy_is_provenance_neutral_and_fails_closed_on_band_epoch_packet`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L3488) |
| [R15](#rule-r15) · No double spend | [`orchard_state_application.rs:994,1038`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L994) · [`orchard_state_application.rs:1591`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1591) · [`orchard_state_application.rs:1787`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1787) · [`orchard_state_application.rs:2037`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2037) | [`asset_orchard_ingress_and_disclosed_egress_round_trip_issued_asset`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_issued_tests.rs#L290) the cited test reaches disclosed egress but does not cover duplicate-nullifier replay for every spend path. |
| [R16](#rule-r16) · Fresh output commitments | [`orchard_state_application.rs:1001,1050`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1001) · [`orchard_state_application.rs:1438`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1438) · [`orchard_state_application.rs:2046`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2046) | [R10](#rule-r10) tests duplicates within one action. No pinned state-level test isolated a previously recorded output from an otherwise fresh spend. |
| [R17](#rule-r17) · Retained anchor | [`orchard_state_application.rs:2245`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2245) | [`six_validators_refuse_pricing_rule_and_stale_anchor_swaps`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/main_parts/tests/private_action_pricing_six_validator_tests.rs#L93) † |
| [R18](#rule-r18) · Public accounting records | [`asset_orchard.rs:1532`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L1532) · [`orchard_state_application.rs:1139`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1139) | [`asset_orchard_swap_accounting_rejects_per_asset_total_change_even_if_verified`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/helpers_orchard_transfer_escrow.rs#L2569) |
| [R19](#rule-r19) · Bound deposit | [`orchard_policy_actions.rs:3542`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3542) · [`orchard_policy_actions.rs:3606`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3606) · [`orchard_state_application.rs:1401`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1401) | [`asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L276) |
| [R20](#rule-r20) · Per-asset balance | [`orchard_state_application.rs:1270`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1270) · [`orchard_state_application.rs:1316`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1316) | [`debit_asset_orchard_balance_enforces_per_asset_accounting_and_underflow`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L1726) |
| [R21](#rule-r21) · Private withdrawal | [`verify.rs:1143`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1143) · [`asset_orchard.rs:2953`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2953) · [`orchard_state_application.rs:1650`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1650) | [`production_private_egress_full_witness_negative_mock_prover_cases`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs#L2934) |
| [R22](#rule-r22) · Withdrawal policy | [`execution_actions.rs:4855`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4855) · [`execution_actions.rs:4904`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4904) | [`asset_orchard_egress_policy_is_enforced_from_the_record_effective_height`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_egress_policy_tests.rs#L96) (asset policy) and [`asset_orchard_disclosed_egress_runs_governed_policy_check_after_activation`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L873) (H) |
| [R23](#rule-r23) · Disclosed withdrawal | [`asset_orchard.rs:3726`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L3726) · [`orchard_state_application.rs:1545`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1545) | [`disclosed_egress_authorization_verifies_and_binds_recipient`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5406) |
| [R24](#rule-r24) · Private primary issue or redemption | [`verify.rs:1174`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1174) · [`orchard_state_application.rs:1941`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1941) | [`private_primary_issue_builder_proves_exact_output_and_verifies_both_proofs`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L289) † |
| [R25](#rule-r25) · Pause | [`execution_actions.rs:4127`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4127) · [`execution_actions.rs:4241`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4241) | [`governance_pause_rejects_all_shielded_actions_before_mutation`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/helpers_orchard_transfer_escrow.rs#L4359) |
| [R26](#rule-r26) · Historical actions | [`execution_actions.rs:4300`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4300) · [`execution_actions.rs:4428`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4428) · [`verify.rs:1519`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1519) | [`legacy_cleartext_shielded_actions_are_historical_replay_only`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/helpers_orchard_transfer_escrow.rs#L4465) |
| [R27](#rule-r27) · Debug-pool one-time spend | [`privacy/src/lib.rs:198`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L198) · [`privacy/src/lib.rs:299`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L299) | [`mint_scan_disclose_and_spend`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L772) |
| [R28](#rule-r28) · Debug-pool value conservation | [`privacy/src/lib.rs:114`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L114) · [`privacy/src/lib.rs:198`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L198) · [`privacy/src/lib.rs:299`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L299) | [`rejects_bad_values`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L851) |
| [R29](#rule-r29) · Fresh deposit material | [`orchard_policy_actions.rs:1051,3606`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L1051) | [`orchard_ingress_binding_v1_rollout_decoupling_admission_window_replay_and_seed_freshness`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L1968) |
| [R30](#rule-r30) · Scheduling H and S | [`core_chain.rs:458`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/core_chain.rs#L458) · [`shielded_bridge_governance.rs:1957`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/shielded_bridge_governance.rs#L1957) · [`execution_actions.rs:3843`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L3843) | [`asset_orchard_ingress_binding_tests.rs:1101`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L1101) · [`asset_orchard_sound_circuits_cutover_tests.rs:2668`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L2668) · [`governance_amendment_replay_tests.rs:611`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/governance_amendment_replay_tests.rs#L611) |
| [R31](#rule-r31) · Boundary reporting and key readiness | [`rpc_read_summary.rs:254`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/rpc_read_summary.rs#L254) · [`asset_orchard_local_service.rs:654`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L654) | [`rpc_read_summary_commit_tests.rs:654,711`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/rpc_read_summary_commit_tests.rs#L654) · [`asset_orchard_sound_circuits_cutover_tests.rs:1510`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L1510) |
| [R32](#rule-r32) · Batch assembly and retry | [`shielded_batch_actions.rs:271,337`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/shielded_batch_actions.rs#L271) · [`asset_orchard_local_service.rs:1546`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L1546) | [`asset_orchard_sound_circuits_cutover_tests.rs:372`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L372) · [`pftl_swapd.rs:3888`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L3888) |
| [R33](#rule-r33) · Certified output selection | [`pftl_swapd.rs:1063,1198`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L1063) | [`pftl_swapd.rs:3441,3446,3451`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L3441) |
| [R34](#rule-r34) · Permanent gateway refusals | [`private-actions.js:240,537`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/private-actions.js#L240) · [`navswap-shielded.js:1110`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/navswap-shielded.js#L1110) (client retry) | [`test_private_actions.js`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/test_private_actions.js) · [`shielded-navswap.test.js:385`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.test.js#L385) |
| [R35](#rule-r35) · Prover readiness | [`shielded-navswap.js:695,701`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.js#L695) (browser readiness) and [`rpc_sdk/src/main.rs:645`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/rpc_sdk/src/main.rs#L645) | [`shielded-navswap.test.js:385`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.test.js#L385) (browser) and [`rpc_sdk/src/main.rs:4285`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/rpc_sdk/src/main.rs#L4285) (SDK) |
| [R36](#rule-r36) · Dependency and startup checks | [`verify-vendored-halo2:34,60`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/scripts/verify-vendored-halo2#L34) · [`transport_cli.rs:746`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/transport_cli.rs#L746) | `test-verify-vendored-halo2`; [`transport_cli.rs:821`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/transport_cli.rs#L821) |
| [R37](#rule-r37) · RPC permissions | [`rpc_cli.rs:2618`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/rpc_cli.rs#L2618) · [`private_action_rpc.rs:155,328,387`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/private_action_rpc.rs#L155) | `test-rpc-method-inventory`; [`private_action_rpc.rs:733`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/private_action_rpc.rs#L733) no separate proposer-status regression was identified. |
| [R38](#rule-r38) · Bridge supply | [`nav_vault_asset_execution.rs:2856`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L2856) · [`admission_snapshot.rs:305`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/admission_snapshot.rs#L305) · [`types/src/solana_exit.rs:20,52`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/solana_exit.rs#L20) · [`orchard_state_application.rs:2131`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2131) | [`archive_bridge_supply.rs:8`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/archive_bridge_supply.rs#L8) · [`mempool_admission_pending_view.rs:701`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/mempool_admission_pending_view.rs#L701) · [`tests/solana_exit.rs:1877,2237`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/solana_exit.rs#L1877) |
| [R39](#rule-r39) · Issued-asset entry, exit and rounding | [`issued_asset_ledger_helpers.rs:791,844`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/issued_asset_ledger_helpers.rs#L791) · [`nav_vault_asset_execution.rs:5631`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L5631) | [`train_a_regression_tests.rs:282`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/train_a_regression_tests.rs#L282) · [`test-navcoin-private-redeem-output.py:26`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/scripts/test-navcoin-private-redeem-output.py#L26) |
| [R40](#rule-r40) · PQ pool separation | [`orchard_policy_actions.rs:3321`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3321) · [`pq_browser.py:100`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/python/postfiat_rpc/pq_browser.py#L100) | [`pq_browser_merge.rs:7`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/pq_browser_merge.rs#L7) · [`orchard_proving_and_batch_budget.rs:54`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/examples/orchard_proving_and_batch_budget.rs#L54) is a benchmark only. |
| [R41](#rule-r41) · B23 facility redemption | [`nav_vault_asset_execution.rs:5568`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L5568) | [`b23_facility_revision3_tests.rs:397`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/b23_facility_revision3_tests.rs#L397) |
