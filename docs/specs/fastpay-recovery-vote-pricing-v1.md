# FastPay recovery committee vote verification pricing v1

> **[FastPay v2](fastpay-v2.md) replaces this document.** It describes FastPay as it runs until version 2 starts.

**Proposed consensus change and local admission policy for `postfiatl1v2@c845b0632`.** Source locations below refer to that snapshot. The rules, new declarations and acceptance tests are a specification. They have no effect on an unmodified validator.

## 1. Executive summary

**Restore confirmation capacity.** A compact FastPay decision can carry zero votes and cause the validator to verify 25 stored votes plus two owner signatures. The legacy gate charges 770 units for those 27 checks. A 27-unit reservation raises capacity from **3 to 56 full confirmations per block** and from **81 to 1,512 verifications** in one pass. These figures assume the default compact root profile, one ML signature per owner authorization, independent orders and no competing work. Holders need no extra gas balance.

**Close denial-of-service gaps.** Close the non-root bypass, price committee signatures by scheme, meter admission before dry runs, stop re-executing halved batches and reject duplicate reveals before verifying them. SLH-DSA committee pricing is **defensive only**. At `c845b0632` a validator epoch can enter emergency mode, but a FastPay committee cannot use SLH-DSA (§1.3).

The change spans **five crates** — types, mempool DAG, execution, node and Cobalt for governance activation (§8.1). The canonical algorithm in §3 enforces per-filing canonical bytes, batch bytes and verification work independently.

### Defect-to-Fix Summary

| Current defect | Direction | Controlling step in §3 |
| --- | --- | --- |
| Fixed settlement allowance and doubled decision charge | over-charge | Steps 2–3 reserve the profile bound and charge the resolved decision branch once. |
| Reveal charged twice despite one execution pass | over-charge | Step 2 counts each ordered reveal once outside the rejected-fee multiplier. |
| Count-only committee pricing would treat a costly signature as one ML check | under-charge | Step 3 prices every checked vote or attestation under its authenticated committee scheme. |
| Compact expansion failure contributes zero in the estimator | bypass | Step 1 refuses any frame that fails canonical expansion. |
| Non-root or empty-effect shortcuts skip shared checks | bypass | Step 1 runs on both profiles even when either list is empty. |
| Direct work can escape the combined budget | under-charge | Step 3 adds every first-anchored certificate once to external work. |
| Unmetered recovery admission and repeated failed attempts | amplification | Step 4 atomically reserves queue and attempt capacity before candidate verification. |
| Over-budget selection halves and executes the prefix again | wasted work | Step 4 tests each increment before execution and defers entries that do not fit. |
| Different quorum subsets can repeat verification of one reveal | wasted work | Step 5 rejects an existing (lock, order digest) pair before checking that filing’s signatures. |
| Late failures consume verification work without settlement | amplification | Step 5 invalidates the block on the first breach of either rejection ceiling. |

### Symbol & Notation Glossary

Work is in verification units (VU). One ML verification costs one VU. Counts, heights, byte lengths and VU use checked `u64` after conversion from Rust lengths. Subscripts `wire` and `floor` denote alternative estimates of the same subtotal. Never add those estimates to its stateful charge.

| Symbol | Meaning and type or units | Definition |
| --- | --- | --- |
| `h`, `H` | Target block height and optional first pricing height | §6 |
| `s`, `t` | Active validator scheme and authenticated committee scheme, respectively (`SignatureScheme`) | §§1.3, 6 |
| `ℓ`, `V(t)`, `W(ℓ,t)` | Expanded signature hex length in bytes, scheme weight and length-adjusted weight in VU per signature | §2.1 |
| `c`, `r`, `x` | Certificate, decision request and any owner-bearing signed order or certificate | §2.1 |
| `O(x)`, `o` | Owner VU for a witness and specifically `O(r.signed_order)` | §§2.1, 2.3 |
| `N`, `p`, `q` | Profile voter cap, actual roster size and required quorum in members | §2.2 |
| `n`, `m` | Supplied items in a codec vector and cancel attestations in a request, in entries | §§5.1, 2.4 |
| `votes`, `att`, `U` | Vote sum, attestation sum and one decision's stateless upper bound in VU | §§2.3–2.4 |
| `L`, `E`, `R`, `C`, `K` | Block limit, one edit slot, both slots, regular capacity and ordered recovery cap in VU | §4.1 |
| `A`, `D` | Non-Lane work before doubling and other Lane work already doubled, in VU | §4.1 |
| `f[i]`, `F`, `X`, `T` | Ordered filing reservation at index `i`, ordered recovery sum, external direct work and total transparent work in VU | §§3, 4.1 |
| `Y` | Fixed external reservation in VU for a partial check, zero for full blocks | §§3, 3.3 |
| `FIT` | Boolean capacity predicate for a given pair of work subtotals and edit credits | §3 |
| `a`, `d`, `z` | Ordered filing count, first-anchored effect count and occupied edit slots | §3 |
| `P`, `B`, `G` | Protected edit work in VU, protected edit bytes and nontransparent payload work in VU | §§3, 4.1 |
| `j`, `Z`, `Zmax` | Rejected filing count, their reserved VU and the rejection ceiling in VU | §§3, 4.3 |
| `pending`, `in_flight`, `attempted` | Local queue occupancy, outstanding reservations and cumulative attempt debits in VU | §3.1 |
| `b`, `J`, `k`, `[n>0]` | Compact bytes, JSON bytes per entry, entry count and 0/1 indicator of a nonempty list | §5.1 |
| `C(25,17)` | Binomial coefficient (number of subsets), distinct from capacity `C` | §7 |

### 1.1 What the snapshot charges

| Path at `c845b0632` | Accounting and consequence |
| --- | --- |
| Ordered reveal | `crates/mempool_dag/src/lib.rs:490-496` adds owner work and the vote count. Each vote costs one regardless of scheme. `crates/mempool_dag/src/lib.rs:515` doubles the sum. A 25-vote ML reveal costs 52. |
| Direct effect | `crates/node/src/account_block_budget.rs:18-36` uses the same count in `owner_and_votes` and `anchored_work`, once. The same certificate costs 26. Missing certificates are errors. |
| Ordered decision | `crates/mempool_dag/src/lib.rs:498-515` reserves `2 × 128 + 128 = 384` for settlement and takes the maximum of that and the attestation count. One ML owner gives `2 × (1 + 384) = 770`. Three cost 2,310. Four cost 3,080, eight above 3,072. Neither the stored vote count nor the attesting suite enters the price. |
| Rejected-fee pass | The transfer, payment, asset and swap arms can claim a rejected fee. `TransparentInput::Lane` calls its executor once and returns the receipt directly. The escrow, NFT and offer arms each invoke a separate rejected-fee claim after a failed execution (`crates/node/src/execution_actions.rs:509-629`, especially lines 578–586). |
| Bad compact frame | The estimator silently continues on expansion failure (`crates/mempool_dag/src/lib.rs:462-468`). Its zero contribution is a defect in that helper. Reference validation separately calls `canonical_bytes()` and can refuse the frame (`crates/mempool_dag/src/lib.rs:750-764`). |
| Missing enforcement | `crates/mempool_dag/src/lib.rs:535-543` skips non-root chains. `crates/node/src/account_block_budget.rs:148-156` also skips empty effects. `crates/node/src/execution_actions.rs:289-320` bypasses the budget on non-root chains but checks a root transparent batch even with no effects. |
| Local load | `crates/node/src/mempool_proposals.rs:1075-1142` checks global count and transaction ID. The local `account_debit` match covers only the two deposit variants. Recovery gets neither sender limits nor a lock key or work cap before dry run. `crates/node/src/mempool_proposals.rs:4521-4566` selects by count and bytes before execution. `crates/node/src/mempool_proposals.rs:4773-4795` can rebuild half the selection after the work has already been done. |

### 1.2 Which signatures actually run

The ordered executor computes the original ID, checks the filing era and expands compact bytes (`crates/execution/src/fastlane_primary.rs:105-155`). It resolves policy, committee epoch, registry root, domain and order window at `crates/execution/src/fastlane_primary.rs:49-90`. Either root accounts or an active recovery-v2 gate selects v2. Legacy v1 refuses attestations (`crates/execution/src/fastlane_primary.rs:342-442`).

The next five paths are in `crates/execution/src/owned_transfer_recovery.rs`.

* **Reveal.** V2 finds the existing `(lock_id, order_digest)` before verification, then verifies the owner and the votes and only then returns the stored record (`crates/execution/src/owned_transfer_recovery.rs:1935-1995`). V1 compares certificate digests after verification (lines 1316–1403). A second quorum subset can have a different certificate digest.
* **Confirm.** V2 authenticates the signed request at lines 2045–2052, selects the reveal at 2075–2100 and applies its transfer or unwrap at 2101–2125. The apply functions call certificate verification at 907–934 and 999–1023. That checks the retained owner and iterates the votes (718–767 and 787–834). The request need not repeat the original witness. Owner continuity survives an eligible key replacement (1594–1618 and 1722–1726).
* **Cancel.** Absent a matching reveal, v2 checks overlap, re-admits the order at expiry and verifies attestations (2133–2166). Admission authenticates the owner again (542–558 and 641–657). Every attestation must verify (1836–1884).
* **Replay.** V2 authenticates the request before returning an owner-bound matching fence (2054–2067). Legacy v1 can return a fence without authentication and skips the separate request check on confirmation (1420–1453 and 1468–1531). V1 pricing below conservatively covers this smaller workload.
* **Quorum.** `verify_fastpay_votes_v3` scans the list, rejects duplicate or unknown voters and counts successful verifications (`crates/execution/src/owned_transfer_recovery.rs:377-412`). Before strict vote activation (§6), 24 valid votes and a forged last vote pass a quorum of 17. A failed last **cancel attestation** rejects the whole request.

### 1.3 The emergency boundary

`ACTIVE` is ML-DSA-87 and `EMERGENCY` is SLH-DSA-SHA2-256s (`crates/types/src/validator_profile.rs:18-19`). `ValidatorEpoch.scheme` is a field. `Change::Retire` changes it to `EMERGENCY` (`crates/types/src/validator_profile/changes.rs:50-54`, `crates/types/src/validator_profile/changes.rs:97-98`). `check_fastpay_signing_height` stops signing on everyday retirement or a different epoch suite (`crates/node/src/fastpay_recovery_node.rs:2602-2628`).

