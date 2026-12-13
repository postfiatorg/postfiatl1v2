# NAVCoin vault accounting

## 1. Scope, guarantees and trust boundaries

**How many shares may the vault issue against a finalized price?** Start with the inventory already issued. Then account for every subscription and redemption since the price observation. A second order in the same block can fail even when the first succeeded at exactly the same price.

This is a **CODE** reference for the SP1 NAV reserve profile with the subscription overlay active. The overlay is the ledger's adjustment for eligible backing outside the proof's base observation. A **packet** proposes a price and supply for one valuation period, or epoch. A **snapshot** freezes the evidence and counters used to check that packet.

The guarantee is local. For covered writes the executor bounds issued inventory by authorized supply, checks the rounded claim against available value and limits the amount of activity permitted at one price. This assumes authenticated ledger history, the intended proof program, correct asset definitions and the complete inventory supplied to execution.

| Question | Boundary |
| --- | --- |
| Is a particular deployment enforcing this? | No **LIVE** claim. Read genesis, effective rules, profile and packet at the execution height. Historical blocks can use different arithmetic. |
| Does a proof establish economic solvency? | It authenticates the specified calculation. Omitted debts, stale market marks within the allowed window and pledges outside the governed account registry can escape these checks. |
| Can a holder always redeem? | A recorded claim can outlive its price. Paying it still needs eligible settlement assets, evidence and capacity. Universal self-service exit and a global proof of creditor inclusion are **SPEC ONLY**. |

A quote should identify the asset, epoch, packet hash, units, route, proposed amount, minimum proceeds and height. Recompute against the state immediately preceding execution. Never release funds on the strength of a quote.

## 2. Which rules apply?

**N1. Select the profile and gate.** Use the genesis overlay height G when present, otherwise the execution compatibility setting. A nonzero G applies from block G inclusive. The profile must select `NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1`. Other profiles can keep their own pricing rules.

For operations classified by `requires_overlay`, require bridge quorum policy v2, bridge cancellation v2, valuation scale v1 and vault safety v1. A missing prerequisite returns `bridge_guardrail_prerequisite_missing`. This covers reserve submission, attestation, challenge, finalization, subscription allocation, route epoch advance and the priced operations in §5. Private primary execution checks the prerequisites separately.

**N2. Keep three scales distinct.** An atom is the smallest integer unit in the relevant balance. All examples use integers. One basis point is 1/10,000.

| Symbol | Meaning | Example |
| --- | --- | ---: |
| U | Share atoms per whole NAVCoin, 10 raised to the asset precision | 1,000,000 |
| V | Valuation atoms per whole currency unit of the NAV | 100,000,000 for `USD_1E8` |
| W | Settlement valuation atoms per whole currency unit | 1,000,000 for `USDC` |
| F | Price of one whole NAVCoin in NAV valuation atoms | 90,103,113 |

The strict parser trims and folds ASCII case. `micro_usd` and `usdc` give 10^6. After `usd_1e` require decimal digits, a u32 exponent and a power fitting u128. The overlay additionally requires a u64 scale and checked policy products. An unknown label or `usd_1e39` fails with `invalid_nav_valuation_unit`. Equal numeric scales alone do not satisfy the registered unit ID check.

For x share atoms, the unrounded settlement amount is `x × F × W / (U × V)`. Cancel equal V and W before multiplying as the strict helper does. Use checked u128 intermediates and a u64 result. Inflows round up. Vault outflows round up historically and down from vault-safety activation. Apply any route multiplier **after** rounding the base.

**Worked quote.** With the table values, one whole share is worth 901,031.13 settlement atoms. The inflow requires 901,032. After activation the outflow debits 901,031. At 9,995 basis points the recipient gets `floor(901,031 × 9,995 / 10,000) = 900,580`. A minimum of 900,581 would have worked under the old rule. It now returns `pftl_uniswap_redemption_unavailable`.

## 3. From evidence to an active price

**N3. Freeze a cutoff.** Let b and c be the first and last observation heights. Use the saved parent projection at c. Never substitute the current tip. Submit at height t with `1 ≤ t − c ≤ 10` or reject `nav_cutoff_lag_invalid`. Require b ≥ G − 1 and c ≥ G. The epoch must be the finalized epoch plus one. For a post-gate predecessor, verify its unique finalized packet and frozen snapshot, keep b nondecreasing and advance c strictly, at least to the prior finalization height. When crossing from a pre-gate predecessor, b must reach its old cutoff.

