/-
  Hand-written Lean 4 model of transparent DEX limit-order price comparison,
  partial/full fill bounds, limit-price preservation, and locked-fund
  accounting from `docs/specs/xrpl-dex-v1-design.md`,
  `crates/execution/src/fees_offer_planning.rs`,
  `crates/execution/src/issued_asset_ledger_helpers.rs`, and
  `crates/types/src/market_nav_asset_types.rs`.

  This is a model, not verification of the Rust code. See `README.md`.
-/

namespace DexOrderbook

/-- Offer lifecycle state matching `docs/specs/xrpl-dex-v1-design.md`. -/
inductive OfferState where
  | openOffer
  | filled
  | canceled
  | unfunded
  deriving DecidableEq, Repr

/-- Limit offer from the creator's perspective (`takerGets` = sell side locked by creator,
    `takerPays` = buy side requested by creator). -/
structure Offer where
  takerGetsAsset : String
  takerPaysAsset : String
  origTakerGets : Nat
  origTakerPays : Nat
  getsRemaining : Nat
  paysRemaining : Nat
  getsFilled : Nat
  state : OfferState
  deriving DecidableEq, Repr

/-- Cross-multiplied integer price comparison over remaining amounts (`o1` is at least as
    good for the taker as `o2` when `o1.paysRemaining / o1.getsRemaining ≤
    o2.paysRemaining / o2.getsRemaining`), matching `compare_offer_price_for_taker`
    in `crates/execution/src/fees_offer_planning.rs:1201-1208`. Zero floating point. -/
def priceLe (o1 o2 : Offer) : Prop :=
  o1.paysRemaining * o2.getsRemaining ≤ o2.paysRemaining * o1.getsRemaining

/-- Maker account balance split between spendable and offer-locked amounts. -/
structure MakerFunds where
  spendable : Nat
  locked : Nat
  deriving DecidableEq, Repr

/-- Well-formedness invariant for an offer matching `Offer::validate` in
    `crates/types/src/market_nav_asset_types.rs:2079-2127`. -/
def Offer.WellFormed (o : Offer) : Prop :=
  o.takerGetsAsset ≠ o.takerPaysAsset ∧
  o.origTakerGets > 0 ∧
  o.origTakerPays > 0 ∧
  o.getsRemaining + o.getsFilled ≤ o.origTakerGets ∧
  (o.state = .openOffer → o.getsRemaining > 0 ∧ o.paysRemaining > 0) ∧
  (o.state = .filled → o.getsRemaining = 0 ∧ o.paysRemaining = 0)

/-- Create a new open offer, locking `takerGets` from the maker's spendable balance. -/
def createOffer (funds : MakerFunds) (getsAsset paysAsset : String) (takerGets takerPays : Nat) :
    Option (MakerFunds × Offer) :=
  if getsAsset == paysAsset || takerGets == 0 || takerPays == 0 then
    none
  else if funds.spendable < takerGets then
    none
  else
    let offer : Offer := {
      takerGetsAsset := getsAsset
      takerPaysAsset := paysAsset
      origTakerGets := takerGets
      origTakerPays := takerPays
      getsRemaining := takerGets
      paysRemaining := takerPays
      getsFilled := 0
      state := .openOffer
    }
    some ({ spendable := funds.spendable - takerGets, locked := funds.locked + takerGets }, offer)

/-- Execute a deterministic fill on an open offer: maker sends `makerSends` of `takerGetsAsset`
    and receives `takerSends` of `takerPaysAsset` at or better than the limit price.
    When either `remGets == 0` or `remPays == 0`, the offer closes as `.filled`, both
    remaining fields become `0`, and any unconsumed `remGets` is returned to `spendable`
    (matching `apply_offer_fills` and `Offer::validate`). -/