A FastPay recovery committee has a separate history. Its `scheme()` permits only uniform ML-DSA-65 or `ACTIVE` (`crates/types/src/fastpay_recovery_types.rs:245-267`). `OwnedAccountAuthority::committee_scheme` selects 65 for legacy and 87 otherwise (`crates/execution/src/owned_transfer.rs:422-426`). `committee_key_scheme` and `verify_committee_key` accept only ML committee keys (`crates/types/src/validator_profile.rs:318-330`). **Retirement cannot turn stored ML votes into SLH votes.** Pricing v1 retains those restrictions. The 128-fold weight protects against a future pricing mismatch. No SLH committee is executable at this revision.

## 2. Normative verification units

Use checked `u64` arithmetic for all sums, products and counters. Reject overflow. Convert lengths with `u64::try_from` before arithmetic. Reject conversion failure, underflow, impossible shapes and unknown required committees. Division floors. No timing measurement enters validation.

### 2.1 Shared primitives

`ROOT`, `EVERYDAY` and `SUCCESSOR` are SHA2-256s, ML-DSA-87 and SHAKE-256s respectively (`crates/types/src/root_accounts.rs:10-12`). Keep `ROOT_VERIFY_FEE = 128`, `DEFAULT_VERIFICATION_UNITS = 4096`, `MAX_ROOT_RPC_BYTES = 128 × 1024`, `everyday_work` and `approval_work` unchanged (`crates/types/src/root_accounts.rs:54-78`). The four enum variants and public imports are in `crates/crypto_provider/src/signature.rs:61-68` and `crates/crypto_provider/src/lib.rs:14-27`.

Add these pure functions in `crates/mempool_dag/src/lib.rs`. The crate already depends on both providers of the inputs.

```rust
use postfiat_crypto_provider::{SignatureScheme, SLH_DSA_256S_SIGNATURE_BYTES};
use postfiat_types::root_accounts::ROOT_VERIFY_FEE;

pub fn validator_sig_units(scheme: SignatureScheme) -> u64 {
    match scheme {
        SignatureScheme::MlDsa65 | SignatureScheme::MlDsa87 => 1,
        SignatureScheme::SlhDsaSha2_256s | SignatureScheme::SlhDsaShake256s => ROOT_VERIFY_FEE,
    }
}

pub fn wire_validator_sig_units(signature_hex_len: usize, active_scheme: SignatureScheme) -> u64 {
    validator_sig_units(active_scheme).max(
        if signature_hex_len >= 2 * SLH_DSA_256S_SIGNATURE_BYTES {
            ROOT_VERIFY_FEE
        } else {
            1
        },
    )
}
```

Write `V(t)` and `W(ℓ,t)` for these functions, substituting `s` for `t` during wire estimation. Length means bytes of the expanded hex string. Length can raise the reservation, never authorize a scheme. A short malformed ML frame still weighs one and must fail the applicable format or signature check. An SLH-width frame weighs at least 128 even before roster lookup.

Write `O(x) = direct_owner_work(x.owner_signature_hex.len())` after matching the transfer or unwrap variant. The existing ladder (`crates/mempool_dag/src/lib.rs:343-356`) is exact for pricing.

| Hex length | Units |
| ---: | ---: |
| 0–59,583 | 1 |
| 59,584–68,837 | 128 |
| 68,838–119,167 | 129 |
| 119,168 or more | 256 |

`OwnedTransferCertificateV3` and `OwnedUnwrapCertificateV3` each carry their own owner witness and votes (`crates/types/src/fastpay_recovery_types.rs:1146-1153`, `crates/types/src/fastpay_recovery_types.rs:1194-1201`). Match `FastPayCertificateV1` and `FastPaySignedOrderV1` at lines 1250–1261. Use `request.signed_order` and `request.cancel_attestations` (1320–1329), with `FastPayCancelAttestationV1.signature_hex` (1430–1442).

### 2.2 Scope, height and frame validity

Use `rules = genesis.fastpay_profile_rules_at(h)` and `N = rules.voter_limit(root_profile)` (`crates/types/src/core_chain.rs:602-609`, `crates/types/src/fastpay_recovery_types.rs:69-131`). Check the actual chain profile against the presence of `owner_key_epoch`. A sender cannot select the larger legacy bound by omitting the field.

| Profile | Valid tags | Voters or attestations | Inputs |
| --- | --- | ---: | --- |
| Root before compact | 6, 7 | `FASTPAY_LAUNCH_COMMITTEE_CAP = 7` | `FASTPAY_PROFILE_INPUT_CAP = 16` |
| Root from compact | 9, 10 | `FASTPAY_COMPACT_COMMITTEE_CAP = 25` | `FASTPAY_COMPACT_INPUT_CAP = 64` |
| Non-root | 6, 7 | `MAX_FASTPAY_RECOVERY_VALIDATORS = 128` | `MAX_OWNED_INPUTS_PER_TRANSFER` |

The other bounds remain `MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK = 64`, `MAX_FASTPAY_RECOVERY_REVEALS = 4_096` and `MAX_FASTPAY_VERSION_FENCES = 65_536` (`crates/types/src/fastpay_recovery_types.rs:50-67`). For an actual roster of size `p > 0`, `q = p − floor((p − 1)/3)` by `FastPayRecoveryCommitteeV1::expected_quorum` (326–328). Use the roster's quorum, never the cap's quorum, to validate signatures.

Before estimating, call `check_fastpay_filing_form(root_profile, rules)`, enforce canonical encoding and call `expanded()`. Return `Err(AvailabilityError)` on any error or residual compact variant. Never skip an entry. Keep the original transaction ID. Tags 6 and 7 encode the legacy envelope. Tags 9 and 10 contain their own canonical bytes (`crates/types/src/fastswap_types.rs:1142-1215`, `crates/types/src/fastswap_types.rs:1259-1262`). The compact codec fixes `MAX_ITEMS = 25`, `MAX_INPUTS = 64`, `FASTLANE_PRIMARY_COMPACT_REVEAL_TAG = 9` and `FASTLANE_PRIMARY_COMPACT_DECISION_TAG = 10` (`crates/types/src/fastpay_compact_filing.rs:37-63`).

### 2.3 Certificates and decisions

Use the active validator scheme `s` from §6 for wire estimation. For stateful pricing use the authenticated scheme `t` of each actual committee, including historical ones. Evaluate the same functions with the indicated scheme.

```text
votes(c,t)               = Σ W(ℓ,t) over signatures in c.votes
att(r,t)                 = Σ W(ℓ,t) over signatures in r.cancel_attestations
direct_effect_units(c,t) = O(c) + votes(c,t)
reveal_units(c,t)        = O(c) + votes(c,t)
```

Charge every supplied vote once, including redundancy. A `FastPayVersionFenceV1` supplied as a direct effect must carry a confirmed consensusless certificate (`crates/node/src/block_replay_wallet.rs:3640-3673`). Charge it to external work only. Tags 6 and 9 charge the ordered recovery subtotal. Neither receives a rejected-fee multiplier.

Resolve decisions from the ordered parent view in §3. The four relevant ledger fields are in `crates/types/src/market_nav_asset_types.rs:3855-3861`. Resolve the order committee exactly as `fastpay_recovery_context` does. For a cancellation use `fastpay_cancel_relevant_committees`, including the root last-committee fallback. Two or more relevant committees mean `NotYetValid`. With no relevant committee, v2 permits cancellation only on non-root chains with an empty attestation list (`crates/execution/src/owned_transfer_recovery.rs:1778-1805`, `crates/execution/src/owned_transfer_recovery.rs:1842-1854`). V1 requires an empty list and does not select a cancel committee. In either permitted case with no roster, use zero for the attestation sum without calling `scheme()`. An ambiguous or missing required roster fails pricing before signatures.

For tags 7 and 10 put `o = O(r.signed_order)`. Select the first applicable branch.

| State | Stateful charge |
| --- | --- |
| Exact fence on `(lock_id, inputs)` | `o + max(1, att(r,t))`. Use the order committee for this unused list. Preserve replay authorization. |
| Confirm with retained certificate `c` | `o + O(c) + c.vote_count() × V(order_committee.scheme()?)` |
| Cancel without a reveal | `2 × o + att(r,cancel_committee.scheme()?)` |

For confirmation reproduce the executor's sort and deduplication. V2 sorts by order digest then certificate digest and deduplicates by order digest. V1 uses certificate digest alone. Conflicts, a different operation, digest or inputs, or a failed owner match must never fall through to cancellation. Use the selected certificate's actual vote count, including surplus votes. Confirm does not verify accompanying attestations. Their bytes and stateless reservation still count. A retained vote's verification algorithm is fixed by the authenticated roster regardless of its length.

### 2.4 Stateless bound and its proof

For `m = r.cancel_attestations.len()`, after the profile checks, compute

```text
U = 2 × o + max(max(m,N) × V(s), att(r,s))
```

When all attestation widths cost at most `V(s)`, this reduces to `2 × o + max(m,N) × V(s)`. The outer maximum covers oversized cross-suite signatures. With one-unit owners the ordinary bounds are 9, 27 and 130 for launch, compact and legacy. They are upper bounds, not claims that every cancellation consumes a full roster.

Require **stateful charge ≤ U** before crypto. Verify `c.vote_count() ≤ N`, `O(c) ≤ o` and that each resolved committee weight is at most `V(s)`. Reject an invariant violation, never truncate the charge. The owner inequality follows for valid retained V3 witnesses here because legacy uses ML-DSA-65 and the root epoch and object-key paths require ML-DSA-87 (`crates/execution/src/owned_transfer_recovery.rs:189-237`, `crates/execution/src/owned_transfer.rs:446-508`). Compare weights explicitly even when keys differ. The confirm sum is then bounded term by term. Cancellation is bounded by the wire sum. Replay uses at most that sum or one plus a single owner. A malformed lookup that cannot be classified fails before verification.

A stateless reference receives the height context and payload, without the ledger's committee history, retained certificates or cancel horizon. A claimed epoch cannot authenticate its own roster. Keep `s` for the wire bound and defer only the capacity comparison expressly permitted in §3 step 2. For example, a 17-vote compact ML confirmation reserves 27 and costs 19. Replacing `N` with quorum would miss a retained full certificate.

## 3. Canonical validation algorithm

This is the sole decision procedure for pricing v1. All callers resolve activation first. Once active, local admission and selection enter at step 4 and invoke the common checks per trial. Other callers proceed in order and skip step 4. Sections 2 and 4 define the operands. Sections 3.1–3.4 map the steps to callers. A reference can reject a batch or pass it on for stateful validation. Only a successful full pass can establish block validity.

