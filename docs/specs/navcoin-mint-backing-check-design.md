# NAVCoin Mint Backing Check: Design Note

**Status:** design note for founder review. It answers open item G6 of `docs/specs/navcoin-vault-v1.md`. The change in Section 7 is in code behind a governed height that is not set on any network. Nothing changes on a chain until governance sets that height.
**Scope of the code read:** `crates/execution/src` at the commit that adds this note (parent `ad33891d7`). Every line reference is at that commit.
**Task:** `task_0d5e7c86521e6cf5e8e0ce1263339bb6`.
**Component:** `navcoin` (`superstructure/navcoin/component.toml`).

Line references use a file tag and a line number, for example `E:3140`:

| Tag | File |
| --- | --- |
| E | `crates/execution/src/nft_escrow_asset_execution.rs` |
| V | `crates/execution/src/nav_vault_asset_execution.rs` |
| H | `crates/execution/src/issued_asset_ledger_helpers.rs` |
| B | `crates/execution/src/b23_facility.rs` |
| S | `crates/execution/src/solana_bridge.rs` |
| X | `crates/execution/src/entrypoints.rs` |
| T | `crates/types/src/market_nav_asset_types.rs` |
| N | `crates/node/src/block_replay_wallet.rs` |

## 1. Limits of this note, stated first

- **Nothing here proves a reserve.** Every check discussed compares supply with figures that a reserve packet declares. Whether the packet is true is the job of the proof profile (`crates/nav_reserve_protocol`), which this note does not examine.
- **The new rules are not live.** `navcoin_mint_backing_v1_activation_height` is unset everywhere. With it unset, the three new branches cannot run.
- **No full-chain replay was run.** One must be run against the archived chain before any release that contains this change.
- **Live exposure was not measured.** This note does not say how much shielded supply, or how many issuer payments, exist on any network today.
- **One condition of the argument stays unenforced.** A reserve packet may declare less supply than exists (gap M1, Section 8). The change does not close it. Section 9 asks the founder whether to.
- **Not verified:** whether any archived block holds an issuer payment of a NAV-tracked asset. Replay does not depend on the answer, because the rule is off below the height. Operations do: such a flow must move to `nav_mint_at_nav` before activation.

## 2. Short answer

The question in G6 was: should a mint be refused when it would break the backing rule `A·U ≥ S·F`?

1. **The paid paths are bounded today.** A subscription (legacy, v2 or private) takes in at least the NAV value of what it mints. A bridge credit is bounded by a proven deposit. No change is needed there.
2. **The unpaid path is the issuer mint.** It takes nothing in. It is bounded by a supply cap, `nav_supply_cap_exceeded`. Where the packet declares at least the real supply, that cap and the collateral check on the packet together imply the backing rule against the packet's own figures. Evaluating the backing rule a second time at the mint would refuse nothing extra.
3. **The cap has three holes.** They are in the code today, and each is shown by a test:
   - An issuer `issued_payment` raises supply with no cap at all.
   - The cap is compared with ledger supply only. Shielded supply shows up as free room.
   - `nav_redeem_at_nav` burns atoms and leaves the cap in place, so the same atoms can be minted again.
4. **Recommendation:** close all three with three small changes behind one new height. This is built and tested.

Only the issuer's key can use any of the three holes. No holder or outside party can.

## 3. Terms

All examples use an asset with 6 decimals: 1,000,000 atoms are one unit. NAV figures are per whole unit.