def fillOffer (funds : MakerFunds) (o : Offer) (makerSends takerSends : Nat) :
    Option (MakerFunds × Offer) :=
  if o.state != .openOffer then
    none
  else if makerSends == 0 || takerSends == 0 then
    none
  else if makerSends > o.getsRemaining || takerSends > o.paysRemaining || funds.locked < o.getsRemaining then
    none
  else if takerSends * o.origTakerGets < makerSends * o.origTakerPays then
    none
  else
    let remGets := o.getsRemaining - makerSends
    let remPays := o.paysRemaining - takerSends
    if remGets == 0 || remPays == 0 then
      let nextOffer : Offer := {
        o with
        getsRemaining := 0
        paysRemaining := 0
        getsFilled := o.getsFilled + makerSends
        state := .filled
      }
      some (
        { spendable := funds.spendable + remGets, locked := funds.locked - o.getsRemaining },
        nextOffer
      )
    else
      let nextOffer : Offer := {
        o with
        getsRemaining := remGets
        paysRemaining := remPays
        getsFilled := o.getsFilled + makerSends
        state := .openOffer
      }
      some ({ funds with locked := funds.locked - makerSends }, nextOffer)

/-- Cancel an open offer, returning its exact unconsumed `getsRemaining` to spendable balance. -/
def cancelOffer (funds : MakerFunds) (o : Offer) : Option (MakerFunds × Offer) :=
  if o.state != .openOffer || funds.locked < o.getsRemaining then
    none
  else
    some (
      { spendable := funds.spendable + o.getsRemaining, locked := funds.locked - o.getsRemaining },
      { o with state := .canceled }
    )

theorem priceLe_refl (o : Offer) : priceLe o o := by
  unfold priceLe
  exact Nat.le_refl _

/-- Cross-multiplied integer price ordering over remaining amounts is transitive across
    all offers with positive `getsRemaining`. -/
theorem priceLe_trans (a b c : Offer)
    (hb : b.getsRemaining > 0)
    (hab : priceLe a b) (hbc : priceLe b c) :
    priceLe a c := by
  unfold priceLe at *
  have h1 : a.paysRemaining * b.getsRemaining * c.getsRemaining ≤
            b.paysRemaining * a.getsRemaining * c.getsRemaining :=
    Nat.mul_le_mul_right c.getsRemaining hab
  have h2 : b.paysRemaining * c.getsRemaining * a.getsRemaining ≤
            c.paysRemaining * b.getsRemaining * a.getsRemaining :=
    Nat.mul_le_mul_right a.getsRemaining hbc
  have hmid : b.paysRemaining * a.getsRemaining * c.getsRemaining =
              b.paysRemaining * c.getsRemaining * a.getsRemaining := by
    rw [Nat.mul_assoc, Nat.mul_comm a.getsRemaining c.getsRemaining, ← Nat.mul_assoc]
  have hchain : a.paysRemaining * b.getsRemaining * c.getsRemaining ≤
                c.paysRemaining * b.getsRemaining * a.getsRemaining :=
    Nat.le_trans h1 (hmid ▸ h2)
  have hl : a.paysRemaining * c.getsRemaining * b.getsRemaining =
            a.paysRemaining * b.getsRemaining * c.getsRemaining := by
    rw [Nat.mul_assoc, Nat.mul_comm c.getsRemaining b.getsRemaining, ← Nat.mul_assoc]
  have hr : c.paysRemaining * a.getsRemaining * b.getsRemaining =
            c.paysRemaining * b.getsRemaining * a.getsRemaining := by
    rw [Nat.mul_assoc, Nat.mul_comm a.getsRemaining b.getsRemaining, ← Nat.mul_assoc]
  have hchain' : a.paysRemaining * c.getsRemaining * b.getsRemaining ≤
                 c.paysRemaining * a.getsRemaining * b.getsRemaining := by
    rw [hl, hr]
    exact hchain
  exact Nat.le_of_mul_le_mul_right hchain' hb