Inputs are genesis, certified parent and governance at that parent, target height, original payload and complete first-anchored effect list. A standalone reference has only the derived §6 context and the supplied bytes. If effects are unavailable there, check the payload alone and repeat steps 1–2 with all effects before step 3. Local admission also supplies a versioned queue and its checkpoint. Every failed requirement aborts the current trial and discards its overlay, including prior writes, fees, fences, receipts and tentative counters. Local attempt and failure debits survive a failed verification.

```text
Resolve H from genesis and the certified parent's governance (§6).
If H is absent or h < H, return the historical result for this caller.

1  Resolve context and validate shape
   Resolve profile, rules, s, N, L, E, R, C, K. Use both lists even if empty.
   Check payload count and byte caps, §2.2 forms, canonical IDs and expansion.
   Check declared locks against orders. Count ordered reveals and decisions as a.
   Reject repeated (lock_id, order_digest) reveals or repeated decision locks in the batch.
   Validate effect shape, order and uniqueness (§3.3). Require d ≤ 64.
   For each effect require a confirmed consensusless certificate.
   Compute A and D for transparent payloads, or G for other payloads (§3.3).
   Set Y = 0 except for a partial check with disjoint fixed work (§3.3).
   Determine provisional edit credits (z,P,B) by §4.1. Use zeros without edits.

   Throughout steps 2, 3 and 6, FIT(F,X,z,P,B) means all applicable tests pass:
       X ≤ C and F ≤ K
       transparent: T = 2 × A + D + F + X
                    T ≤ L − (2 − z) × E and T − P ≤ C
                    serialized batch bytes − B ≤ 786,432
       other:       a = 0 and X + G ≤ L
   Keep the independent payload and per-edit byte caps in every pass.

2  Stateless preflight
   F_wire = sum of reveal_units(c,s) for ordered reveals + sum of U for decisions
   X_wire = Y + sum of direct_effect_units(c,s) for all d effects
   If V(s) = 128 require a ≤ 1, regardless of available capacity.
   Abort immediately on arithmetic or byte errors.
   If FIT(F_wire,X_wire,z,P,B) fails on work:
       Require V(s) = 128. This is the only emergency fallback.
       For every supplied certificate use O(c) + votes(c,MlDsa65) as its floor.
       F_floor = sum of ordered reveal floors + sum of (o + 1) for decisions
       X_floor = Y + sum of all direct certificate floors, including when a = 0
       Require FIT(F_floor,X_floor,z,P,B), keeping all other work and bytes fixed.
   Retain the original wire bounds. Reference-only calls stop here pending state.

3  Resolve and reserve before any recovery or direct signature
   For admission use the versioned checkpoint (§3.1). Otherwise require the
   matching parent, remove speculative credits, apply beginning pruning and
   project exact direct fences for lookup only (§3.4).
   Authenticate every required roster. Require V(t) ≤ V(s) for each.
   For each direct certificate require its stateful charge ≤ its wire charge.
   X = Y + sum of direct_effect_units(c,t) for those certificates, each once.
   For each ordered filing i in execution order:
       f[i] = reveal_units(c,t) or the first matching decision charge in §2.3
       Require f[i] ≤ its own wire charge (U for a decision), including after the fallback.
   F = sum of f[i]. Require FIT(F,X,z,P,B) before reconciliation or verification.
   Freeze these stateful reservations for this trial. Never use a floor as an execution charge.

4  Local gates only
   Admission: run steps 1–3 on the candidate alone against the FastLane checkpoint
   after the cheap key and stale-entry filters (§3.1). Run §4.3 cheap checks.
   Atomically require pending + in_flight + F ≤ 4 × K, owner failure units plus
   that owner's in-flight work + F ≤ K, and attempted + F ≤ 4 × K.
   Reserve key and occupancy, debit attempted by F, then dry-run the filing.
   Require an accepted receipt. Append on the same snapshot only.
   Release holds per §3.1 and return.
   Selection: preflight required effects alone, then try each dependency-ready
   increment through steps 1–3 on the tentative prefix before executing that entry.
   On capacity failure defer without execution. Never halve for work (§3.2).
   Discard rejected recovery trials. Commit tentative totals only on acceptance.
   Freeze the proposal and run steps 1–6 independently in block order, skipping
   step 4. Rebuild on any changed input or failed simulation. Return only success.
   Received blocks, certified apply and replay skip step 4.

5  Execute on a private overlay
   Set j = Z = 0 and derive Zmax (§4.3). Follow §3.4 in a single ordered pass.
   At each direct effect verify and settle it exactly once.
   Any invalid direct effect aborts the block. Preserve other families' rules.
   At each ordered filing reclassify against staged state before verification.
   Abort on an unpriceable branch or a charge above f[i]. Keep f[i] if lower.
   Before signatures run §4.3 cheap checks. Reject a recorded reveal pair.
   Map priceable filing failures to rejected receipts without applying their writes.
   Immediately after each rejected ordered recovery receipt:
       j += 1, Z += f[i]
       Require j ≤ 2 and Z ≤ Zmax (§4.3) immediately. Never refund F.

6  Post-execution validation
   Recompute (z,P,B) from actual eligible successes in original batch order.
   Require success of any ticket and FIT(F,X,z,P,B).
   If V(s) = 1 also require FIT(F_wire,X_wire,z,P,B).
   For a fresh local proposal require j = 0. Finish end pruning and existing checks.
   Return staged results. Only a successful commit publishes them atomically.
```

Only step 2 can defer an excessive wire estimate. A fixed external reservation in a partial check remains in every external subtotal (§3.3). Every direct or revealed vote still costs at least one and retains the length floor. Every decision costs at least one owner plus one unit even if it ignores all attestations. Emergency validation always uses the full stateful totals with final edit credits. In ML mode the wire gate also binds with final credits. Neither mode refunds unused reservations to another filing.

| Ordered filings | No direct effects | With direct effects, including mixed ordinary work |
| --- | --- | --- |
| Zero | `F_wire = F = 0` and `X = Y`. Check ordinary work, edits and bytes. | Direct-only blocks use `F = 0`. Test the entire `X` alongside ordinary work or `G`. Step 2 tests the floor if emergency `X_wire` is too high. |
| One | Test the filing against `K` and the shared budget including `Y`. Emergency may defer an inflated wire estimate to step 3. | Test the same filing plus all effects together, including both floors if needed. Only the ordered filing consumes `K`. |
| Two or more | ML must fit both sums independently with `Y` unchanged. Emergency rejects before signatures. | Same count rule. ML must also fit all external work in each pass. Effects never consume an ordered count slot. |

For a default emergency compact decision, `U = 2 + 25 × 128 = 3,202` exceeds 3,072. A historical full ML confirmation costs 27. With one full ML direct effect the combined reservation in step 3 is 53. With no edits, 3,018 additional ordinary units fit and 3,020 fail in step 3 despite passing the step 2 floor. The effect alone reserves 3,201 on the wire and resolves to 26. An assumed 17-SLH-vote confirmation costs 2,178, while a full one would require at least `3,202 + 1,024 = 4,226` genesis units. Neither changing the limit nor passing a synthetic arithmetic test enables an SLH committee.

### 3.1 Admission

Implement §3 step 4 in `admit_fastlane_primary_to_mempool` (`crates/node/src/mempool_proposals.rs:1012-1172`). Use one coherent parent, governance snapshot, next height and pending version. Retain the early form check, canonical ID, global 1,024-entry limit and version-conflict handling. The existing limits are in `crates/node/src/lifecycle_queries.rs:13-14`.

1. Before building a pending checkpoint, expand the candidate, derive its lock from the order and compare with the declared lock. Compute the order digest with `fastpay_transfer_order_digest_v3` or `fastpay_unwrap_order_digest_v3` (`crates/execution/src/owned_transfer_recovery.rs:40-53`). Reject a second pending reveal for the same `(lock_id, order_digest)`, a second decision for that lock, an already recorded pair, or an exact fenced lock and input list. Compare semantic keys even when transaction IDs differ. Include concurrent in-flight keys in this local check and release an in-flight key on failure.
2. Rebuild pending keys and costs in queue order after a parent, rules or pending-version change. Remove stale entries, including decisions whose `submitted_at_height` has passed. Keep only the first admissible entry per key. Run this filter before a cold pending-view rebuild and before the two-ledger comparison in `crates/node/src/mempool_proposals.rs:2324-2351`. The view caches by execution inputs and can re-execute the FastLane family (`crates/node/src/mempool_pending_view.rs:1-22`, `crates/node/src/mempool_pending_view.rs:192-210`).
3. At `before = mempool.checkpoint(&ledger, &execution, PendingStage::FastLane)` run §3 steps 1–3 for this filing alone with no external work. Apply §4.3's cheap checks before charging attempts. For the local failure quota use the first input's owner at its current ledger version (`OwnedObject.owner_address` when present, otherwise `owner_pubkey_hex`, `crates/types/src/account_owned_asset_types.rs:56-65`). Refuse missing or stale inputs before reserving any units. Never trust a caller-supplied identity.
4. Apply §3 step 4 with `MAX_MEMPOOL_PENDING_RECOVERY_UNITS = 4 × K`. A failed trial transfers its owner hold to failed work and releases occupancy. A successful append transfers occupancy to pending and releases the owner hold. Neither refunds attempts. Eviction frees only pending occupancy.
5. Count failures and attempts per process and parent height. A queue edit or same-height fork cannot reset them. On a stale snapshot release holds and restart. Count a failed verification against the original owner even if the snapshot changed. Reuse the result only for identical bytes and unchanged execution inputs. Reusing that verified result requires no second attempt debit. A new verification always requires a new debit. Never persist an unverified entry.

On quota exhaustion refuse the candidate locally without a dry run. Continue proposing already verified entries and validating incoming blocks. On parent-height advance reset the attempt and owner counters and reprice surviving entries. No local quota participates in consensus. §7 quantifies the remaining availability risk.

### 3.2 Incremental selection

Implement §3 step 4 in `create_mempool_batch_with_max_bytes_inner`. Compute the block context before selection. Initialize `used_verification_units` with eligible external work, `used_recovery_units` and the recovery count with zero. Maintain the corresponding wire totals separately. Select protective controls first, retaining sender and sequence dependencies (`crates/node/src/mempool_proposals.rs:4197-4213`, `crates/node/src/mempool_proposals.rs:4238-4296`).