**N4. Verify the base.** Only the issuer or reserve operator may submit. The executor checks the proposed collateral requirement `ceil(supply × F / U)` against packet assets. The overlay submission path requires exactly 584 public bytes and verifies the bounded SP1 Groth16 proof before decoding. Zero configured size limits select defaults of 4,096 proof bytes and 16,384 public bytes. The fixed 584-byte layout still applies.

The table follows `NavReservePublicValuesV1::encode`. Integers are big-endian. Ranges include both ends.

| Byte offsets | Contents |
| --- | --- |
| 0–11 | ASCII `PFNAV001`, then u32 version 1 |
| 12–283 | Genesis, asset and profile digests (48 bytes each), policy hash (32), manifest and valuation unit IDs (48 each) |
| 284–315 | Four u64 values for V, epoch, b and c |
| 316–363 | Source observation root |
| 364–411 | Six u64 quantities for gross assets, liabilities, net assets and the cryptographic, attested and controlled portions |
| 412–439 | Source count and two triples of trust counts, all u32 |
| 440–583 | Quantity trust, valuation trust and disclosure roots, 48 bytes each |

Require 1–64 sources. Each count triple must sum to the source count. Gross less liabilities must equal verified net assets R, as must the three value portions together. Match all six identifiers, scale, epoch, permitted observation span and age. The valuation trust root must match the packet attestor root. If controlled sources are forbidden, both controlled counts and controlled value must be zero.

**N4a. Authenticate each source.** `Genesis::for_new_chain` sets `nav_authentication_height = 1`. From that height require an active overlay, the SP1 NAV reserve profile and a governed route matching the asset and profile. Reject an empty route table or missing provenance. Absent activation preserves historical replay. Genesis rejects duplicate assets and reuse of a 48-byte account commitment across sources or issuers. Keep that digest stable across server aliases, keys and epochs.

Supply one entry per source in route order. Match the lowercase TLS server name and governed request template. Require observation height in [b, c] and age at most `max_age_blocks` at t. Reject controlled counts or value. The checked sum of authenticated net values equals R before adding O.

**Selective opening.** Keep the original UTF-8 JSON response (at most 1 MiB) off chain. Preserve whitespace, ordering and unrelated fields. Parse exactly one top-level object. Require each selected member exactly once. Nested names cannot substitute. Commit a fresh secret 32-byte salt followed by the exact body under `postfiat.nav.raw_json.v1`. Independently commit ordered JSON pointer and typed value pairs under `postfiat.nav.json_pointers.v1` for `/account_commitment`, `/valuation_unit_id`, `/reserve_value` and `/timestamp`. The first two match governed hex identifiers and the last two are unsigned 64-bit integers. Publish the two digests in `response_context`. See `NavSourceEvidenceV1::disclose`. Only pre-activation replay accepts the old whole-response encoding.

**Three-party TLS profile.** Each verifier and prover jointly act as one client to an ordinary custodian server. The verifier MUST complete these steps before attesting.