| Term | Meaning | Where |
| --- | --- | --- |
| `A` | `verified_net_assets` of a reserve packet, in the asset's valuation unit | field of `NavReservePacket` |
| `Sp` | `circulating_supply` declared by the packet, in atoms | field of `NavReservePacket` |
| `S` | total supply that exists, in atoms: ledger supply plus shielded supply | |
| `nav` | `nav_per_unit` of the packet | field of `NavReservePacket` |
| `F` | NAV floor per unit. `F = floor(nav · f / 10000)` with a floor factor `f ≤ 10000`, so `F ≤ nav` (rule R2 of the vault spec) | `compute_nav_floor_with_unit_scale` |
| `U` | unit scale, `10^precision` of the asset | E:2124 |
| cap | `NavTrackedAsset.circulating_supply`. Set to `Sp` when the packet is finalized. Later raised by subscriptions, lowered by route redemptions, raised by proven bridge deposits | E:2651 |
| ledger supply | `issued_asset_supply`: trust lines, open escrows, open offers, FastLane reserve, route custody, source custody, bridge holds and collected private fees. It does **not** count shielded (Orchard) balances | H:1413; the comment at H:1651 says "non-Orchard supply" |
| shielded supply | `live_total` of the asset in the Orchard pool | `AssetOrchardAssetBalance` |

The packet check, made when a packet is submitted, is `A ≥ ceil(Sp · nav / U)` (`validate_nav_reserve_collateralization_with_unit_scale`, T:1017, called at E:2132, code `nav_reserve_undercollateralized`).

## 4. Every path that raises the supply of a NAV-tracked asset

Method: every write to `authorized_valid_supply_atoms` and to `circulating_supply`, every credit with `AssetMovementOpKind::NavMint` or `BridgeCredit`, and every caller of `issued_asset_supply` in `crates/execution/src` was read. Paths 1 to 9 raise supply. Paths 10 to 12 look like mints and are not. The last column describes the code as it runs today, with the new height unset.