For each family compute the tentative work, edit occupancy, count and both serialized sizes before executing the candidate. In the FastLane loop at lines 4521–4566, run the cheap checks against the staging ledger and try both budgets **before** `execute_fastlane_primary_for_chain_with_compatibility`. On capacity failure leave all counters and state unchanged, push the entry to `remaining_fastlane_primary` and continue. A smaller independent entry may fit. Drop definitively stale or invalid filings. Retain a deferred decision only while its signed submission height remains usable. Commit the tentative totals only on acceptance. Recompute the final batch independently.

After activation a mismatch at lines 4773–4795 is an assembly error. Do not halve and re-execute for verification work. The distinct state-growth check at `crates/node/src/mempool_proposals.rs:4725-4741` remains in force. Apply the same incremental limits to any selection it retries. Locally built fresh proposals must have **zero rejected recovery receipts**.

### 3.3 Batch reference and direct effects

`reference_for_batch` checks the account budget before dispatch (`crates/mempool_dag/src/lib.rs:619-641`). Keep that order. Pass the block context to `check_account_budget_with_external_work`. Remove the non-root bypass only under pricing v1. Use §3 steps 1–2 for reference validation and §3 step 3 before applying any effect. Preserve the strictly increasing lock IDs and canonical decision height required by `validate_fastpay_pre_state_effects` (`crates/node/src/block_replay_wallet.rs:3640-3689`).

An external-work scalar handed to a partial budget check is a fixed reservation `Y`. Include it unchanged in every tested `X`, including the emergency floor, in addition to any **disjoint** certificates. Never infer a discount from an opaque number. A caller needing the emergency fallback for an effect must provide its certificate instead of that scalar. For full block validation always reconstruct `X` from the complete effect list and discard local reservations.

Extend `BatchAccountWork::checks_with_effects` and `check_batch` to take the same context (`crates/node/src/account_block_budget.rs:82-96`, `crates/node/src/account_block_budget.rs:148-156`). Check empty effect lists too, including the early return at lines 197–200. For `G` retain `governance_work`, `shielded_account_work` or zero for bridge payloads (lines 98–146). Their payloads do not occupy transparent edit slots.

In `block_effects` and `ordered_account_effects` (160–255), validate supplied or locally selected effects before replay. Preserve the parent rollback, eligible-input test and omission check for root chains. For non-root chains preflight the complete selected list before reconciliation, preserving dependency order. Never charge a local speculative copy in addition to its supplied copy. In `build_transparent_batch_proposal` move height resolution ahead of reference validation (`crates/node/src/mempool_proposals.rs:5492-5549`).

For direct admission apply `check_direct_capacity` on both profiles. At signing reserve `O(x) + q × V(t)`. At application use §3 steps 1–3 with the actual certificate and all pending effects under next-block rules. Replace the count-only argument in `check_direct_account_capacity` with the calculated candidate units. Keep the root-only provisional-output restriction and the 64-effect count check (`crates/node/src/fastpay_recovery_node.rs:2570-2599`, `crates/node/src/fastpay_recovery_node.rs:2667-2673`, `crates/node/src/fastpay_recovery_node.rs:2767-2773`, `crates/node/src/fastpay_recovery_node.rs:3530-3537`, `crates/node/src/fastpay_recovery_node.rs:3684-3690`).

### 3.4 Execution, commit and archived blocks

For §3 steps 3 and 5 use the certified parent, excluding speculative local credits. On a private overlay apply the existing beginning-of-block pruning rule, including its empty-effects condition (`crates/execution/src/owned_transfer_recovery.rs:1108-1124`). Use this view for ledger pricing. A terminal fence or reveal pruned at this boundary cannot justify a cheap replay charge.

1. Use §3 step 3 before legacy reconciliation and at `execute_transparent_batch_with_limits_inner` (`crates/node/src/execution_actions.rs:245-332`). Project exact fence identities on both profiles without installing unverified effects. A reveal requires `expires < h < closes`, whereas a decision requires `submitted_at_height = h ≥ closes`. A matching order cannot first reveal and then confirm in the same block.
2. Preserve legacy dependency order and receipt counts. On root chains use the stable phase order at `crates/node/src/account_direct.rs:9-45`, `crates/node/src/execution_actions.rs:187-222` and `crates/node/src/execution_actions.rs:332-380`. Controls run first. Phase 1 and 2 effects settle before the ordered inputs in their phase. Recovery runs in phase 2. Price an exact projected fence as replay. For a different lock racing the same input, reserve the parent branch and let the staged fence check reject the filing.
3. Stage even the former no-edits and non-root fast paths. For §3 step 5 associate each original Lane variant with its own `receipt.accepted`, independent of receipt text and direct-receipt offsets. The existing pruning wrapper alone stages only when pruning is active (`crates/node/src/execution_actions.rs:225-243`).
4. The commit entry point is `apply_batch_with_timings_inner` in `crates/node/src/batch_snapshot.rs:681-738`. Resolve height before reference validation, then use the same effects and execution gates at lines 779–806. A verified certificate grants no exemption.
5. Pass historical governance and block height to `verify_archived_payload` and `verify_archived_transparent_batch_id` (`crates/node/src/block_replay_wallet.rs:620-653`, `crates/node/src/block_replay_wallet.rs:715-740`). Run the pricing check outside the legacy ID exception. An ID-only check cannot establish ledger validity. In full replay load the batch and perform the parent preflight **before** legacy effect application at lines 2477–2534. Cover both branches at lines 4159–4189. Apply the same transactional budget and rejection checks to `execute_transparent_batch_for_archive_replay`, including its separate legacy Lane loop (`crates/node/src/execution_actions.rs:1087-1133`, `crates/node/src/execution_actions.rs:1233-1241`). Never apply an already reconciled effect twice.

## 4. Reserve, fees and bounded rejection

### 4.1 Capacity that cannot be borrowed

Use `L = limit(genesis)`, `E = 4 × ROOT_VERIFY_FEE = 512`, `R = 2E = 1,024` and `C = L − R`. Genesis permits a configured limit only with root accounts and requires at least 1,024 (`crates/types/src/core_chain.rs:779-783`). Non-root therefore uses 4,096. Direct work must fit with both slots empty (`crates/node/src/account_block_budget.rs:8-16`, `crates/node/src/account_block_budget.rs:38-55`).

For §3's `FIT`, use the unchanged pre-multiplier non-Lane work `A` at `crates/mempool_dag/src/lib.rs:360-431`. Preserve `D = 2 × sum(old non-recovery Lane terms)` (432–489), including the guarded deposit test's 2 and 258 (`crates/mempool_dag/src/lib.rs:2300-2317`). Ordered recovery `F` and direct work `X` enter once each.

`K = recovery_block_cap = RECOVERY_BLOCK_SUBCAP` is `min(floor(C / 2), 1,536)` in ML mode (`V(s) = 1`) and `C` in emergency mode (`V(s) = 128`), subject to the count limit in §3 step 2. If `L = R`, both regular and recovery capacity are zero.

**Edit credits for §3 steps 1 and 6.** Reserve both slots even on non-root chains. On root chains the syntactic candidates are `ReplaceEverydayKey` and enabling `SetFastPayGuard` operations. Non-root chains receive no credits. Limit each to 131,072 JSON bytes. A zero-fee candidate uses the sole ticket slot. Reject a second ticket. Preserve the independent payload cap (`crates/mempool_dag/src/lib.rs:552-616`).

* **Provisional.** Count the ticket if present and one paid slot if any candidate pays a fee. For `P` credit the ticket's work plus the largest eligible paid work, measured as each edit's contribution to `2 × A`. For `B` credit the ticket's serialized length plus the largest eligible paid length independently. Break ties by batch order. These optimistic maxima can belong to different edits.
* **Final.** An edit qualifies only if `can_use_prepaid_edit` holds for the payer in the pre-execution parent view (`crates/types/src/transactions_mempool_receipts.rs:4532-4544`) and its receipt succeeded. Require every ticket to qualify. Select the ticket and the first qualifying paid edit in batch order. Set `z` to their count and use those exact same edits for `P` and `B`. All other edits pay ordinary capacity. Absent slots contribute zero to every credit.

The two bounds on `T` in §3 protect empty slots and prevent lending any unused part of an occupied slot. Only serialized edit bodies earn byte credits. Commas and container bytes stay in the regular batch.

With default `C = 3,072` and ML `K = 1,536`, §3 gives these work-only limits.

| ML-DSA-87 work per filing | Count | Used | Next would use |
| --- | ---: | ---: | ---: |
| Full reveal, 26 | 59 | 1,534 | 1,560 |
| Quorum reveal, 18 | 85 | 1,530 | 1,548 |
| Full confirmation or compact decision reservation, 27 | 56 | 1,512 | 1,539 |

The decision ratio is `56 / 3 = 18⅔`. The byte gate usually binds reveals first. Ordered recovery alone cannot spend the remaining 1,536 regular units. Direct effects and other traffic can. Neither a nonempty regular allocation nor a protective reservation forces a proposer to include a particular transaction.

### 4.2 No new holder fee

Keep `fastpay_minimum_fee_atoms` separate from verification units (`crates/execution/src/owned_transfer.rs:57-76`). Preserve Domagoj Ravlić's #688, commit `5d522dc0f`. Only a **new confirmed fence on the root profile** reports `receipt.with_fee_policy(burn, burn, 0, 0)`, where `burn = order.fee` in native PFT atoms even on issued-asset transfers. Reveal, cancellation, replay, rejection and non-root recovery acquire no new burn (`crates/execution/src/fastlane_primary.rs:382-393`, `crates/execution/src/fastlane_primary.rs:427-480`). No additional root debit, fee ticket or unlocked balance is required.

### 4.3 Reject cheaply and bound the residual work

Run structural checks, profile and height checks, derived lock, domain, roster membership, uniqueness, current versions and ownership, fences, reveal identity, overlap and capacity before owner or committee crypto. Use the applicable branch's checks. For replay check the retained owner or advanced versions instead of requiring spent inputs to exist. Preserve historic-key eligibility on confirmation. Split the current admission and attestation checks into non-cryptographic checks and signature verification without changing signed messages. Use the existing obligation calculation (`crates/execution/src/owned_transfer_recovery.rs:1188-1216`).

From activation, both reveal routes return `OwnedTransferError::InvalidRecovery` on an existing `(lock_id, order_digest)` before owner or vote verification. Keep the existing rejected receipt mapping. A consensus decision replay can still return the existing fence after its applicable authorization. Wallets and relayers should choose the first `q` distinct **verified** members in ascending validator ID order before encoding. Each surplus vote within the caps counts toward work and follows the vote rule in §6. Never trim a submitted or retained certificate during validation.