/-- Creating an offer produces a well-formed open offer and conserves total maker funds
    (`spendable + locked`). -/
theorem createOffer_wf_and_conserves_funds
    (f f' : MakerFunds) (ga pa : String) (tg tp : Nat) (o : Offer)
    (h : createOffer f ga pa tg tp = some (f', o)) :
    o.WellFormed ∧
    f'.spendable + f'.locked = f.spendable + f.locked ∧
    o.state = .openOffer := by
  unfold createOffer at h
  split at h
  · contradiction
  · rename_i hbad
    split at h
    · contradiction
    · rename_i hsp
      injection h with hpair
      injection hpair with hf' ho
      subst hf' ho
      simp only [Bool.or_eq_true, beq_iff_eq, not_or] at hbad
      dsimp only [Offer.WellFormed]
      refine ⟨⟨hbad.1.1, by omega, by omega, by simp, fun _ => ⟨by omega, by omega⟩, fun h => by contradiction⟩, ?_, rfl⟩
      dsimp only
      omega

/-- Every accepted fill preserves `Offer.WellFormed`, never overfills `origTakerGets`,
    honors the maker's limit price, and preserves total maker balance accounting
    (`f'.spendable + f'.locked + ms = f.spendable + f.locked`). -/
theorem fillOffer_preserves_wf_and_price
    (f f' : MakerFunds) (o o' : Offer) (ms ts : Nat)
    (hwf : o.WellFormed)
    (h : fillOffer f o ms ts = some (f', o')) :
    o'.WellFormed ∧
    o'.getsFilled ≤ o'.origTakerGets ∧
    ts * o.origTakerGets ≥ ms * o.origTakerPays ∧
    f'.spendable + f'.locked + ms = f.spendable + f.locked := by
  rcases hwf with ⟨hasset, hposG, hposP, hsum, _, _⟩
  unfold fillOffer at h
  split at h
  · contradiction
  · split at h
    · contradiction
    · split at h
      · contradiction
      · rename_i hbounds
        split at h
        · contradiction
        · rename_i hprice
          simp only [Bool.or_eq_true, decide_eq_true_eq, not_or] at hbounds
          dsimp only at h
          split at h
          · injection h with hpair
            injection hpair with hf' ho'
            subst hf' ho'
            refine ⟨⟨hasset, hposG, hposP, by dsimp only; omega, fun h => by contradiction, fun _ => ⟨rfl, rfl⟩⟩,
              by dsimp only; omega, by omega, by dsimp only; omega⟩
          · rename_i hopen
            injection h with hpair
            injection hpair with hf' ho'
            subst hf' ho'
            simp only [Bool.or_eq_true, beq_iff_eq, not_or] at hopen
            refine ⟨⟨hasset, hposG, hposP, by dsimp only; omega,
              fun _ => ⟨by dsimp only; omega, by dsimp only; omega⟩, fun h => by contradiction⟩,
              by dsimp only; omega, by omega, by dsimp only; omega⟩

/-- Canceling an open offer conserves total maker funds (`spendable + locked`) and
    immediately rejects a subsequent fill or double-cancel on the post-state. -/
theorem cancelOffer_conserves_funds_and_blocks_reuse
    (f f' : MakerFunds) (o o' : Offer) (ms ts : Nat)
    (h : cancelOffer f o = some (f', o')) :
    f'.spendable + f'.locked = f.spendable + f.locked ∧
    fillOffer f' o' ms ts = none ∧
    cancelOffer f' o' = none := by
  unfold cancelOffer at h
  split at h
  · contradiction
  · rename_i hok
    injection h with hpair
    injection hpair with hf' ho'
    subst hf' ho'
    simp only [Bool.or_eq_true, bne_iff_ne, decide_eq_true_eq, not_or] at hok
    refine ⟨by dsimp only; omega, ?_, ?_⟩
    · simp [fillOffer]
    · simp [cancelOffer]

end DexOrderbook