1. Use [TLS 1.3](https://www.rfc-editor.org/rfc/rfc8446) with fresh X25519 shares, SNI for the pinned name, HTTP/1.1 and TLS_AES_128_GCM_SHA256 (0x1301). Reject PSK, early data, resumption, HelloRetryRequest, redirects and KeyUpdate. Bind both randoms and exact handshake bytes. Verify the server chain, hostname, validity, CertificateVerify and Finished before sending the client Finished.
2. Run malicious-secure two-party computation for ECDHE, the §7.1 SHA-256 key schedule and AEAD. Reject an all-zero shared secret. Extract the early secret with zero PSK, derive “derived”, extract the handshake secret with ECDHE, then derive “c hs traffic” and “s hs traffic” through ServerHello. Derive “finished” keys and verify transcript HMACs. Extract the master secret from the derived handshake secret and zeros. Derive “c ap traffic” and “s ap traffic” through server Finished. Use HKDF-Expand-Label with empty context for “key” (16 bytes) and “iv” (12). Never release the server secret, AES key or GHASH subkey to the prover.
3. Send the exact governed request once. Start each direction and key epoch at sequence zero. XOR the IV with the zero-padded BE64 counter and increment without gaps. Authenticate the five-byte TLSCiphertext header as AAD and verify every 16-byte tag before using plaintext. Abort on reuse or any failure. Commit 1–1,024 ordered server application records using `NavTlsSession::commit_records` before revealing the selection. Accept one complete 200 response with an unambiguous body length.
4. Prove inside the authenticated computation that the committed records decrypt to the committed body and selected paths. Bind commitments to the handshake through both Finished messages, request, ciphertext sequence and opening proof, both randoms, record count and disclosure under `postfiat.nav.tls13.x25519.aes128gcm.sha256.mpc.v1`. Destroy shares after one session. Each verifier uses a fresh session. Reject repeated randoms within a submission.

**Consensus boundary.** `signing_digest` binds issuer, hash of all 584 public bytes, server, template, response context, timestamp, net value and optional transcript. Accept one governed custodian signature without TLS or the configured quorum of distinct TLS attestors (at least two) with bound sessions. Use Ed25519 or ML-DSA-65 with `NAV_SOURCE_SIGNATURE_CONTEXT` for ML-DSA. Validators check commitments and signatures. The off-chain MPC implementation and verifier independence remain external trust requirements.

In [the N4a model](../../formal/lean/navcoin-vault/NavcoinVault/Provenance.lean), `no_unauthenticated_reserve` proves that every source in an accepted governed submission has a signature or quorum bound to its issuer, statement, account, response, value and transcript mode. `no_cross_issuer_double_pledge` proves that two admitted routes sharing a commitment must have the same issuer. Genesis also rejects repeats within one issuer. The proofs assume correct key resolution, digest and signature checks, and stable account commitments. The [differential test](../../crates/execution/tests/lean_navcoin_vault_conformance.rs) compares genesis admission and snapshot binding after SP1 decoding, including rejected duplicate signers and transcript changes.

**N5. Add eligible backing once.** Select subscription allocations retired after b and route principal credited after b from the saved view at c. Limit age at cutoff to 100 blocks and the combined row count to 1,024 before removing zero-value rows. Require the disclosed liabilities to cover the view's pending liabilities. Reject missing history, conflicting backing or stale required receipts.

Let O be the sum of selected values in NAV valuation atoms and P the preceding overlay. The execution policy requires all of the following.

```text
R = 0 implies O = 0
O ≤ floor(R × 1,000 / 10,000)
O ≤ 100,000 × V
max(O − P, 0) ≤ 10,000 × V
A = R + O = packet.verified_net_assets
```

The 10% cap uses R alone. Adding O to its own denominator would enlarge the allowance. The helper permits custom policies up to 2,500 basis points. Execution constructs the 1,000-point policy with `live_for_scale`. A positive overlay on a zero base fails `nav_overlay_zero_base`. The other cap failures are `nav_overlay_ratio_exceeded`, `nav_overlay_absolute_exceeded` and `nav_overlay_delta_exceeded`, respectively.

**N6. Bind price and supply.** Let S be the packet's circulating supply in share atoms. Require cutoff inventory ≤ S and respect the asset maximum when set. For positive S the only accepted price is `floor(A × U / S)`, and it must be nonzero. The zero-supply branch instead requires O = 0 and F = V. The inventory check is a lower bound on S. It cannot identify an omitted external claim.

The packet source root commits to the public values, selected rows, policy and totals. To reproduce it, let `H(d,x) = SHA3-384(UTF8(d) || 00 || x)`, with one zero byte. Concatenate raw digests and big-endian integers. The 216-byte payload is

```text
H("postfiat.nav_reserve_public_values_hash.v1", public_values)
|| source_observation_root[48] || R[8] || overlay_source_root[48]
|| O[8] || policy_hash[48] || A[8]
```

Hash it under `postfiat.nav_reserve_subscription_composite_source_root.v2`. The policy hash uses `postfiat.nav_overlay_policy.v1` over a u16 basis-point limit followed by five u64 values in order — absolute cap, epoch cap, age limit, zero bootstrap allowance and c. Compare against the submitted root before pinning the snapshot.

### Cross-check the commitment

This Python 3 vector starts at the public-values digest in `n01_canonical_policy_and_composite`. For its synthetic 1,000,000-atom base and 75-atom overlay, changing only the cutoff changes the policy hash and therefore the packet root. This tests encoding independently of the intake rules.

```python
from hashlib import sha3_384
from struct import pack

def digest(domain, data):
    return sha3_384(domain.encode() + b"\0" + data).digest()

def composite(cutoff):
    scale = 10**6
    policy = pack(">H5Q", 1000, 100000*scale, 10000*scale, 100, 0, cutoff)
    public_hash = bytes.fromhex(
        "2ad13ae26a86865412d7acceedc2c5a4522fb991d9e52a37"
        "b2051ea4523788a859ab4a58dd2361bfa89bafd2fd5292f3")
    payload = (public_hash + b"\x07"*48 + pack(">Q", 1000000) +
               b"\x0b"*48 + pack(">Q", 75) +
               digest("postfiat.nav_overlay_policy.v1", policy) +
               pack(">Q", 1000075))
    assert len(policy) == 42 and len(payload) == 216
    return digest("postfiat.nav_reserve_subscription_composite_source_root.v2",
                  payload).hex()

assert composite(44) == ("02954390462ecb7d793abfa1258ed98f75075d82e391dc29"
                         "1be1c84b1cad2ef216a2852835f7c315ea13af47baad3319")
assert composite(45) != composite(44)
```

**N7. Finalize, then recheck.** A submitted packet with a positive challenge window cannot finalize before t plus that window. A challenged packet cannot pass the submitted-state check. Finalization rechecks predecessor, snapshot, surviving backing, expiry and projected supply. It replaces the active snapshot and releases older pins. A later priced operation rechecks the finalized packet, issuer, profile, epoch, price, snapshot ID, custody commitment and inventory. A governed price submitted before G requires resubmission.

Age runs from c. At c + 100 the hard window still permits use. At c + 101 reject `nav_price_window_expired`. A shorter nonzero profile limit or route expiry can close earlier. Route policy must match the finalized pricing epoch and packet hash and include the execution height in its validity interval.

## 4. What a write must preserve

**N8. Project from the same origin.** First check the existing price against the prior state. Apply the requested operation on a trial ledger. Compute the changes from the prior and trial states and add them to cumulative counters. Subtract the snapshot's saved counter origins to obtain the deltas below. Commit the vault effects only if all checks succeed.

```text
gross       = flow_in + flow_out
live_supply = S + shares_added − shares_redeemed − shares_burned_direct
available   = A + credit − debit

gross ≤ 10,000 × V
O + credit ≤ min(floor(R / 10), 100,000 × V)
issued_inventory ≤ live_supply ≤ max_supply     (upper bound if configured)
ceil(live_supply × F / U) ≤ available
```

Gross flow, credit and debit are valuation atoms. Supply and inventory are share atoms. Accumulate with checked arithmetic. Reject a gross breach with `nav_epoch_flow_exceeded`, excess exposure with `nav_overlay_live_limit_exceeded`, and impossible supply, insufficient assets or inventory outside the projected bounds with `nav_reserve_undercollateralized`. A debit reduces available value but never restores the credit allowance in this projection.

Inventory includes issued family supply plus matching Asset-Orchard live totals, including related series. A series identifies claims backed by a specific source bucket. For each shared bucket separately bound (a) series inventory including shielded balances and (b) custody principal plus spread and reservation escrows by outstanding bridge atoms. These are overlapping views of the same assets. Adding them would double-count custody.

## 5. Which counters move?

**N9. Classify the write.** Let `claim(x) = ceil(x × F / U)`. For y settlement atoms, compute L and H as the floor and ceiling of `y × V / W`. The executor credits at most L, charges outflows at H and measures route volume as the greater of H and the rounded claim on the share change.

| Operation | Effect on the projection |
| --- | --- |
| Route subscription or reserve funding | Match the principal increase to source custody. Add L to credit, the observed share increase to shares added and route volume to flow in. Funding can add no shares. |
| Route redemption | Add H to debit, the share reduction to shares redeemed and route volume to flow out. |
| Direct `NavMintAtNav` | Use existing authorized capacity. Increase issued inventory without adding the minted shares again to S. Count the claim as inflow, raised to H for a larger settlement. Credit L only for a matching newly retired allocation. |
| Direct `NavRedeemAtNav` | Debit the owner's shares, create a claim and record the direct burn. Debit the recorded claim once. Count the greater of that debit and the rounded claim as outflow. |
| Private primary path | The governed guard refuses issue with `nav_overlay_backing_invalid` because the witness carries pooled settlement only. Private redemption uses the rounded-up settlement debit and adjusts inventory for the burned shares. |

New backing admitted by `admit` must credit at least 10 × V. Adding a new key beyond 1,024 unreconciled entries fails `nav_intake_limit_exceeded`. This is an intake rule for backing, separate from a route's order minimum.

**N10. Enforce the direct mint and settlement checks.** The direct mint handler checks issued supply plus amount against circulating supply and any asset cap before credit. It blocks overdue pending redemptions when a positive settlement deadline has passed. With vault safety active, the facility inventory path rejects a paused or value-disabled route with `pftl_uniswap_route_paused`.

For bridge settlement match the exact rounded amount, asset, bucket, subscription purpose and accepted consumer ID. The matcher allows an asset-wide consumer as well as recipient and recipient-order forms. A mint needs an unretired allocation. Reuse fails `vault_bridge_allocation_retired`. Settlement of a redemption needs an already retired subscription, remaining release capacity and eligible receipts. Use the claim's recorded price even after refresh. A payout proof on another chain is a separate question. See [the bridge specification](bridge-core-v1.md).

**N11. Handle impairment.** If backing is invalidated, `impair` flags the flow and halts the affected NAV asset. Recovery requires an authorized unhalt, a new base at or after the incident, active tracked buckets at 10,000 basis points and successful evidence and capacity checks. A stale receipt or expired price alone does not erase a pending claim.

## 6. Replay a price through two failures

The following sequence follows `Chain::epoch8`, `Chain::traded` and `n15_gross_equality_recovery_and_no_route_reset`. Amounts are whole units with U = V = 1,000,000 and F = 1,000,000. The fixture freezes cutoff 1,000, submits at 1,005 and finalizes at 1,010. R = 100,000 and O = 1,000 give A = S = 101,000 in whole units.

| Height | Accepted action | Supply | Gross flow since cutoff |
| ---: | --- | ---: | ---: |
| 1,010 | Activate epoch 8 | 101,000 | 0 |
| 1,012 | Subscribe 2,000 | 103,000 | 2,000 |
| 1,015 | Subscribe 3,000 | 106,000 | 5,000 |
| 1,018 | Redeem 1,000 | 105,000 | 6,000 |
| 1,025 | Redeem 1,000 | 104,000 | 7,000 |
| 1,026 | Subscribe 3,000 | 107,000 | 10,000 |

**Gross limit.** The last subscription is allowed at equality. Rotating the route at 1,028 cannot reset counters. Redeeming 10 at 1,029 would lower net issuance but raise gross flow to 10,010. It fails with no change to the tested ledger. A fresh reconciled snapshot permits new business.

**Exposure limit, independent case.** At V = 1, R = 100,000 and O = 9,995, a credit of 10 takes exposure to 10,005. Gross flow of 10 fits easily. Exposure exceeds the 10,000 ceiling by five. The executor refuses this write even with ample assets for current claims.

**Rounding attack.** At U = V = W = 1,000,000 and F = 1,000,001, subscribing 100 share atoms costs 101 settlement atoms. Under the old ceil rule, 100 separate one-atom redemptions could debit 200 atoms. After activation they debit 100 in total. The test holds the multiplier at 10,000 basis points to isolate rounding.

## 7. Rule → code → test

Paths are under `crates/`. Run `cargo test -p postfiat-execution --lib -- nav_overlay::tests:: navcoin_vault_safety::` for the accounting cases. The overlay fixture calls `bind_submission` with synthetic proof bytes. Its accounting results cannot establish cryptographic verification.

| Rules | Code | Focused regression |
| --- | --- | --- |
| N1–N2 | `execution/src/nft_escrow_asset_execution.rs` gate and `execution/src/nav_vault_asset_execution.rs` · `vault_bridge_settlement_atoms_with_mode` | `execution/src/nav_overlay_tests.rs` · `private_price_gate_uses_genesis_first`, `execution/src/navcoin_vault_safety_tests.rs` · `public_redeem_rounding_follows_activation_height`, `split_redemption_cannot_extract_rounding_atoms_after_activation` |
| N3–N4 | `execution/src/nav_overlay.rs` · `submit`, `derive_overlay` and `execution/src/nav_sp1_verifier.rs` · `verify_bounded_sp1_groth16` | `execution/src/nav_overlay_tests.rs` · `n17_lag_eviction_restore_corruption`. Separate proof fixtures in `execution/src/nav_sp1_verifier.rs` · `nav_sp1_known_good_fixture_verifies_and_binds`, `nav_sp1_rejects_tampered_proof` |
| N4a | `types/src/nav_provenance.rs` · `validate_nav_reserve_routes` and `execution/src/nav_provenance.rs` · `verify` | `execution/src/nav_provenance_tests.rs` · `source_tests` and `types/src/nav_provenance.rs` · `legacy_nav_json_and_signing_bytes_are_unchanged` |
| N5–N6 | `nav_reserve_protocol/src/lib.rs` · `nav_reserve_subscription_composite_source_root_v2` and `execution/src/nav_overlay.rs` · `bind_submission` | `nav_reserve_protocol/src/lib.rs` · `n01_canonical_policy_and_composite`, `n04_n05_independent_caps`, `n06_price_and_policy_bounds` |
| N7–N9 | `execution/src/nav_overlay.rs` · `finalize`, `active`, `projected`, `account`, `capacity` | `execution/src/nav_overlay_tests.rs` · `n10_shared_bucket_order_and_orchard_capacity`, `n14_multi_issuance`, `n16_window_expiry_and_refresh`, `n21_same_block_gross_and_exposure` |
| N10–N11 | `execution/src/nav_vault_asset_execution.rs` · `apply_nav_mint_vault_bridge_settlement`, `apply_nav_redeem_vault_bridge_settlement` and `execution/src/nav_overlay.rs` · `impair` | `execution/src/navcoin_vault_safety_tests.rs` · `b23_mint_route_rule_follows_activation_height`, `execution/src/nav_overlay_tests.rs` · `n22_claim_survives_refresh_settles_once`, `impaired_bucket_accepts_claim_and_resumes_same_series_after_reproof` |

## Appendix: Academic Literature & Standards

1. [Provisions: Privacy-Preserving Proofs of Solvency for Bitcoin Exchanges](https://eprint.iacr.org/2015/1008) — Gaby G. Dagher, Benedikt Bunz, Joseph Bonneau, Jeremy Clark, Dan Boneh (2015).
2. [DECO: Liberating Web Data Using Decentralized Oracles for TLS](https://arxiv.org/pdf/1909.00938) — Fan Zhang, Deepak Maram, Harjasleen Malvai, Steven Goldfeder, Ari Juels (2020).
3. [Regulation (EU) 2022/858 — Pilot Regime for Market Infrastructures Based on DLT](https://www.kdpw.pl/uploads/attachments/tresc-rozporzadzenia-dlt-pilot-regime-wersja-angielska.pdf) — European Parliament and Council (2022).
4. [The High-Frequency Trading Arms Race: Frequent Batch Auctions as a Market Design Response](https://ericbudish.org/files/high_frequency_trading_arms_race.pdf) — Eric Budish, Peter Cramton, John Shim (2015).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Solvency compares assets with complete liabilities while preserving customer privacy. | The overlay bounds projected claims and includes shielded inventory. Genesis reserves each governed account commitment once. | `crates/execution/src/nav_overlay.rs` · `projected` and `crates/types/src/nav_provenance.rs` · `validate_nav_reserve_routes` | No global liability inclusion proof. Custodians must identify accounts consistently across issuers. |
| 2. An oracle must bind a disclosed value to an authenticated source and its context. | Governed routes require a custodian signature or a TLS verifier quorum over the committed response, selected paths and proof statement. | `crates/execution/src/nav_provenance.rs` · `verify`, `authenticate` | Attestor independence and correct off-chain TLS verification remain trust assumptions. Only historical replay permits an unprotected route. |
| 3. DLT market infrastructure involves operator responsibilities and admission conditions. | Eligibility and settlement checks constrain local vault operations. | `crates/execution/src/nav_vault_asset_execution.rs` · `apply_nav_redeem_vault_bridge_settlement` | These checks establish no regulatory status, permission or legal finality. |
| 4. Periodic uniform-price clearing reduces the advantage of continuous time priority. | The vault uses an epoch price and accumulates gross flows per write. | `crates/execution/src/nav_overlay.rs` · `finalize`, `account`, `projected` | An epoch observation is no batch auction. Transaction order can still determine who receives remaining capacity. |