In §3 steps 1–3, unencodable frames, wrong forms, impossible pricing inputs and failed budget checks invalidate the block directly. For remaining execution failures §3 step 5 uses `MAX_REJECTED_RECOVERY_FILINGS_PER_BLOCK = 2`. Stop on the third rejected receipt and roll back. Two slots tolerate independent conflicts with direct effects that were absent at admission, for example an anchor with parent height equal to expiry and a reveal in the next block (`crates/execution/src/owned_transfer_recovery.rs:263-296`). Two is a policy allowance, not a bound on possible races. A proposer must rebuild if more race.

Set `Zmax = MAX_REJECTED_RECOVERY_UNITS_PER_BLOCK = min(K, 2 × (2 + N))` in ML mode, and `K` in emergency mode. Sum the original stateful reservations of rejected filings. This bounds unusually large malformed witnesses too. At 25 seats the ML ceiling is 54 units in a **valid** block. An invalid proposal may already have spent more before detection. The complete preflight ceiling still applies. Neither the receipt limit nor the fee policy limits the number of distinct proposals received.


## 5. Byte and CPU budgets

### 5.1 Reproducible wire vectors

Lengths below are calculated from the codecs. They use fixed-width filler for cryptographic material and measure encoding, not signature validity. Use a one-input unwrap with chain ID `pf-test`, protocol version 1, 96 lowercase hex characters each for genesis hash, registry ID and input ID, version 1, a 42-byte ASCII destination, asset `PFT`, amount, fee and nonce 1, and no memos. Use the canonical schema constants, committee epoch 1, valid-from 1, expiry 3, close and decision height 5, and the derived lock. Use owner epoch 1 for root and omit it for legacy. Use consecutive three-byte decimal member IDs starting with `000`. Attestations share the order domain, epoch, lock and inputs. Vary input IDs and recompute locks for distinct entries.

| Scheme | Public key B | Signature B | Hex signature B |
| --- | ---: | ---: | ---: |
| ML-DSA-65, legacy | 1,952 | 3,309 | 6,618 |
| ML-DSA-87, root everyday | 2,592 | 4,627 | 9,254 |
| SLH-DSA-256s | 64 | 29,792 | 59,584 |

Widths follow `crates/crypto_provider/src/signature/tests.rs:29-42` and `crates/crypto_provider/src/signature.rs:42-44`. `FASTSWAP_MAX_INTENT_BYTES = 131,072` (`crates/types/src/fastswap_types.rs:14`). `MAX_BATCH_PAYLOAD_BYTES = 1,048,576` and `MAX_BATCH_TRANSACTIONS = 1,024` (`crates/mempool_dag/src/lib.rs:10-11`).

**Canonical encoding.** Let `n` count supplied votes or attestations. The 17-byte magic, tag and legacy four-byte body length cost 22 (`crates/types/src/fastswap_types.rs:1098-1103`, `crates/types/src/fastswap_types.rs:2378-2410`). The unwrap lock preimage is 597 root bytes or 557 legacy bytes. The signed order is 15,197 or 11,241 bytes after the prefix, kind, length, lock and hex witnesses (`crates/types/src/fastpay_recovery_types.rs:2004-2035`, `crates/types/src/fastpay_recovery_types.rs:1292-1315`). Text adds eight length bytes per field. The attestation signing body is 599 bytes (1489–1507). The certificate and request encoders are at lines 1591–1632 and 1381–1401.

```text
tag 6 root   = 15,276 + 9,273n        legacy = 11,320 + 6,637n
tag 7 root   = 15,334 + [n>0] × (74 + 9,869n)
      legacy = 11,378 + [n>0] × (74 + 7,233n)
```

For compact root unwrap, the signed order is `1 + 114 + 43 + 59 + 79 + 2,593 + 4,628 = 7,517` bytes for kind, domain, recovery, inputs, unwrap fields, key and signature. The prefix with tag costs 18. Votes add a two-byte count and `1 + 3 + 1 + 4,627 = 4,632` each. A decision adds eight height bytes, a two-byte count and, for a nonempty list, two shared flags plus one flag per attestation. See `crates/types/src/fastpay_compact_filing.rs:143-221`, `crates/types/src/fastpay_compact_filing.rs:250-314` and `crates/types/src/fastpay_compact_filing.rs:331-411` for `encode_compact_fastpay_filing`. `decode_compact_fastpay_filing` enforces size, tag, exact exhaustion and inner validity (736–745 and 795–813).

```text
tag 9  = 7,537 + 4,632n
tag 10 = 7,545 + [n>0] × (2 + 4,633n)
```

**Batch encoding.** Let `J` be the length of `serde_json::to_vec(&tx)?`. Tags 6 and 7 use nested tagged objects, hex strings and omitted empty fields (`crates/types/src/fastpay_recovery_types.rs:1171-1201`, `crates/types/src/fastpay_recovery_types.rs:1250-1261`, `crates/types/src/fastpay_recovery_types.rs:1320-1329`). Tags 9 and 10 use padded standard base64 (`crates/types/src/fastswap_types.rs:916-948`, `crates/types/src/fastpay_compact_filing.rs:816-847`). For compact length `b`, `J = 4 × ceil(b/3) + 70` for tag 9 or `+ 72` for tag 10.

For `k ≥ 1` equal-size Lane entries alone, the payload tuple has `136 + kJ + k − 1` bytes (`crates/mempool_dag/src/lib.rs:820-841`). The serialized `TransactionBatch` with a 96-character ID has `164 + kJ + k − 1` bytes (`crates/types/src/transactions_mempool_receipts.rs:6475-6500`). Count the empty transactions array, omit other empty families, and count commas. Thus the two byte-only counts are `floor(1,048,441 / (J+1))` and `floor(786,269 / (J+1))`. Use zero if the canonical filing itself cannot fit.

| Profile and tag | n | Canonical B | J in B | 1 MiB tuple | 786,432 B regular |
| --- | ---: | ---: | ---: | ---: | ---: |
| Launch 6 | 5 | 61,641 | 61,927 | 16 | 12 |
| Launch 6 | 7 | 80,187 | 80,519 | 13 | 9 |
| Launch 7 confirm | 0 | 15,334 | 15,534 | 67 | 50 |
| Launch 7 cancel | 5 | 64,753 | 65,218 | 16 | 12 |
| Compact 9, below quorum for 25 | 1 | 12,169 | 16,298 | 64 | 48 |
| Compact 9 | 17 | 86,281 | 115,114 | 9 | 6 |
| Compact 9 | 25 | 123,337 | 164,522 | 6 | 4 |
| Compact 10 confirm | 0 | 7,545 | 10,132 | 103 | 77 |
| Compact 10 cancel | 17 | 86,308 | 115,152 | 9 | 6 |
| Compact 10 cancel | 25 | 123,372 | 164,568 | 6 | 4 |
| Legacy 6 | 17 | 124,149 | 124,731 | 8 | 6 |
| Legacy 6 | 18 | 130,786 | 131,391 | 7 | 5 |
| Legacy 6 | 25 | 177,245 | 178,011 | 0 | 0 |
| Legacy 6 | 128 | 860,856 | 863,991 | 0 | 0 |
| Legacy 7 confirm | 0 | 11,378 | 11,598 | 90 | 67 |
| Legacy 7 cancel | 13 | 105,481 | 106,470 | 9 | 7 |
| Legacy 7 cancel | 17 | 134,413 | 135,654 | 0 | 0 |

These are serialization limits for the fixture. For example, 17 ML-DSA-87 signatures alone occupy 78,659 raw bytes. Adding 63 more 57-byte inputs to the 25-vote unwrap gives 126,928 bytes. A transfer carrying output keys has a different size. Always measure the actual encoding. A legacy 128-member roster needs 86 votes. Even 86 ML-DSA-65 signatures in hex require 569,148 bytes. Pricing cannot make that quorum fit. Direct effects are carried separately from this tuple.

**Hidden work in tag 10.** Counting canonical bytes alone gives `104 × 7,545 = 784,680`. A hundred such requests against 100 independent 25-vote reveals would trigger 2,500 vote checks (697.75 ms at the reference rate) plus 200 owner checks. They fit the tuple alone at 1,013,435 bytes but consume 1,013,463 serialized batch bytes. The regular byte limit admits 77 by bytes (780,404 bytes), then rejects 78 (790,537). Those 77 trigger **1,925 votes and 154 owner checks**. The old gate permits three, the proposed gate 56. Substituting the SLH weight gives a hypothetical 100 × 25 × 128 = 320,000 vote units. Neither a 100-decision regular batch of this shape nor 25 stored SLH votes is available here.

### 5.2 Single-thread verification model

The reference release measurement supplied for `c845b0632` uses `ml_dsa_65_and_87_median_verify_time` (`crates/crypto_provider/src/signature/tests.rs:724-785`). It warms up ten times and sorts 201 samples of a fixed message. Reproduce with

```sh
cargo test -p postfiat-crypto-provider --release -- ml_dsa_65_and_87_median_verify_time --nocapture
```

| Sample, µs | Min | Median | p95 |
| --- | ---: | ---: | ---: |
| Supplied ML-DSA-65 | 155.1 | 156.0 | 179.0 |
| Supplied ML-DSA-87 | 255.5 | 263.3 | 279.1 |
| Local prebuilt release test, ML-DSA-65 | 155.2 | 303.0 | 437.8 |
| Local prebuilt release test, ML-DSA-87 | 255.3 | 263.3 | 280.4 |

The supplied median ratio is 1.69. The local binary was run without rebuilding and its source provenance was not independently established. The variance illustrates why these figures cannot serve as deadlines. For comparison use `ms = units × 0.2791` throughout the model, except where actual ML-DSA-65 counts use 0.1790. A sum of p95 samples is neither a measured block p95 nor a worst-case latency guarantee. This excludes decoding, state access, signatures outside the meter, network delay and repeated proposal attempts.

`DEFAULT_LOOP_ROUND_TIMEOUT_MS = 15,000` (`crates/node/src/validator_loop.rs:49`). The 25-machine round measurement was 3,100 ms median and 4,800 ms p90 (`docs/handoffs/2026-12-10___dravlic__round_time_measured_on_6_and_25_machines_and_the_checks_on_main_sorted.md:8`). These are separate comparison denominators.