| # | Path | Function | Paid in, and where it goes | Checks that limit it today | Can it leave supply unbacked today? |
| --- | --- | --- | --- | --- | --- |
| 1 | Issuer mint, `nav_mint_at_nav`, no settlement | `apply_asset_operation`, E:3070 | Nothing | Packet must be the finalized one and not stale or halted (`ensure_nav_asset_live_for_epoch`, E:3083). No overdue redemption (`nav_redemptions_overdue`, E:3109). Ledger supply after the mint ≤ cap (`nav_supply_cap_exceeded`, E:3140). Asset `max_supply`. Refused for a vault-bridge asset once bridge rules are active (`vault_bridge_out_of_lane_issuance`) | **Yes, in two cases.** (a) Shielded supply exists: the mint can pass the cap by that amount. (b) Atoms were redeemed with `nav_redeem_at_nav` since the packet: they can be minted again. Otherwise no |
| 2 | Issuer mint with vault-bridge settlement | same handler, then `apply_nav_mint_vault_bridge_settlement`, V:1119 | A settlement-asset allocation of exactly the NAV value, rounded up (`nav_vault_bridge_settlement_amount_mismatch`, V:1163). The allocation is retired | All of path 1, plus the allocation checks | No. The mint brings its own value. The cap is miscounted as in path 1, but nothing unpaid passes through this path |
| 3 | B23 facility credit | `b23_facility_credit_minted_inventory`, B:66 | Nothing. It is a hook inside paths 1 and 2 | It runs after the path 1 checks have passed. It adds the amount to the route's `authorized_valid_supply_atoms`. From `navcoin_vault_safety_v1` it refuses a route that is not live | Same as the mint it is part of. It adds no limit of its own |
| 4 | **Issuer `issued_payment`** | `apply_issued_payment_for_op`, H:589, mint branch at H:744 | Nothing | Asset `max_supply` only. Refused for a vault-bridge asset once bridge rules are active (H:746). Refused for an asset on an opted-in facility route (`pftl_uniswap_issuer_payment_disabled`, H:791). Refused for a Solana source series after its release height (H:637) | **Yes, without limit**, for any other NAV-tracked asset. No cap, no epoch check, no halt check. A v2 route requires that the asset has no `max_supply` (V:4625), so on such an asset nothing bounds it |
| 5 | Legacy primary subscribe | `apply_pftl_uniswap_primary_subscribe`, V:4387 | `minted × price` settlement atoms, where `price` is the NAV of one atom rounded up (V:7236). It goes to `settlement_reserve_atoms` | Route live. Packet pinned and at most 100 blocks old (`MAX_PFTL_UNISWAP_PRICING_AGE_BLOCKS`, V:7219). Route supply cap (V:4464). The cap rises by exactly the minted amount (V:4542) | No. It is paid at or above NAV and opens no room for path 1 |
| 6 | Primary subscribe v2 | `apply_pftl_uniswap_primary_subscribe_v2`, V:5139 | Base value rounded up, times the issue multiplier. Base value goes to `settlement_reserve_atoms` | Route live. Reservation. Policy issue capacity (`pftl_uniswap_issue_capacity_exceeded`, V:4985). Packet pinned and fresh by the 100-block rule and by the policy's `max_nav_age_blocks` (V:7152). The cap rises by exactly the minted amount (V:5345) | No, for the same reason |
| 7 | Private primary issue | `apply_asset_orchard_private_primary_issue_route_transition`, V:5367 | Same as path 6, paid from the shielded pool. The minted atoms are shielded | Same as path 6 (V:5425). The cap rises by the minted amount (V:5550) | No by itself. But it creates shielded supply, which opens case (a) of path 1 |
| 8 | Bridge deposit credit (Ethereum, Solana) | `apply_vault_bridge_deposit_claim_with_orchard_and_holds`, V:2403; S:213 | A finalized deposit on the source chain, one for one | Deposit record and proof. Supply here counts shielded balances (`bridge_supply_after_claim`, V:2856). The cap may grow only by proven, unclaimed backing (`proof_bounded_nav_cap_exceeded`, V:2666; S:217) | No, given the deposit proof |
| 9 | Vault-bridge mint from receipts, and redeem settlement paid in a vault-bridge asset | `apply_vault_bridge_mint_from_receipts`, V:3611; `apply_nav_redeem_vault_bridge_settlement`, V:625 | Counted bridge receipts, one for one | Live epoch. Unallocated counted receipt capacity (`insufficient_vault_bridge_receipt_capacity`, V:3839, V:887). Asset `max_supply`. Neither compares with the cap | No, given the receipts |
| 10 | Return import, source refund | `apply_pftl_uniswap_return_import`, V:6788; `apply_pftl_uniswap_refund_source`, V:6581 | A burn or an unspent export on the Ethereum side | Bounded by `ethereum_spendable_supply_atoms` or the outstanding claim. These atoms were already in ledger supply as route custody | Not a mint. Supply does not change (rule R10 of the vault spec) |
| 11 | Route init with opening inventory | `apply_pftl_uniswap_route_init_v2`, V:4561 | Nothing | Opening inventory must equal both ledger supply and the cap (`pftl_uniswap_opening_inventory_supply_mismatch`, V:4658) | Not a mint. It records supply that exists |
| 12 | Offers, escrows, atomic swaps with the issuer as a party | H:1178; E:553; X:1309 | | All three refuse an issuer endpoint (`unsupported_issuer_offer`, `unsupported_issued_escrow_party`, `issuer_leg_not_supported`) | Not possible |

The `market_ops_finalize` envelope and its `max_mint_atoms` appear in no row. No path reads them. That part of G6 is confirmed.

## 5. The actual risk

### 5.1 When the cap stands in for the backing rule

Take the packet's own figures. The packet check gives `A·U ≥ Sp·nav`. The floor `F` is never above `nav`. So for any total supply `S ≤ Sp`:

`A·U ≥ Sp·nav ≥ S·nav ≥ S·F`.

That is rule R1. An unpaid mint that keeps `S` at or under `Sp` cannot break R1 against the packet. Calling `post_mint_backing_invariant_holds` with the packet's `A` at the mint would compare the same numbers again.

The cap moves after finalization, and each move keeps the argument:

- A subscription raises the cap and the supply by the same amount and pays at least `nav` per atom into the route reserve. Room under the cap does not change.
- A route redemption lowers both by the same amount (V:5729, V:5968).
- A bridge deposit raises the cap only by proven backing.

The argument needs **four** conditions. Three concern mints and one concerns the packet.

| # | Condition | Holds today? |
| --- | --- | --- |
| C1 | Every unpaid mint is held to the cap | No. Hole 1 |
| C2 | The cap is compared with total supply `S`, not with ledger supply | No. Hole 2 |
| C3 | The cap falls when atoms are burned for value | No. Hole 3 |
| C4 | When a packet is finalized, `Sp` is at least `S` | Enforced only for vault-bridge profiles (`vault_bridge_circulating_supply_mismatch`, V:9229). For other profiles nothing compares `Sp` with real supply |

C4 is about packets, not mints. If `Sp` is below `S` at finalization, R1 can already be false before any mint, and every issuer mint is refused because supply is over the cap. Holes 1 to 3 are how supply gets past the cap **between** packets. The change in Section 7 closes them. It does not touch C4.

### 5.2 Hole 1: issuer `issued_payment` (path 4)

The issuer pays atoms from itself to a holder. That is a mint. The handler checks `max_supply` and nothing about NAV.

Test `issuer_payment_mint_of_nav_asset_follows_activation_height`, before the height:

- Cap 2,000,000 atoms (2 units). Ledger supply 2,000,000. No shielded supply. NAV 7.0 per unit.
- `nav_mint_at_nav` of 1 atom: refused, `nav_supply_cap_exceeded`.
- `issued_payment` of 1,000,000 atoms from the issuer: accepted.
- Supply is now 3 units against a cap of 2 units. The packet covers 14.0 of value and the supply claims 21.0.

By reading, it also works on a halted asset and on a stale packet: the handler checks neither. The same payment is accepted for a source series of a NAV-tracked family (test `issuer_payment_mint_of_source_series_follows_activation_height`). The series id is not itself registered as a NAV asset, so a lookup by exact id does not find it.

Conditions: the asset is NAV-tracked, is not vault-bridge-profiled, and is not on an opted-in facility route. The signer is the issuer.

### 5.3 Hole 2: shielded supply is not counted (path 1, case a)

The cap counts every atom. Private issue raises it (V:5550) and puts the atoms in the shielded pool. The mint check compares the cap with ledger supply, which leaves shielded atoms out. The difference looks like room.

Test `nav_mint_cap_counts_shielded_supply_from_activation_height`, before the height:

- Cap 3,000,000. Trust lines 2,000,000. Shielded 1,000,000. Total supply equals the cap.
- `nav_mint_at_nav` of 1,000,000: accepted, nothing paid in.
- Total supply is now 4,000,000 against a cap of 3,000,000.

The size of the hole is the shielded supply of the asset. It opens whenever a holder shields atoms or a private issue runs. The bridge deposit path already counts shielded balances (`bridge_supply_after_claim`, V:2856). The issuer mint does not.

### 5.4 Hole 3: `nav_redeem_at_nav` leaves the cap in place (path 1, case b)

`nav_redeem_at_nav` debits the holder at once (E:3341) and records a pending redemption. The redemption has two states, pending and settled. No path returns the atoms. The handler does not lower the cap. Route redemptions do.

Test `nav_redeem_at_nav_lowers_the_cap_from_activation_height`, before the height:

- Cap 2,000,000. Supply 2,000,000. A holder redeems 500,000. Supply 1,500,000. Cap still 2,000,000.
- The issuer mints 500,000 in the same epoch: accepted, nothing paid in.
- Supply is back at 2,000,000 while 500,000 atoms of redemption value are still owed.

The size of the hole is the amount redeemed this way since the last finalized packet. It closes at the next packet. `nav_redemptions_overdue` blocks the mint only after the profile's settlement deadline has passed.

