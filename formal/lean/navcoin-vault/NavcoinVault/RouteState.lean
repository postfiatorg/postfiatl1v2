/-!
# Post Fiat NAVCoin Multi-Venue PFTL-Uniswap Route State & Conservation Invariants

Hand-written Lean 4 model of `PftlUniswapConsensusRouteState` and its
`validate()` conservation and exposure invariants from
`crates/types/src/market_nav_asset_types.rs`. Counters are unbounded `Nat`
(the Rust fields are `u64` with checked arithmetic); there is no mechanical
link to the Rust source. See `README.md`.

Zero external dependencies (pure Lean 4 core).
-/

namespace NavcoinVault

/-! ## Canonical Finite Association Maps (`String → α`)

We represent `BTreeMap<String, α>` cleanly as duplicate-free association lists
so that all map operations are executable (for `Main.lean`) and admit concise,
zero-dependency proofs of exact sum conservation.
-/

namespace AssocMap

def lookup {α : Type} (m : List (String × α)) (k : String) : Option α :=
  match m with
  | [] => none
  | (k', v) :: rest => if k == k' then some v else lookup rest k

def contains {α : Type} (m : List (String × α)) (k : String) : Bool :=
  (lookup m k).isSome

def keys {α : Type} (m : List (String × α)) : List String :=
  m.map Prod.fst

def NoDupKeys {α : Type} : List (String × α) → Prop
  | [] => True
  | (k, _) :: rest => lookup rest k = none ∧ NoDupKeys rest

def AllPosVals : List (String × Nat) → Prop
  | [] => True
  | (_, v) :: rest => v > 0 ∧ AllPosVals rest

def DisjointKeys {α β : Type} (m1 : List (String × α)) (m2 : List (String × β)) : Prop :=
  ∀ k, lookup m1 k ≠ none → lookup m2 k = none

def sumVals : List (String × Nat) → Nat
  | [] => 0
  | (_, v) :: rest => v + sumVals rest

def upsert {α : Type} (m : List (String × α)) (k : String) (v : α) : List (String × α) :=
  match m with
  | [] => [(k, v)]
  | (k', v') :: rest =>
    if k == k' then (k', v) :: rest
    else (k', v') :: upsert rest k v

def remove {α : Type} (m : List (String × α)) (k : String) : List (String × α) :=
  match m with
  | [] => []
  | (k', v') :: rest =>
    if k == k' then rest
    else (k', v') :: remove rest k

/-- Models `pftl_uniswap_credit_native_route_balance` (`nav_vault_asset_execution.rs`).
    Assumes `amount > 0` (nonzero credit). -/
def credit (m : List (String × Nat)) (k : String) (amount : Nat) : List (String × Nat) :=
  let cur := (lookup m k).getD 0
  upsert m k (cur + amount)

/-- Models `pftl_uniswap_debit_native_route_balance` (`nav_vault_asset_execution.rs`). -/
def debit (m : List (String × Nat)) (k : String) (amount : Nat) : Option (List (String × Nat)) :=
  let cur := (lookup m k).getD 0
  if cur < amount then none
  else
    let next := cur - amount
    if next == 0 then some (remove m k)
    else some (upsert m k next)

/-! ### Algebraic Lemmas on `AssocMap` -/