| Case, one verification pass | Work or checks | Model ms | Timeout % | WAN median / p90 % |
| --- | ---: | ---: | ---: | ---: |
| Legacy without pricing, 1 MiB, 8 × 17-vote reveals | 144 ML-65 checks | 25.8 | 0.17 | 0.83 / 0.54 |
| Legacy 25- or 128-vote full-width tag 6 | canonical limit fails | — | — | — |
| Current root, 3 full confirms | 2,310 charged, 81 checks | 22.6 | 0.15 | 0.73 / 0.47 |
| Current root, 4 full reveals | 208 charged, 104 checks | 29.0 | 0.19 | 0.94 / 0.60 |
| Compact confirms limited only by regular bytes | 77 × 27 = 2,079 | 580.2 | 3.87 | 18.72 / 12.09 |
| Pricing v1, full confirmations | 56 × 27 = 1,512 | 422.0 | 2.81 | 13.61 / 8.79 |
| Pricing v1, ML recovery ceiling | 1,536 | 428.7 | 2.86 | 13.83 / 8.93 |
| Pricing v1, entire default budget | 4,096 | 1,143.2 | 7.62 | 36.88 / 23.82 |
| Pricing v1, accepted block's rejected compact ML work | 54 | 15.1 | 0.10 | 0.49 / 0.31 |
| Synthetic emergency quorum reveal | 2,177 | 607.6 | 4.05 | 19.60 / 12.66 |
| Emergency recovery ceiling | 3,072 | 857.4 | 5.72 | 27.66 / 17.86 |

The provisional SLH weight of 128 reuses `ROOT_VERIFY_FEE` (§2.1). One such weight represents `128 × 279.1 µs = 35.7248 ms` of budget. As a sensitivity calculation only, assuming 10–25 ms per verification gives 170–425 ms for 17 votes. At 20 ms the votes take 340 ms, 2.27% of the timeout, before owner work. Relative to the 0.2791 ms ML-87 reference, the assumed range is 35.8–89.6×. A 128× allowance gives about 43% headroom above that scenario's high end. This is a conservative provisional upper bound for budgeting. The ML benchmark measures no SLH timings.

Before any SLH committee activation, measure both SLH variants and ML on the same supported validator hardware, release build, message sizes and valid and late-failing workloads. Publish paired p95 ratios against ML-87 and absolute times. If any ratio exceeds 128, block activation until a separately gated weight and the resulting capacities are revalidated. Require codec and quorum-fit evidence independently. Runtime measurements never change a validator's price.

For §3 step 3 the following synthetic cases assume a 25-seat emergency profile, no competing work and ML owners. Every decision still has `U = 3,202` in §3 step 2. Each reveal has equal wire and stateful cost under the assumed SLH scheme.

| Synthetic SLH votes | Vote units | Reveal with one ML owner | Confirmation with two ML owners | Default regular result |
| ---: | ---: | ---: | ---: | --- |
| 17 | 2,176 | 2,177 | 2,178 | 895 or 894 units left |
| 23 | 2,944 | 2,945 | 2,946 | 127 or 126 left |
| 24 | 3,072 | 3,073 | 3,074 | exceeds by 1 or 2 |
| 25 | 3,200 | 3,201 | 3,202 | exceeds by 129 or 130 |

The reserve remains 1,024 throughout. Under the old count rule 17 votes would contribute only 17 before doubling, and a decision would still charge 770. Even the quorum's raw SLH signatures alone would consume `17 × 29,792 = 506,464` bytes, above 131,072. The table proves **unit fit only**. There is no SLH filing liveness claim.


## 6. Activation and historical invariance

**Strict certificate votes.** Governance sets `fastpay_strict_votes_v1_activation_height` independently of pricing, redemption and compact filings. It defaults to unset. An amendment in block `b` must specify a height strictly greater than `b`. Governance should set the activation height to at least `b + max_validity_blocks + 1`. A payment accepted before the node learns of the amendment can first anchor as late as block `b + max_validity_blocks`. The earliest committed positive height wins. Once scheduled, activation can only move earlier. It cannot be postponed or cancelled.

First anchoring and replay use the anchoring block’s height. With the gate unset or the block below activation height `h`, duplicate and unknown voters still fail and only verified votes count toward quorum. From block `h` onward, every listed transfer or unwrap vote must have a valid hex public key and signature of the committee scheme’s exact lengths and pass signature verification. One invalid vote rejects the certificate even after quorum.

Direct apply requires strict votes if the next block is at or above `h` or the order’s window reaches activation (`expires_at_height + 1 >= h`). The last eligible parent is `expires_at_height`, so a payment expiring at `h - 1` can still first anchor in block `h` if it misses the preceding block. An order expiring at `h - 2` can still use the earlier rule for block `h - 1`.

A reveal or redemption uses its own block height. Confirmation rechecks the selected stored certificate under the vote rule at `revealed_at_height`, so a pre-activation reveal can confirm after activation. A fresh redemption still uses the redemption block height even when a reveal exists for the same order.

**Vote pricing.** Add the following field to `Genesis` next to the existing recovery and pruning gates (`crates/types/src/core_chain.rs:415-431`). It is available on both chain profiles.

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub fastpay_recovery_vote_pricing_v1_activation_height: Option<u64>,
```

Default to `None` in all existing constructors. Reject `Some(0)` in `Genesis::validate` beside `crates/types/src/core_chain.rs:837-846`. An absent field preserves serialized genesis and its hash. Setting the field on a new chain changes its genesis hash. Never edit a live chain's genesis to schedule this rule.

Add the following kind and a same-named height accessor on `GovernanceState` following `crates/types/src/shielded_bridge_governance.rs:132-139`, `crates/types/src/shielded_bridge_governance.rs:2094-2100` and `crates/types/src/shielded_bridge_governance.rs:2121-2127`.

```rust
pub const GOVERNANCE_KIND_FASTPAY_RECOVERY_VOTE_PRICING_V1_ACTIVATION_HEIGHT: &str =
    "fastpay_recovery_vote_pricing_v1_activation_height";
```

The accessor calls `earliest_amendment_value` for that kind. Require a positive amendment value strictly greater than its inclusion height. The smallest committed positive value wins, subject to genesis precedence. Use the pattern at `crates/types/src/core_chain.rs:512-527`.

```rust
pub fn fastpay_recovery_vote_pricing_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis.fastpay_recovery_vote_pricing_v1_activation_height
        .or_else(|| governance.fastpay_recovery_vote_pricing_v1_activation_height())
}
```

**Governance dependency.** The node verifies Cobalt evidence (`crates/node/src/consensus_artifacts.rs:3596-3603`). Cobalt invokes `validate_amendment_kind` (`crates/consensus_cobalt/src/internal_validation.rs:1496-1508`). Its closed list includes recovery v2 and pruning, then rejects unknown kinds (1924–1946). For governance activation, add this kind alongside those two in Cobalt. Retain the unknown-kind refusal for every other unsupported kind and the nonzero check at lines 1990–1998. Until that prerequisite is present, **only genesis can activate pricing**. Do not reuse another kind, synthesize governance state or bypass evidence verification.

### Height context

`MempoolBatchDomain` has no height. `fastpay_compact_filings` says whether activation is configured, not whether it has arrived (`crates/mempool_dag/src/lib.rs:20-32`, `crates/node/src/consensus_artifacts.rs:3584-3594`). Carry the following three values alongside the domain as explicit, nonserialized parameters to the height-aware budget and reference paths. Keep the base domain's literal shape for existing heightless producers such as `crates/bench_harness/src/main.rs:245-253` and `crates/consensus_cobalt/examples/support/atomic_swap_batch.rs:104-111`.

| Proposed parameter | Derivation from the certified parent and target height `h` |
| --- | --- |
| `fastpay_recovery_vote_pricing_v1: bool` | `activation.is_some_and(\|a\| a > 0 && h >= a)` |
| `active_validator_scheme: SignatureScheme` | On root, `profile.epoch_at(&governance.validator_changes, h)?.scheme`. On legacy, `SignatureScheme::MlDsa65`. |
| `fastpay_profile_rules: FastPayProfileRules` | `genesis.fastpay_profile_rules_at(h)` |

Use `epoch_at` as defined at `crates/types/src/validator_profile/changes.rs:161-178`. Fail closed on an epoch lookup error when pricing is active. Do not perform new fallible epoch checks on historical blocks. Preserve the payload and reference preimages at `crates/mempool_dag/src/lib.rs:820-858`. Factor reference computation so an active call never first runs the old 770-unit check. Heightless calls cannot authorize a block.

* **Absent or below H.** Execute the original functions, including v1/v2 selection, duplicate behavior, compact estimator skip, blanket multiplier, empty-effect shortcut, non-root bypass and historical replay exceptions. Preserve verdicts, receipt bytes and IDs, ordered history and state roots. The existing compact, fee, pruning and recovery-v2 heights continue to act independently.
* **At H and later.** Switch the meter, protected capacity, admission and selection policy, duplicate refusal, non-root checks and rejected-filing ceilings together. Reprice pending entries and unanchored effects for the target block. Discard cached selections across the boundary. A decision for H−1 cannot be relabelled H. Keep the submitted bytes immutable. A restart or reorganization reconstructs the rules from the corresponding parent. Never use today's tip to price an archived block.

## 7. Griefing & Liveness Analysis

**Half the regular budget.** In ML mode `C − K ≥ ceil(C / 2)`. At default limits, ordered recovery can spend at most 1,536 of 3,072 regular units (428.7 ms in §5.2). That leaves room for 768 ordinary two-unit transfers or an equivalent mix of transactions and direct effects, in addition to the two protected edits. The absolute ceiling prevents a larger genesis budget from increasing recovery latency. Consensus traffic outside this meter gains CPU headroom, without a scheduling guarantee. Emergency mode trades that partition for at most one ordered filing because even the synthetic 2,178-unit quorum confirmation exceeds 1,536.

**Independent 4× limits.** Four block budgets let the queue retain one candidate set and three alternatives across size, dependency and state conflicts. At default ML limits each counter stops at 6,144 units. The queue fits 236 full reveals (37.03 MiB of §5.1 JSON) or 227 full confirmations (2.19 MiB), subject to 1,024 total entries. These are fixture sizes, not heap bounds. Four times the cap also bounds one full pass of candidate attempts to about 1,715 ms of modeled work per process per parent height, including failed attempts that never occupy the queue. Emergency limits are 12,288 units each (about 3,430 ms for attempts). The count and encoding limits still apply. Neither limit extends a signed filing window.

**Cheap invalid submissions.** Form, lock, duplicate, membership and version failures spend zero attempt units. The per-owner quota in §3 step 4 limits failed and concurrent attempts against one ledger owner to one quarter of the height budget. For example, 59 failed full reveals consume 1,534 units and a 60th cannot start for that owner. Other owners retain 4,610 units if there is no other traffic. A forged witness can still target a known owner, and traffic spread over multiple owners can exhaust the global cap. Local exhaustion delays new admissions until height advances, potentially longer during a stall. A relayer can try another validator while the signed height remains valid. The cap covers candidate verification only, excluding decoding, cold reconstruction and other nodes.

**Two rejected filings.** One slot tolerates one stale input race. A second tolerates an independent race in the same block. At default compact limits their combined ceiling is 54/3,072 = 1.76% of regular work (15.1 ms). A third full decision would raise that to 81/3,072 = 2.64%. Launch and legacy ceilings are 18 and 260 units (0.59% and 8.46% at default capacity). Smaller configured budgets can reach the `K` clamp. Emergency admits at most one filing and can spend all of `C` on it.

**Proposer responsibility.** A successful mempool dry run alone cannot predict later anchors. Freeze the parent, effects and exact payload order, simulate §3 steps 5–6 before signing and omit rejected filings. Rebuild on a changed parent, effects, ordering or failed simulation. The same inputs give peers the same receipts, so an attacker cannot add a third failure after that check without changing the proposal. A proposer that includes three failures loses the entire proposal, including any prior successes. This rule adds no slashing penalty. Peers may already have verified the third filing, and repeated invalid proposals remain a separate load risk.

### Adversarial examples

| Attempt | Exposure and enforced limit |
| --- | --- |
| Tiny confirmation, large stored quorum | A compact request with no attestations can induce 27 checks. A hundred would induce 2,700 including owners. The fixture's byte ceiling is 77 and its priced ceiling 56. The post-lookup comparison catches a stored certificate above the declared bound. |
| Quorum-subset flood | A pool of 25 valid signatures permits `C(25,17) = 1,081,575` sorted subsets for one order, hence that many distinct canonical preimages and, barring a hash collision, IDs. A subset costs 18 checks, the full set 26. Pending deduplication and the ledger check use the order identity. A different subset cannot replace the first record. |
| Late rejection | Use 16 valid and nine cryptographically invalid but well-formed votes from 25 distinct members, or corrupt the final cancel attestation. The former can consume all 26 checks. Two rejected filings instead of a theoretical 59 reduce that count by 96.61%. The fixture fits only four full reveals by bytes, so the corresponding byte-limited reduction is 50%. A third invalidates the block. |
| Queue and retry amplification | At 1,024 pending slots a cold rebuild can revisit a whole family. The default pending cap permits at most 236 full reveals or 227 full confirmations. For a byte-fitting prefix of 77 full confirmations, old successive selections of 77, 38, 19, 9, 4 and 2 can execute 149 decisions, 4,023 checks or about 1,123 ms. Incremental selection admits 56 on the first pass. |
| Suite confusion | A count-only estimate assigns 17 units to 17 synthetic SLH votes instead of 2,176. Force the length floor, authenticate the committee independently of the epoch, preserve signing retirement and limit the emergency block to one ordered filing. Real ML history remains recoverable subject to the existing authorization rules. |
| Edit starvation | With 59 full ML reveals by work and 60 direct certificates of 26 units, `1,534 + 1,560 = 3,094` exceeds 3,072. Even when the ordered bytes fit a different mix, the shared regular limit rejects the excess. Neither empty nor partially consumed edit slots are lendable. |

## 8. Implementation and Rust acceptance gate

### 8.1 Five-crate change set

The implementation touches `postfiat-types`, `postfiat-mempool-dag`, `postfiat-execution`, `postfiat-node` and `postfiat-consensus-cobalt`. The following are proposed interfaces. Existing names in the audit retain their snapshot meanings. Keep pricing pure in the DAG crate and ledger interpretation beside the execution rules. The DAG must not depend on the node or executor.

```rust
// crates/mempool_dag/src/lib.rs — proposed signatures
pub fn direct_effect_units(cert: &FastPayCertificateV1, scheme: SignatureScheme)
    -> Result<u64, AvailabilityError>;
