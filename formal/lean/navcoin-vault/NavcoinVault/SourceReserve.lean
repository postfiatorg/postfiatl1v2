import NavcoinVault.RouteState

/-!
# Per-source reserve principal and the pooled remainder

Hand-written Lean 4 model of the source custody accounting in
`crates/execution/src/pftl_source_settlement.rs` (`pftl_source_totals`,
`pftl_legacy_principal`, `pftl_source_subscription`, `pftl_source_redeem`,
`pftl_source_govern`) and `b23_facility_fund_source` in
`crates/execution/src/b23_facility.rs`.

A route holds one aggregate figure, `settlement_reserve_atoms`. Part of it is principal
recorded for a named source asset (`PftlUniswapSourceCustody.principal_atoms`). The rest
is the pooled remainder. A redemption that names a source asset may draw only on that
source's principal. A redemption that names none may draw only on the pooled remainder.

This is a model of the reserve figures only. It is separate from the route state machine
in `Transitions.lean`: that machine keeps one reserve figure and takes the base value as
a free input. The two are not composed. Counters are unbounded `Nat`. The spread counter,
reservation escrows and the source asset checks (`pftl_source_asset_check`) are left out.
-/

namespace NavcoinVault

/-- The reserve figures of one route. `sourcePrincipal` holds one row per governed source
    asset; a row may hold zero. -/
structure ReserveLedger where
  settlementReserve : Nat
  sourcePrincipal : List (String × Nat)
  deriving Repr, DecidableEq

namespace ReserveLedger

/-- `pftl_source_totals(..).0`: the principal recorded for all named sources. -/
def sourceTotal (l : ReserveLedger) : Nat :=
  AssocMap.sumVals l.sourcePrincipal

/-- `pftl_legacy_principal`: the part of the reserve that belongs to no named source. -/
def pooled (l : ReserveLedger) : Nat :=
  l.settlementReserve - l.sourceTotal

/-- Source principal never exceeds the aggregate reserve (`pftl_source_accounting`), and
    there is one row per source asset (`duplicate source custody`). -/
structure Valid (l : ReserveLedger) : Prop where
  sourceWithinReserve : l.sourceTotal ≤ l.settlementReserve
  sourceNoDup : AssocMap.NoDupKeys l.sourcePrincipal

end ReserveLedger

inductive ReserveAction where
  /-- `pftl_source_govern`: the issuer adds a source row with zero principal. -/
  | governSource (asset : String)
  /-- A subscription or reserve funding paid in the route's own settlement asset. -/
  | creditPooled (amount : Nat)
  /-- A subscription (`pftl_source_subscription`) or reserve funding
      (`b23_facility_fund_source`) paid in a named source asset. -/
  | creditSource (asset : String) (amount : Nat)
  /-- A redemption that names no source asset (`pftl_source_redeem` with `None`). -/
  | redeemPooled (baseValue : Nat)
  /-- A redemption that names a source asset (`pftl_source_redeem` with `Some`). -/
  | redeemSource (asset : String) (baseValue : Nat)
  deriving Repr, DecidableEq

def reserveStep (l : ReserveLedger) (act : ReserveAction) : Except String ReserveLedger :=
  match act with
  | .governSource asset =>
    match AssocMap.lookup l.sourcePrincipal asset with
    | some _ => Except.ok l
    | none => Except.ok { l with sourcePrincipal := AssocMap.upsert l.sourcePrincipal asset 0 }
  | .creditPooled amount =>
    Except.ok { l with settlementReserve := l.settlementReserve + amount }
  | .creditSource asset amount =>
    match AssocMap.lookup l.sourcePrincipal asset with
    | none => Except.error "pftl_source_not_governed"
    | some principal =>
      Except.ok {
        settlementReserve := l.settlementReserve + amount
        sourcePrincipal := AssocMap.upsert l.sourcePrincipal asset (principal + amount)
      }
  | .redeemPooled baseValue =>
    if l.settlementReserve < baseValue then
      Except.error "pftl_uniswap_redemption_unavailable"
    else if l.pooled < baseValue then
      Except.error "pftl_legacy_reserve_unavailable"
    else
      Except.ok { l with settlementReserve := l.settlementReserve - baseValue }
  | .redeemSource asset baseValue =>
    if l.settlementReserve < baseValue then
      Except.error "pftl_uniswap_redemption_unavailable"
    else
      match AssocMap.lookup l.sourcePrincipal asset with
      | none => Except.error "pftl_source_reserve_missing"
      | some principal =>
        if principal < baseValue then
          Except.error "pftl_source_reserve_unavailable"
        else
          Except.ok {
            settlementReserve := l.settlementReserve - baseValue
            sourcePrincipal := AssocMap.upsert l.sourcePrincipal asset (principal - baseValue)
          }