A plain burn or a clawback also lowers supply under an unchanged cap. No value leaves the reserve in those cases, so minting back to the cap is still covered. The change leaves them alone.

### 5.5 What is not a risk

- Paths 2 and 5 to 9. Each is paid or proven, and none opens room for an unpaid mint, except through hole 2.
- The envelope figure `max_mint_atoms` not being enforced. Section 6, option D, shows that enforcing it would be wrong for the issuer mint.

## 6. Options

### Option A: no code change

- **Refuses:** nothing new.
- **Cost:** none. Section 3.3 of the vault spec would list the three holes as known.
- **Replay:** unaffected.
- **Why not:** hole 1 makes the cap optional for the issuer. A cap that the capped party can step around is not a cap.

### Option B: close the three holes in the existing cap (recommended, built)

Three changes behind `navcoin_mint_backing_v1_activation_height`. They establish C1, C2 and C3.

| | B1 | B2 | B3 |
| --- | --- | --- | --- |
| Rule | An issuer `issued_payment` cannot raise the supply of a NAV-tracked asset or of a source series of one. The issuer uses `nav_mint_at_nav` | The `nav_mint_at_nav` cap is compared with total supply: ledger supply plus shielded supply | `nav_redeem_at_nav` lowers the cap by the redeemed amount, as a route redemption does |
| Refuses | Every payment whose sender is the issuer of such an asset | A mint where `ledger supply + shielded supply + amount > cap` | Nothing itself. A later mint of the redeemed atoms is refused by the existing cap |
| Code | `nav_issuer_payment_disabled` | `nav_shielded_supply_cap_exceeded` | existing `nav_supply_cap_exceeded` |
| Where | H:756 | E:3148 | E:3363 |
| Figures read | Whether the asset, or its family, is in `nav_assets` | The cap; ledger supply; `live_total` from the Orchard balances already passed to the handler | The cap and the redeemed amount |
| Freshness | Current ledger state | Cap: the last finalized packet plus later moves. Ledger supply: current. Shielded supply: the end of the previous block (see below) | Current ledger state |

- **Shielded supply is never ahead of the mint.** A block holds one kind of batch. The replay code branches on `batch_kind` (N:3455) and, for a transparent block, takes the Orchard balances from the shielded state before it executes any transaction (N:3459). An asset transaction is in a transparent block, so no shielded action runs between that reading and the mint. This is by reading; no test puts a shielded action and a mint in one block.
- **Does not refuse:** a payment between holders, a payment back to the issuer, an issuer payment of an asset that is not NAV-tracked (test `rule_leaves_other_issued_payments_alone`), a mint the packet covers, or any redemption. B3 uses a saturating subtraction: a cap already below the redeemed amount goes to zero and the exit is accepted (test `nav_redeem_at_nav_is_never_refused_over_the_cap`).
- **What changes for an honest issuer:** after a `nav_redeem_at_nav`, the issuer can no longer re-issue the redeemed atoms under the same packet. It must finalize a packet that declares them. This is the one change in B that removes something an operator can do today.
- **Replay:** with the height unset, or below it, all three branches are skipped and every archived block executes as before. From the height, two refusals are new and one existing field (`circulating_supply` of the asset) takes a lower value after a `nav_redeem_at_nav`. No field is added.
- **Cost:** three changes, about 60 lines, in two handlers. The standard wiring for a governed height is about 70 lines in seven source files. Tests are one new file.
- **Age of the cap:** B adds no freshness rule. The existing one stays: a profile with `max_epoch_gap_blocks` stops the mint when the packet is too old (`nav_reserve_stale_deadman`). An asset with no profile has no age limit (gap M2).

### Option C: evaluate the backing rule at the issuer mint

Call `post_mint_backing_invariant_holds_with_unit_scale(A, total supply after, nav, U)` with `A` from the finalized packet.