pub fn reveal_units(cert: &FastPayCertificateV1, scheme: SignatureScheme)
    -> Result<u64, AvailabilityError>;
pub fn stateless_decision_units(
    req: &FastPayRecoveryDecisionRequestV1, rules: FastPayProfileRules,
    root_profile: bool, active_scheme: SignatureScheme,
) -> Result<u64, AvailabilityError>;
pub fn recovery_block_cap(limit: u64, active_scheme: SignatureScheme)
    -> Result<u64, AvailabilityError>;

// crates/node/src/account_block_budget.rs — proposed signatures
pub(super) fn decision_units(
    ledger: &LedgerState, req: &FastPayRecoveryDecisionRequestV1,
    height: u64, rules: FastPayProfileRules, recovery_v2: bool,
) -> io::Result<u64>;
pub(super) fn check_recovery_budget(
    genesis: &Genesis, governance: &GovernanceState, parent: &LedgerState,
    height: u64, batch: &TransactionBatch, effects: &[FastPayVersionFenceV1],
) -> io::Result<()>;
```

| Existing source | Required delta |
| --- | --- |
| `crates/types/src/core_chain.rs`, `crates/types/src/shielded_bridge_governance.rs` | Implement §6, including defaults and resolution. Leave the independent profile, signing and codec rules unchanged. |
| `crates/consensus_cobalt/src/internal_validation.rs:1924-1946` | Extend `validate_amendment_kind` for §6 and keep `validate_amendment_value` and evidence checks intact. |
| `crates/mempool_dag/src/lib.rs` | Implement §2, extract per-family terms, return errors for invalid expansion, preserve the old estimator for historical callers. Thread §6 parameters through height-aware versions of the reference, verification, attachment and budget paths, including the separate attachment check at lines 700–713 and the second reference derivation in `verify_batch_payload` at lines 963–976. Sum recovery once. |
| `crates/execution/src/nft_escrow_asset_execution.rs:936-942`, `crates/execution/src/nft_escrow_asset_execution.rs:1619-1630` | Extend `AssetExecutionCompatibility` with the resolved option, default absent, builder and height predicate following recovery v2. |
| `crates/execution/src/fastlane_primary.rs`, `crates/execution/src/owned_transfer_recovery.rs` | Share non-cryptographic branch resolution between pricing and application. Expose the selected stored certificate or cancel roster by reference to the node. Pass the active bit from the executor to the reveal and decision paths. Keep existing public entry points delegating to historical behavior when no pricing context is supplied. Preserve fee and error mapping. |
| `crates/node/src/consensus_artifacts.rs`, `crates/node/src/account_block_budget.rs`, `crates/node/src/fastpay_recovery_node.rs` | Derive the height context, enforce §3 before reconciliation, price actual signature lengths on direct application and keep signing reservations distinct. |
| `crates/node/src/mempool_proposals.rs`, `crates/node/src/mempool_pending_view.rs`, `crates/node/src/atomic_swap_rpc.rs:465-472` | Implement queue accounting and tentative selection, recheck all local batch builders including transfer and asset construction at `crates/node/src/mempool_proposals.rs:58-74` and `crates/node/src/mempool_proposals.rs:4960-4972`. |
| `crates/node/src/execution_actions.rs`, `crates/node/src/batch_snapshot.rs`, `crates/node/src/block_replay_wallet.rs` | Share preflight, staged execution and postcheck. Wire both compatibility builders at `crates/node/src/execution_actions.rs:971-977` and `crates/node/src/execution_actions.rs:1045-1051`. Extend lifecycle and current-value handling at lines 3807–3815, 3831–3839 and 4165–4172. |
| `crates/node/src/state_commitment.rs:2377-2385`, `crates/node/src/main_parts/cli_dispatch_parts/group_03.rs:2402-2409` | Include the gate in the exhaustive genesis match as committed through the genesis hash. Follow the existing ratification mapping subject to the Cobalt prerequisite in §6. |

### 8.2 Acceptance tests

Use §3 as the sole acceptance oracle. Assert the failing step, wire and stateful totals, receipt counts and rollback where applicable. These are proposed implementation tests. Use real signed transfer **and** unwrap fixtures for execution. Filler bytes are permitted only for codec, arithmetic and deliberately malformed vectors. Count actual calls in test-only wrappers around the owner and committee verification sites. Reset counters per pass. A rejection before crypto must report zero calls for that filing.

The following proposed unit test belongs in `crates/mempool_dag/src/lib.rs` inside `tests`. It runs without SLH keys.

```rust
#[test]
fn fastpay_pricing_weights_and_edges() {
    use super::{direct_owner_work, validator_sig_units, wire_validator_sig_units};
    use postfiat_crypto_provider::SignatureScheme::*;
    for (s, w) in [(MlDsa65, 1), (MlDsa87, 1),
                   (SlhDsaSha2_256s, 128), (SlhDsaShake256s, 128)] {
        assert_eq!(validator_sig_units(s), w);
        assert_eq!(wire_validator_sig_units(59_583, s), w);
        assert_eq!(wire_validator_sig_units(59_584, s), 128);
        assert_eq!(wire_validator_sig_units(usize::MAX, s), 128);
    }
    for (n, w) in [(59_583, 1), (59_584, 128), (68_837, 128),
                   (68_838, 129), (119_167, 129), (119_168, 256)] {
        assert_eq!(direct_owner_work(n), w);
    }
    assert_eq!(postfiat_types::FastPayRecoveryCommitteeV1::expected_quorum(25), Some(17));
    assert_eq!((1_536 / 26, 1_536 / 18, 1_536 / 27), (59, 85, 56));
}
```

This independent size regression uses only snapshot interfaces. Place it in `crates/types/src/fastpay_compact_filing_tests.rs` beside the existing base64 round trip at `crates/types/src/fastpay_compact_filing_tests.rs:723-753`. The parent module imports the filing types (`crates/types/src/fastpay_compact_filing.rs:24-35`). The lock derivation and batch constructor are in `crates/types/src/fastpay_recovery_types.rs:2045-2050` and `crates/types/src/transactions_mempool_receipts.rs:6502-6516`. Repeated copies here measure serialization only. Execution fixtures require distinct orders.

```rust
#[cfg(feature = "new-devnet-accounts")]
#[test]
fn fastpay_pricing_confirm_batch_bytes() {
    let mut order = OwnedUnwrapOrderV3 {
        domain: OwnedCertificateDomain {
            schema: OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.into(),
            chain_id: "pf-test".into(), genesis_hash: "a".repeat(96),
            protocol_version: 1, registry_id: "b".repeat(96),
        },
        recovery: FastPayOrderRecoveryV1 {
            owner_key_epoch: Some(1), schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1, lock_id: String::new(), valid_from_height: 1,
            expires_at_height: 3, recovery_closes_at_height: 5,
        },
        inputs: vec![OwnedObjectRef { id: "c".repeat(96), version: 1 }],
        to_address: format!("pf{}", "d".repeat(40)),
        amount: 1, asset: "PFT".into(), fee: 1, nonce: 1, memos: vec![],
    };
    order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
    let request = FastPayRecoveryDecisionRequestV1 {
        schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
        submitted_at_height: 5,
        signed_order: FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
            order, owner_pubkey_hex: "aa".repeat(2_592),
            owner_signature_hex: "bb".repeat(4_627),
        }),
        cancel_attestations: vec![],
    };
    let old = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision { request },
    };
    let tx = old.compacted().unwrap();
    assert_eq!(tx.expanded().unwrap().as_ref(), &old);
    assert_eq!(old.canonical_bytes().unwrap().len(), 15_334);
    assert_eq!(serde_json::to_vec(&old).unwrap().len(), 15_534);
    assert_eq!(tx.canonical_bytes().unwrap().len(), 7_545);
    assert_eq!(serde_json::to_vec(&tx).unwrap().len(), 10_132);
    for (count, bytes) in [(77, 780_404), (78, 790_537)] {
        let mut batch = crate::TransactionBatch::new("e".repeat(96), vec![]);
        batch.fastlane_primary_transactions = vec![tx.clone(); count];
        assert_eq!(serde_json::to_vec(&batch).unwrap().len(), bytes);
        assert_eq!(bytes <= 786_432, count == 77);
    }
}
```

Use the following existing test locations. Each row below names a new `#[test] fn` in that location.