theorem lookup_upsert_self {α : Type} (m : List (String × α)) (k : String) (v : α) :
    lookup (upsert m k v) k = some v := by
  induction m with
  | nil => simp [upsert, lookup]
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    unfold upsert
    by_cases h : (k == k') = true
    · have hk : k = k' := eq_of_beq h
      subst hk
      simp [lookup]
    · simp only [h, Bool.false_eq_true, ↓reduceIte, lookup]
      exact ih

theorem lookup_upsert_ne {α : Type} (m : List (String × α)) {k k2 : String} (v : α)
    (hne : k2 ≠ k) :
    lookup (upsert m k v) k2 = lookup m k2 := by
  induction m with
  | nil =>
    have hbeq : (k2 == k) = false := beq_false_of_ne hne
    simp [upsert, lookup, hbeq]
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    unfold upsert
    by_cases h : (k == k') = true
    · have hk : k = k' := eq_of_beq h
      subst hk
      have hbeq : (k2 == k) = false := beq_false_of_ne hne
      simp [lookup, hbeq]
    · simp only [h, Bool.false_eq_true, ↓reduceIte, lookup]
      by_cases h2 : (k2 == k') = true
      · simp [h2]
      · simp [h2, ih]

theorem lookup_remove_self {α : Type} {m : List (String × α)} (hnd : NoDupKeys m) (k : String) :
    lookup (remove m k) k = none := by
  induction m with
  | nil => simp [remove, lookup]
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    rcases hnd with ⟨hfresh, hnd'⟩
    unfold remove
    by_cases h : (k == k') = true
    · have hk : k = k' := eq_of_beq h
      subst hk
      simpa using hfresh
    · simp only [h, Bool.false_eq_true, ↓reduceIte, lookup]
      exact ih hnd'

theorem lookup_remove_ne {α : Type} (m : List (String × α)) {k k2 : String} (hne : k2 ≠ k) :
    lookup (remove m k) k2 = lookup m k2 := by
  induction m with
  | nil => simp [remove, lookup]
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    unfold remove
    by_cases h : (k == k') = true
    · have hk : k = k' := eq_of_beq h
      subst hk
      have hbeq : (k2 == k) = false := beq_false_of_ne hne
      simp [lookup, hbeq]
    · simp only [h, Bool.false_eq_true, ↓reduceIte, lookup]
      by_cases h2 : (k2 == k') = true
      · simp [h2]
      · simp [h2, ih]

theorem noDupKeys_upsert {α : Type} {m : List (String × α)} (hnd : NoDupKeys m)
    (k : String) (v : α) : NoDupKeys (upsert m k v) := by
  induction m with
  | nil => simp [upsert, NoDupKeys, lookup]
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    rcases hnd with ⟨hfresh, hnd'⟩
    unfold upsert
    by_cases h : (k == k') = true
    · simp [h, NoDupKeys, hfresh, hnd']
    · simp only [h, Bool.false_eq_true, ↓reduceIte, NoDupKeys]
      have hne : k' ≠ k := by
        intro heq; subst heq; simp at h
      exact ⟨by rw [lookup_upsert_ne tl v hne]; exact hfresh, ih hnd'⟩

theorem noDupKeys_remove {α : Type} {m : List (String × α)} (hnd : NoDupKeys m) (k : String) :
    NoDupKeys (remove m k) := by
  induction m with
  | nil => simp [remove, NoDupKeys]
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    rcases hnd with ⟨hfresh, hnd'⟩
    unfold remove
    by_cases h : (k == k') = true
    · simp [h, hnd']
    · simp only [h, Bool.false_eq_true, ↓reduceIte, NoDupKeys]
      have hne : k' ≠ k := by
        intro heq; subst heq; simp at h
      exact ⟨by rw [lookup_remove_ne tl hne]; exact hfresh, ih hnd'⟩

theorem allPosVals_upsert {m : List (String × Nat)} (hpos : AllPosVals m)
    (k : String) {v : Nat} (hv : v > 0) : AllPosVals (upsert m k v) := by
  induction m with
  | nil => simp [upsert, AllPosVals, hv]
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    rcases hpos with ⟨hv', hpos'⟩
    unfold upsert
    by_cases h : (k == k') = true
    · simp [h, AllPosVals, hv, hpos']
    · simp [h, AllPosVals, hv', ih hpos']

theorem allPosVals_remove {m : List (String × Nat)} (hpos : AllPosVals m) (k : String) :
    AllPosVals (remove m k) := by
  induction m with
  | nil => simp [remove, AllPosVals]
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    rcases hpos with ⟨hv', hpos'⟩
    unfold remove
    by_cases h : (k == k') = true
    · simp [h, hpos']
    · simp [h, AllPosVals, hv', ih hpos']

theorem lookup_le_sumVals {m : List (String × Nat)} {k : String} {v : Nat}
    (h : lookup m k = some v) : v ≤ sumVals m := by
  induction m with
  | nil => simp [lookup] at h
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    unfold lookup at h
    by_cases heq : (k == k') = true
    · simp only [heq, ↓reduceIte, Option.some.injEq] at h
      subst h
      simp [sumVals]
    · simp only [heq, Bool.false_eq_true, ↓reduceIte] at h
      have htl := ih h
      simp only [sumVals]
      omega

theorem lookup_pos_of_allPosVals {m : List (String × Nat)} (hpos : AllPosVals m)
    {k : String} {v : Nat} (h : lookup m k = some v) : v > 0 := by
  induction m with
  | nil => simp [lookup] at h
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    rcases hpos with ⟨hv', hpos'⟩
    unfold lookup at h
    by_cases heq : (k == k') = true
    · simp only [heq, ↓reduceIte, Option.some.injEq] at h
      subst h
      exact hv'
    · simp only [heq, Bool.false_eq_true, ↓reduceIte] at h
      exact ih hpos' h

theorem sumVals_upsert_none {m : List (String × Nat)} {k : String} (v : Nat)
    (hnone : lookup m k = none) :
    sumVals (upsert m k v) = sumVals m + v := by
  induction m with
  | nil => simp [upsert, sumVals]
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    unfold lookup at hnone
    by_cases h : (k == k') = true
    · simp [h] at hnone
    · simp only [h, Bool.false_eq_true, ↓reduceIte] at hnone
      simp only [upsert, h, Bool.false_eq_true, ↓reduceIte, sumVals]
      rw [ih hnone]
      omega

theorem sumVals_upsert_some {m : List (String × Nat)} {k : String} {old : Nat} (newVal : Nat)
    (hsome : lookup m k = some old) :
    sumVals (upsert m k newVal) + old = sumVals m + newVal := by
  induction m with
  | nil => simp [lookup] at hsome
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    unfold lookup at hsome
    by_cases h : (k == k') = true
    · simp only [h, ↓reduceIte, Option.some.injEq] at hsome
      subst hsome
      simp only [upsert, h, ↓reduceIte, sumVals]
      omega
    · simp only [h, Bool.false_eq_true, ↓reduceIte] at hsome
      simp only [upsert, h, Bool.false_eq_true, ↓reduceIte, sumVals]
      have htl := ih hsome
      omega

theorem sumVals_remove_some {m : List (String × Nat)} {k : String} {old : Nat}
    (hsome : lookup m k = some old) :
    sumVals (remove m k) + old = sumVals m := by
  induction m with
  | nil => simp [lookup] at hsome
  | cons hd tl ih =>
    rcases hd with ⟨k', v'⟩
    unfold lookup at hsome
    by_cases h : (k == k') = true
    · simp only [h, ↓reduceIte, Option.some.injEq] at hsome
      subst hsome
      simp only [remove, h, ↓reduceIte, sumVals]
      omega
    · simp only [h, Bool.false_eq_true, ↓reduceIte] at hsome
      simp only [remove, h, Bool.false_eq_true, ↓reduceIte, sumVals]
      have htl := ih hsome
      omega

theorem sumVals_credit (m : List (String × Nat)) (k : String) (amount : Nat) :
    sumVals (credit m k amount) = sumVals m + amount := by
  unfold credit
  cases h : lookup m k with
  | none =>
    simp only [Option.getD_none, Nat.zero_add]
    exact sumVals_upsert_none amount h
  | some old =>
    simp only [Option.getD_some]
    have hs := sumVals_upsert_some (old + amount) h
    omega

theorem noDupKeys_credit {m : List (String × Nat)} (hnd : NoDupKeys m) (k : String) (amount : Nat) :
    NoDupKeys (credit m k amount) :=
  noDupKeys_upsert hnd k _

theorem allPosVals_credit {m : List (String × Nat)} (hpos : AllPosVals m) (k : String)
    {amount : Nat} (hamt : amount > 0) :
    AllPosVals (credit m k amount) := by
  unfold credit
  exact allPosVals_upsert hpos k (by omega)

theorem debit_spec {m m' : List (String × Nat)} {k : String} {amount : Nat}
    (hnd : NoDupKeys m) (hpos : AllPosVals m)
    (hdeb : debit m k amount = some m') :
    amount ≤ sumVals m ∧
    sumVals m' + amount = sumVals m ∧
    NoDupKeys m' ∧
    AllPosVals m' := by
  unfold debit at hdeb
  cases hlk : lookup m k with
  | none =>
    rw [hlk] at hdeb
    simp only [Option.getD_none] at hdeb
    by_cases hlt : 0 < amount
    · simp [hlt] at hdeb
    · have ha0 : amount = 0 := by omega
      subst ha0
      simp only [Nat.lt_irrefl, ↓reduceIte, Nat.sub_zero, beq_self_eq_true,
        Option.some.injEq] at hdeb
      subst hdeb
      have hrem : remove m k = m := by
        clear hpos hnd
        induction m with
        | nil => rfl
        | cons hd tl ih =>
          rcases hd with ⟨k', v'⟩
          unfold lookup at hlk
          by_cases h : (k == k') = true
          · simp [h] at hlk
          · simp only [h, Bool.false_eq_true, ↓reduceIte] at hlk
            simp only [remove, h, Bool.false_eq_true, ↓reduceIte, ih hlk]
      rw [hrem]
      exact ⟨Nat.zero_le _, by omega, hnd, hpos⟩
  | some old =>
    rw [hlk] at hdeb
    simp only [Option.getD_some] at hdeb
    by_cases hlt : old < amount
    · simp [hlt] at hdeb
    · simp only [hlt, ↓reduceIte] at hdeb
      have hle_sum : old ≤ sumVals m := lookup_le_sumVals hlk
      by_cases hzero : (old - amount == 0) = true
      · simp only [hzero, ↓reduceIte, Option.some.injEq] at hdeb
        subst hdeb
        have heq : old = amount := by
          have : old - amount = 0 := eq_of_beq hzero
          omega
        subst heq
        exact ⟨hle_sum, sumVals_remove_some hlk, noDupKeys_remove hnd k, allPosVals_remove hpos k⟩
      · simp only [hzero, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at hdeb
        subst hdeb
        have hpos_next : old - amount > 0 := by
          have : old - amount ≠ 0 := by intro heq; simp [heq] at hzero
          omega
        have hs := sumVals_upsert_some (old - amount) hlk
        refine ⟨by omega, by omega, noDupKeys_upsert hnd k _, allPosVals_upsert hpos k hpos_next⟩

end AssocMap

/-! ## Route State Data Structures (`market_nav_asset_types.rs`) -/

inductive ExportPacketStatus where
  | sourceDebited
  | sourceRefunded
  | destinationConsumed
  deriving Repr, DecidableEq

structure ExportPacket where
  packetHash : String
  sourceWallet : String
  ethRecipient : String
  amountAtoms : Nat
  status : ExportPacketStatus
  deriving Repr, DecidableEq

/-- All export packets have positive `amountAtoms` and matching key hash. -/
def AllValidPackets : List (String × ExportPacket) → Prop
  | [] => True
  | (h, pkt) :: rest => pkt.packetHash = h ∧ pkt.amountAtoms > 0 ∧ AllValidPackets rest

/-- Hand-written Lean model of `PftlUniswapConsensusRouteState`
    (`market_nav_asset_types.rs`) with its v2 primary-market substate. -/
structure RouteState where
  isV2 : Bool
  routeSupplyCap : Nat
  packetNotionalCap : Nat
  liveValueEnabled : Bool
  paused : Bool
  b23FacilityEnabled : Bool
  authorizedValidSupply : Nat
  pftlSpendableSupply : Nat
  nativeSpendableBalances : List (String × Nat)
  ethereumSpendableSupply : Nat
  otherRegisteredVenueSupply : Nat
  outstandingBridgeClaims : Nat
  pendingReturnImportClaims : Nat
  settlementReserve : Nat
  activeReservations : List (String × Nat)
  exportEntitlements : List (String × Nat)
  exportPackets : List (String × ExportPacket)
  issueCapacity : Nat
  issueCapacityUsed : Nat
  redeemCapacity : Nat
  redeemCapacityUsed : Nat
  deriving Repr, DecidableEq

namespace RouteState

/-- `live_supply` (`market_nav_asset_types.rs`). -/
def liveSupply (s : RouteState) : Nat :=
  s.pftlSpendableSupply +
  s.outstandingBridgeClaims +
  s.pendingReturnImportClaims +
  s.ethereumSpendableSupply +
  s.otherRegisteredVenueSupply

/-- `capped_exposure` (`market_nav_asset_types.rs`). -/
def cappedExposure (s : RouteState) : Nat :=
  if s.isV2 then
    s.ethereumSpendableSupply + s.outstandingBridgeClaims
  else
    s.authorizedValidSupply

/-- `reserved_export` (`market_nav_asset_types.rs`). -/
def reservedExport (s : RouteState) : Nat :=
  if s.isV2 then
    AssocMap.sumVals s.activeReservations + AssocMap.sumVals s.exportEntitlements
  else
    0

/-- `native_sum` (`market_nav_asset_types.rs`). -/
def nativeSum (s : RouteState) : Nat :=
  AssocMap.sumVals s.nativeSpendableBalances

/-- Net Ethereum-side wrapped exposure (`ethereum_spendable_supply + outstanding_bridge_claims`). -/
def ethExposure (s : RouteState) : Nat :=
  s.ethereumSpendableSupply + s.outstandingBridgeClaims

/-- Conservation, cap, and map well-formedness invariant modelling
    `PftlUniswapConsensusRouteState::validate()` (`market_nav_asset_types.rs`)
    and `PftlUniswapRouteV2State::validate()` (`market_nav_asset_types.rs`). -/
structure Valid (s : RouteState) : Prop where
  capsPos : s.routeSupplyCap > 0 ∧ s.packetNotionalCap > 0
  supplyConserved : s.liveSupply = s.authorizedValidSupply
  nativeSumMatches : s.nativeSum = s.pftlSpendableSupply
  exposureBounded : s.cappedExposure + s.reservedExport ≤ s.routeSupplyCap
  nativeNoDup : AssocMap.NoDupKeys s.nativeSpendableBalances
  nativeAllPos : AssocMap.AllPosVals s.nativeSpendableBalances
  resNoDup : AssocMap.NoDupKeys s.activeReservations
  resAllPos : AssocMap.AllPosVals s.activeReservations
  entNoDup : AssocMap.NoDupKeys s.exportEntitlements
  entAllPos : AssocMap.AllPosVals s.exportEntitlements
  pktNoDup : AssocMap.NoDupKeys s.exportPackets
  pktAllValid : AllValidPackets s.exportPackets
  resEntDisjoint : AssocMap.DisjointKeys s.activeReservations s.exportEntitlements
  issueCapBounded : s.isV2 = true → s.issueCapacityUsed + AssocMap.sumVals s.activeReservations ≤ s.issueCapacity
  redeemCapBounded : s.isV2 = true → s.redeemCapacityUsed ≤ s.redeemCapacity

/-- Decidable executable validator mirroring `PftlUniswapConsensusRouteState::validate()`
    for runtime checking in `Main.lean`. -/
def checkValidBool (s : RouteState) : Bool :=
  s.routeSupplyCap > 0 &&
  s.packetNotionalCap > 0 &&
  s.liveSupply == s.authorizedValidSupply &&
  s.nativeSum == s.pftlSpendableSupply &&
  s.cappedExposure + s.reservedExport ≤ s.routeSupplyCap &&
  (!s.isV2 || (s.issueCapacityUsed + AssocMap.sumVals s.activeReservations ≤ s.issueCapacity &&
               s.redeemCapacityUsed ≤ s.redeemCapacity))

end RouteState

end NavcoinVault