- **Refuses:** a mint where `A·U < (S + m)·nav`.
- **Figures read:** `A` from the packet record. It is as old as the packet.
- **Problem:** with option B in place it is never stronger, and in one case it is wrong. `A` does not include value paid into the route reserve after the packet. Example, at NAV 1.0: the packet has `A = 3.0` and `Sp` = 3 units, and supply is 2 units, so 1 unit of declared room. A subscriber then buys 1 unit and pays 1.0 into the route reserve. Supply is 3 units and the cap is 4 units. The issuer now mints the declared 1 unit. The cap allows it and the reserve, now 4.0, covers it. Option C compares `A = 3.0` with 4 units at 1.0 and refuses a backed mint.
- **To fix that** the check would have to add the route reserve inflow since the packet, converted between the settlement asset and the valuation unit. That is new accounting state, not one check.
- **Replay:** gated, so unaffected below the height.
- **Cost:** medium. A packet lookup, unit handling, and a new running figure per asset.

### Option D: enforce the envelope's `max_mint_atoms`

- **Refuses:** an issuer mint above the envelope's figure for the epoch.
- **Figures read:** the `market_ops_finalize` envelope. It exists only if the operator submitted one for the epoch. Three of its five limits (policy maximum, venue bid depth, cooldown) are operator inputs. The capacity limit is computed from `A` and `Sp`.
- **Problem:** the envelope measures room **beyond** the declared supply `Sp`. The issuer mint fills room **up to** `Sp`. With a floor factor of 10000 bps, `F = nav` and the remaining capacity is rounding dust. Every mint the packet declared in advance would be refused.
- **To make it work** the envelope would have to become mandatory for each epoch, and the ledger would have to count atoms minted against it. That changes how issuance is declared.
- **Replay:** gated, so unaffected below the height.
- **Cost:** high. New state, a new mandatory step for operators, and a change to the issuance model.

## 7. Recommendation

**Option B.** Reasons:

1. It fixes what the analysis found broken. Where the packet declares the real supply, the cap already implies the backing rule. The cap is what leaks, in three places, and B closes the three.
2. It refuses only actions that the issuer can still perform the right way. A legitimate mint goes through `nav_mint_at_nav` under a packet that declares it.
3. It reads no stale reserve figure and adds no state field. Options C and D both need new accounting to avoid refusing backed mints.
4. It is three small changes in two handlers and is gated, so archived blocks are untouched.

B does not make the backing rule hold by itself. It makes the cap hold between packets. Whether a packet may under-declare supply (C4) is a separate decision, in Section 9.

### What is built

| Piece | Where |
| --- | --- |
| Governance kind `navcoin_mint_backing_v1_activation_height` and accessor | `crates/types/src/shielded_bridge_governance.rs` |
| Kind accepted by amendment validation | `crates/consensus_cobalt/src/internal_validation.rs` |
| `AssetExecutionCompatibility` field, builder, `navcoin_mint_backing_v1_active(block_height)` | E:1367 |
| Height passed from governance into execution; zero and past heights refused | `crates/node/src/execution_actions.rs` |
| CLI `ratify-navcoin-mint-backing-v1-activation-height` | `crates/node/src/main_parts/` |
| Rule B1 | H:756 |
| Rule B2 | E:3148 |
| Rule B3 | E:3363 |
| Tests | `crates/execution/src/navcoin_mint_backing_tests.rs` |

The height is one-way: the earliest committed height wins, as for `navcoin_vault_safety_v1`.

Tests, each run with the height unset, set but not reached, and reached:

| Test | Shows |
| --- | --- |
| `issuer_payment_mint_of_nav_asset_follows_activation_height` | Hole 1 before the height. From it, `nav_issuer_payment_disabled` and unchanged balances |
| `issuer_payment_mint_of_source_series_follows_activation_height` | The same for a source series |
| `rule_leaves_other_issued_payments_alone` | B1 refuses nothing else |
| `nav_mint_cap_counts_shielded_supply_from_activation_height` | Hole 2 before the height. From it, `nav_shielded_supply_cap_exceeded`. A covered mint is accepted at every height |
| `nav_mint_cap_is_unchanged_without_shielded_supply` | With no shielded supply of the asset, B2 equals the old cap |
| `nav_redeem_at_nav_lowers_the_cap_from_activation_height` | Hole 3 before the height. From it, the cap follows the burn and the re-mint is refused |
| `nav_redeem_at_nav_is_never_refused_over_the_cap` | B3 never refuses a redemption |

Result of `cargo test -p postfiat-execution --lib` at this commit: 342 passed, 0 failed, 2 ignored. The 7 tests above are among them. `train_a_activation_heights_are_one_way` (types) and `train_a_activation_kinds_ratify_certify_apply_and_switch_at_the_height` (node) cover the new kind and pass.

Not built: a status field that reports the new height over RPC, a runbook, and a Lean model of the three rules.

### Before activation

1. Run a full-chain replay with the height unset. It must reach the same state roots.
2. Search the archive and the operator scripts for issuer payments of NAV-tracked assets. Move each such flow to `nav_mint_at_nav`.
3. For each live asset, compare the cap with total supply, shielded included. Where the cap is lower, B2 refuses every issuer mint until a packet declares the full supply. That is the correct result, and the operator should know it in advance.

## 8. Open after this change

| # | Gap | Severity |
| --- | --- | --- |
| M1 | Condition C4. A reserve packet's `circulating_supply` is not compared with real supply, except for vault-bridge profiles. A packet that declares less than the real supply passes the collateral check and overstates NAV per unit. After B1 the issuer can no longer create that state by payment, but nothing refuses such a packet | medium |
| M2 | An asset with no proof profile has no age limit on its packet, so its cap never expires | low |
| M3 | B1 was tested on a fixture family whose profile is not a vault-bridge profile. For a true vault-bridge family the existing out-of-lane check looks up the exact asset id (`is_vault_bridge_profiled_asset`, V:7524), so by reading it does not match a source series today. That reading was not tested on a vault-bridge fixture. B1 covers the series in both cases | low |
| M4 | Live exposure to holes 1 to 3 was not measured on any network | low |

## 9. Questions for the founder

Each has a recommended answer. B1 and B2 do not depend on any of them.

1. **Issuer payments of a NAV-tracked asset: refuse outright (built), or allow them up to the cap?** Recommended: refuse. Allowing them up to the cap would let the issuer mint on a halted asset or a stale packet, because only `nav_mint_at_nav` makes those checks.
2. **Keep B3: should `nav_redeem_at_nav` lower the cap (built)?** Recommended: yes. The cost is that an issuer cannot re-issue redeemed atoms until the next packet. A no removes one block of code and its test, and leaves hole 3 open.
3. **Should every reserve packet be refused when its `circulating_supply` is below total supply, as vault-bridge packets are (not built)?** Recommended: yes, as a separate change. It closes M1. The cost: on a route with live subscriptions, supply can rise between the moment a packet is built and the block that takes it, and that packet would then be refused and have to be rebuilt.

## 10. Commands

```
# the new rules and their before/after behaviour
cargo test -p postfiat-execution --lib navcoin_mint_backing

# the height is one-way; it is refused at zero or in the past; it reaches execution
cargo test -p postfiat-types --lib train_a_activation_heights_are_one_way
cargo test -p postfiat-node --lib train_a_activation_kinds_ratify_certify_apply_and_switch_at_the_height

# where the three rules sit
grep -n "navcoin_mint_backing_v1_active(block_height)" crates/execution/src/*.rs
```

## 11. History

| Date | Change |
| --- | --- |
| 2026-12-02 | First version. Path table, three holes found, option B built behind `navcoin_mint_backing_v1_activation_height`. |