| Key | File and module |
| --- | --- |
| T | `crates/types/src/fastpay_compact_filing_tests.rs`, `fastpay_compact_filing::tests` |
| D | `crates/mempool_dag/src/lib.rs:1645`, `tests` |
| E | `crates/execution/src/fastpay_recovery_v2_tests.rs:1-13`, `owned_transfer_recovery_tests::recovery_v2` |
| M | `crates/node/src/mempool_proposals.rs:6103-6109`, `mempool_batch_tests` |
| N | `crates/node/src/tests/fastpay_account_epoch.rs`, `tests::fastpay_account_epoch` with `new-devnet-accounts` |
| G | `crates/node/src/tests/governance_amendment_replay_tests.rs`, `tests::governance_amendment_replay_tests` |
| Cobalt | `crates/consensus_cobalt/src/tests.rs`, `tests` |

| Location and test | Setup and required assertion |
| --- | --- |
| T `fastpay_pricing_wire_vectors` | Rebuild §5.1. Assert `canonical_bytes()` and JSON lengths, each last fitting and first overflowing batch, compact round trip, and refusal of oversize legacy frames. |
| D `fastpay_pricing_tags_and_profiles` | Check 6/9 and 7/10 on both order variants. Charge equal expanded certificates equally. Assert 9/27/130 for empty ML decisions. Reject wrong era, profile mismatch, trailing bytes, mismatched tag and excess counts. |
| D `fastpay_pricing_emergency_bounds` | Use synthetic lengths for 17, 23, 24 and 25 votes. Match §5.2, preserve 3,202 as the full bound, reject a second emergency filing and reject overflow including `u64::MAX` external work. With a fixed disjoint external reservation of 3,046 and a full ML direct certificate, the emergency floor is 3,072. At 3,047 it fails before lookup. |
| D `fastpay_pricing_mixed_multiplier` | One ordinary ML transfer, guarded owned deposit, full reveal and one full direct effect give `2 + 258 + 26 + 26 = 312`. Pre-activation expect 338. |
| E `fastpay_pricing_branch_counts` | For 17 and 25 members assert v2 checks every supplied vote or attestation plus one owner on reveal and two on confirmation or cancellation. Assert 1/0 on authorized replay with charge 2 for an empty list. Compare v1 calls separately. |
| E `fastpay_pricing_retained_order_selection` | Two historical subsets, reversed storage order, different owner witnesses and a rotated signing key. Select the same retained digest as execution. Reject conflicting orders and an unrelated replay signer. Verify stateful work never exceeds the bound. |
| E `fastpay_pricing_cancel_rotation` | Exercise zero, one and two relevant committees, the root fallback and legacy horizon expiry. Check the exact attesting roster, overlap refusal and failed last attestation with unchanged versions. |
| E `fastpay_pricing_duplicate_before_crypto` | Repeat the same subset and a different subset at 4,096 reveals. V2 before H verifies the duplicate. At H both paths reject before signatures. Check expiry, wrong input, existing fence and 65,536 occupied obligations separately. |
| M `fastpay_pricing_admission_keys` | Race two subsets on the same pending version. Admit one. Reject the second before candidate crypto, a repeated decision lock, a recorded reveal and a fenced replay. Retry on a changed parent. |
| M `fastpay_pricing_pending_units` | Exercise 6,144 exactly and one over with synthetic counters. With real full reveals keep 236 and refuse the 237th. Check cold rebuild, eviction, failed-attempt charging and height rollover. |
| M `fastpay_pricing_attempt_isolation` | Check that structural failures before §3 step 4 consume no attempt units. Race two attempts for the final owner allowance. With 59 failed 26-unit trials reject the 60th for that owner, allow another owner and preserve debits across queue changes. Exhaust 6,144 across owners, verify block processing continues and reset at the next height. |
| M `fastpay_pricing_incremental_selection` | Queue 77 independent compact full confirms. Select 56, defer 21 without dry runs or budget halving. Include a smaller fitting entry after a deferred large one in a separate mixed fixture. Recheck expiry on the next height. |
| M `fastpay_pricing_nonroot_empty_effects` | Legacy genesis, empty effects. Twelve empty-list decisions reserve 1,560 and fail from H even with no root accounts. Eleven reserve 1,430. Verify live and historical paths, including a malformed compact frame. |
| N `fastpay_pricing_proposer_limits` | Hand-build 57 full confirmations and an over-budget mixed block. Reject before any recovery signature in proposal, certified apply and replay. Repeat §3 steps 2–3 with missing state and stored ML votes. |
| N `fastpay_pricing_effect_matrix` | Run all six §3 table cells in ML and emergency mode. Use independent 25-vote ML certificates. With no edits assert emergency direct-only 3,201 → 26 and one confirm plus one effect 6,403 → 53. In a work-only fixture add 3,018 ordinary units to pass, 3,020 to fail in step 3. Reject two emergency filings even with room. For nontransparent payloads check `X = 26` with synthetic `G = 4,070/4,071` at the combined limit. |
| N `fastpay_pricing_rejected_receipts` | Use distinct locks with 16/25 valid votes. Accept blocks with one and two rejected receipts, invalidate three and roll back earlier accepted effects. Check 24/25 succeeds and two same-block direct races consume both slots. Isolate the count gate with three cheap rejections totaling ≤54 and the unit gate with synthetic rejected totals 54/55. An honest builder facing three races must rebuild with zero rejected filings before signing. |
| N `fastpay_pricing_edit_reserve` | Test 3,072 and 3,073 regular units with zero, one and two edits. Cover paid, ticket, disabled guard, failed edit, second ticket, cheap-edit slack, different provisional maxima for work and bytes, first successful paid edit, final wire failure despite stateful fit, byte limits, 64/65 effects and missing certificates. |
| N `fastpay_pricing_native_burn_once` | Give the holder no spare gas. Confirm native, issued and unwrap orders. Match the first fee, native supply delta and receipt fields. Replay, reject, cancel and reveal with no second burn. |
| N `fastpay_pricing_activation_archive` | Run absent, H−1, H and H+1 against pinned parent snapshots. Match pre-H receipt bytes, IDs, roots and verdicts. Rebuild a stale H−1 queue at H. Compare proposal, commit, restart and archive with pruning on and off. |
| G `fastpay_pricing_activation_precedence` | Check absent-field JSON and genesis hash, zero rejection, future-only scheduling, earliest positive value, genesis override and rollback. Confirm unknown-kind refusal until §6's prerequisite lands, then run signed amendment replay and supersession. |
| Cobalt `fastpay_pricing_governance_kind` | Accept the exact §6 kind with a nonzero height, reject zero, a near-match and tampered evidence. |

Keep the existing `duplicate_reveal_at_full_table` fixture with pricing absent (`crates/execution/src/fastpay_recovery_v2_tests.rs:602-611`). Pin #688 to `crates/node/src/tests/fastpay_account_epoch.rs:116-126` and `crates/node/src/tests/fastpay_account_epoch.rs:1855-1857`. Retain legacy zero-burn coverage at `crates/execution/src/fastpay_recovery_receipt_pin_tests.rs:77`. Extend the governance kind inventories at `crates/node/src/tests/governance_amendment_replay_tests.rs:726-730` and `crates/node/src/tests/governance_bft_quorum.rs:254-256`.

Run the focused gate after implementation. Require every named case to appear and pass. A successful command matching zero tests supplies no evidence.

```sh
cargo test -p postfiat-types --features new-devnet-accounts --lib fastpay_pricing_
cargo test -p postfiat-mempool-dag --lib fastpay_pricing_
cargo test -p postfiat-consensus-cobalt --lib fastpay_pricing_
cargo test -p postfiat-execution --lib fastpay_pricing_
cargo test -p postfiat-execution --features new-devnet-accounts --lib fastpay_pricing_
cargo test -p postfiat-node --lib fastpay_pricing_
cargo test -p postfiat-node --features new-devnet-accounts --lib fastpay_pricing_
cargo test -p postfiat-mempool-dag --lib guarded_owned_deposit_charges_root_verification_work_budget
cargo test -p postfiat-execution --lib duplicate_reveal_at_full_table
cargo test -p postfiat-execution --lib recovery_issued_transfer_receipts_without_root_key_are_pinned
cargo test -p postfiat-node --features new-devnet-accounts --lib keyed_commit_burns_a_recovery_confirmed_issued_transfer_fee
cargo test -p postfiat-node --features new-devnet-accounts --lib recovery_and_direct_fastpay_receipts_are_pinned
```