/-- Every step keeps source principal within the aggregate reserve. -/
theorem reserveStep_preserves_valid {l l' : ReserveLedger} {act : ReserveAction}
    (hv : l.Valid) (hstep : reserveStep l act = Except.ok l') : l'.Valid := by
  have hw := hv.sourceWithinReserve
  simp only [ReserveLedger.sourceTotal] at hw
  cases act with
  | governSource asset =>
    simp only [reserveStep] at hstep
    cases hlk : AssocMap.lookup l.sourcePrincipal asset with
    | some p => rw [hlk] at hstep; injection hstep with hs; subst hs; exact hv
    | none =>
      rw [hlk] at hstep; injection hstep with hs; subst hs
      have hsum := AssocMap.sumVals_upsert_none 0 hlk
      exact {
        sourceWithinReserve := by simp only [ReserveLedger.sourceTotal]; omega
        sourceNoDup := AssocMap.noDupKeys_upsert hv.sourceNoDup asset 0
      }
  | creditPooled amount =>
    simp only [reserveStep] at hstep
    injection hstep with hs; subst hs
    exact {
      sourceWithinReserve := by simp only [ReserveLedger.sourceTotal]; omega
      sourceNoDup := hv.sourceNoDup
    }
  | creditSource asset amount =>
    simp only [reserveStep] at hstep
    cases hlk : AssocMap.lookup l.sourcePrincipal asset with
    | none => rw [hlk] at hstep; contradiction
    | some p =>
      rw [hlk] at hstep; injection hstep with hs; subst hs
      have hsum := AssocMap.sumVals_upsert_some (p + amount) hlk
      exact {
        sourceWithinReserve := by simp only [ReserveLedger.sourceTotal]; omega
        sourceNoDup := AssocMap.noDupKeys_upsert hv.sourceNoDup asset _
      }
  | redeemPooled baseValue =>
    simp only [reserveStep] at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    rename_i _ hpool
    injection hstep with hs; subst hs
    simp only [ReserveLedger.pooled, ReserveLedger.sourceTotal] at hpool
    exact {
      sourceWithinReserve := by simp only [ReserveLedger.sourceTotal]; omega
      sourceNoDup := hv.sourceNoDup
    }
  | redeemSource asset baseValue =>
    simp only [reserveStep] at hstep
    split at hstep; · contradiction
    cases hlk : AssocMap.lookup l.sourcePrincipal asset with
    | none => rw [hlk] at hstep; contradiction
    | some p =>
      rw [hlk] at hstep; dsimp only at hstep
      split at hstep; · contradiction
      injection hstep with hs; subst hs
      have hsum := AssocMap.sumVals_upsert_some (p - baseValue) hlk
      have hle := AssocMap.lookup_le_sumVals hlk
      exact {
        sourceWithinReserve := by simp only [ReserveLedger.sourceTotal]; omega
        sourceNoDup := AssocMap.noDupKeys_upsert hv.sourceNoDup asset _
      }

/-- A redemption that names no source is refused when the pooled remainder is below the
    base value, even when the aggregate reserve would cover it. -/
theorem pooled_redeem_refused_beyond_pooled_remainder {l : ReserveLedger} {baseValue : Nat}
    (hreserve : baseValue ≤ l.settlementReserve) (hpool : l.pooled < baseValue) :
    reserveStep l (.redeemPooled baseValue) = Except.error "pftl_legacy_reserve_unavailable" := by
  have h1 : ¬ l.settlementReserve < baseValue := by omega
  simp [reserveStep, h1, hpool]

/-- A redemption that names no source draws only on the pooled remainder: it takes the
    base value out of the pooled remainder and leaves every source row as it was. -/
theorem pooled_redeem_draws_only_on_pooled_remainder {l l' : ReserveLedger} {baseValue : Nat}
    (hv : l.Valid) (hstep : reserveStep l (.redeemPooled baseValue) = Except.ok l') :
    baseValue ≤ l.pooled ∧
    l'.pooled + baseValue = l.pooled ∧
    l'.sourcePrincipal = l.sourcePrincipal := by
  have hw := hv.sourceWithinReserve
  simp only [reserveStep] at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i _ hpool
  injection hstep with hs; subst hs
  simp only [ReserveLedger.pooled, ReserveLedger.sourceTotal] at hpool hw ⊢
  exact ⟨by omega, by omega, trivial⟩

/-- A redemption that names a source draws only on that source's principal: it is bounded
    by that principal, lowers it by the base value, and leaves the pooled remainder and
    every other source row as they were. -/
theorem source_redeem_draws_only_on_named_source {l l' : ReserveLedger}
    {asset : String} {baseValue : Nat}
    (hv : l.Valid) (hstep : reserveStep l (.redeemSource asset baseValue) = Except.ok l') :
    ∃ principal,
      AssocMap.lookup l.sourcePrincipal asset = some principal ∧
      baseValue ≤ principal ∧
      AssocMap.lookup l'.sourcePrincipal asset = some (principal - baseValue) ∧
      (∀ other, other ≠ asset →
        AssocMap.lookup l'.sourcePrincipal other = AssocMap.lookup l.sourcePrincipal other) ∧
      l'.pooled = l.pooled := by
  have hw := hv.sourceWithinReserve
  simp only [reserveStep] at hstep
  split at hstep; · contradiction
  cases hlk : AssocMap.lookup l.sourcePrincipal asset with
  | none => rw [hlk] at hstep; contradiction
  | some p =>
    rw [hlk] at hstep; dsimp only at hstep
    split at hstep; · contradiction
    rename_i _ hlt
    injection hstep with hs; subst hs
    have hsum := AssocMap.sumVals_upsert_some (p - baseValue) hlk
    have hle := AssocMap.lookup_le_sumVals hlk
    refine ⟨p, rfl, by omega, AssocMap.lookup_upsert_self _ _ _, ?_, ?_⟩
    · intro other hne
      exact AssocMap.lookup_upsert_ne _ _ hne
    · simp only [ReserveLedger.pooled, ReserveLedger.sourceTotal] at hw ⊢
      omega

/-- A redemption that names a source is refused when that source's principal is below the
    base value, whatever the pooled remainder and the other sources hold. -/
theorem source_redeem_refused_beyond_named_principal {l : ReserveLedger}
    {asset : String} {principal baseValue : Nat}
    (hreserve : baseValue ≤ l.settlementReserve)
    (hlk : AssocMap.lookup l.sourcePrincipal asset = some principal)
    (hlt : principal < baseValue) :
    reserveStep l (.redeemSource asset baseValue) =
      Except.error "pftl_source_reserve_unavailable" := by
  have h1 : ¬ l.settlementReserve < baseValue := by omega
  simp [reserveStep, h1, hlk, hlt]

/-- A pooled credit adds to the pooled remainder and preserves every source row.
    A source credit preserves the remainder and adds its amount to total source principal. -/
theorem credit_keeps_pooled_and_sources_apart {l l' : ReserveLedger}
    (hv : l.Valid) :
    (∀ amount, reserveStep l (.creditPooled amount) = Except.ok l' →
      l'.pooled = l.pooled + amount ∧ l'.sourcePrincipal = l.sourcePrincipal) ∧
    (∀ asset amount, reserveStep l (.creditSource asset amount) = Except.ok l' →
      l'.pooled = l.pooled ∧ l'.sourceTotal = l.sourceTotal + amount) := by
  have hw := hv.sourceWithinReserve
  constructor
  · intro amount hstep
    simp only [reserveStep] at hstep
    injection hstep with hs; subst hs
    simp only [ReserveLedger.pooled, ReserveLedger.sourceTotal] at hw ⊢
    exact ⟨by omega, trivial⟩
  · intro asset amount hstep
    simp only [reserveStep] at hstep
    cases hlk : AssocMap.lookup l.sourcePrincipal asset with
    | none => rw [hlk] at hstep; contradiction
    | some p =>
      rw [hlk] at hstep; injection hstep with hs; subst hs
      have hsum := AssocMap.sumVals_upsert_some (p + amount) hlk
      simp only [ReserveLedger.pooled, ReserveLedger.sourceTotal] at hw ⊢
      exact ⟨by omega, by omega⟩

end NavcoinVault
