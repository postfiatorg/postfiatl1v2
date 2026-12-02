/-
  Hand-written Lean 4 model of transparent DEX limit-order price comparison,
  remaining-ratio fill limit checks, residual offers, and model-only locked-fund
  accounting loosely based on `docs/specs/xrpl-dex-v1-design.md`,
  `crates/execution/src/fees_offer_planning.rs`,
  `crates/execution/src/issued_asset_ledger_helpers.rs`, and
  `crates/types/src/market_nav_asset_types.rs`.

  This is a model, not verification of the Rust code. See `README.md`.
-/

namespace DexOrderbook

/-- Offer lifecycle state (`openOffer`, `filled`, `canceled`). -/
inductive OfferState where
  | openOffer
  | filled
  | canceled
  deriving DecidableEq, Repr

/-- Limit offer from the creator's perspective (`takerGets` = sell side locked by creator,
    `takerPays` = buy side requested by creator). `getsFilled` is a model-only ghost field. -/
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

/-- Model-only maker account balance split between spendable and offer-locked amounts. -/
structure MakerFunds where
  spendable : Nat
  locked : Nat
  deriving DecidableEq, Repr

/-- Well-formedness invariant loosely based on `Offer::validate` in
    `crates/types/src/market_nav_asset_types.rs:2079-2127` (`getsFilled` is a model-only
    ghost field; includes both `getsRemaining + getsFilled ≤ origTakerGets` and
    `paysRemaining ≤ origTakerPays`). -/
def Offer.WellFormed (o : Offer) : Prop :=
  o.takerGetsAsset ≠ o.takerPaysAsset ∧
  o.origTakerGets > 0 ∧
  o.origTakerPays > 0 ∧
  o.getsRemaining + o.getsFilled ≤ o.origTakerGets ∧
  o.paysRemaining ≤ o.origTakerPays ∧
  (o.state = .openOffer → o.getsRemaining > 0 ∧ o.paysRemaining > 0) ∧
  (o.state = .filled → o.getsRemaining = 0 ∧ o.paysRemaining = 0) ∧
  (o.state = .canceled → o.getsRemaining = 0 ∧ o.paysRemaining = 0)

/-- Create a new open offer (with no prior crossing fills), locking `takerGets` in the
    model-only `MakerFunds.locked` ledger. -/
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

/-- Create a resting residual offer after partial taker crossing
    (`crates/execution/src/fees_offer_planning.rs:723-737`), where remaining amounts
    `remGets ≤ origGets` and `remPays ≤ origPays` may differ in ratio from originals. -/
def createResidualOffer (funds : MakerFunds) (getsAsset paysAsset : String)
    (origGets origPays remGets remPays : Nat) :
    Option (MakerFunds × Offer) :=
  if getsAsset == paysAsset || origGets == 0 || origPays == 0 || remGets == 0 || remPays == 0 then
    none
  else if remGets > origGets || remPays > origPays then
    none
  else if funds.spendable < remGets then
    none
  else
    let offer : Offer := {
      takerGetsAsset := getsAsset
      takerPaysAsset := paysAsset
      origTakerGets := origGets
      origTakerPays := origPays
      getsRemaining := remGets
      paysRemaining := remPays
      getsFilled := origGets - remGets
      state := .openOffer
    }
    some ({ spendable := funds.spendable - remGets, locked := funds.locked + remGets }, offer)

/-- Execute a fill on an open offer checked against the **remaining** limit ratio
    (`takerSends * o.getsRemaining ≥ makerSends * o.paysRemaining`, aligning with
    remaining-ratio fill sizing in `crates/execution/src/fees_offer_planning.rs:1210-1235`).
    When either `remGets == 0` or `remPays == 0`, the offer closes as `.filled` and
    zeroes both remaining fields (`fees_offer_planning.rs:1115-1121`); returning any
    unconsumed `remGets` to `funds.spendable` is model-only accounting. -/
def fillOffer (funds : MakerFunds) (o : Offer) (makerSends takerSends : Nat) :
    Option (MakerFunds × Offer) :=
  if o.state != .openOffer then
    none
  else if makerSends == 0 || takerSends == 0 then
    none
  else if makerSends > o.getsRemaining || takerSends > o.paysRemaining || funds.locked < o.getsRemaining then
    none
  else if takerSends * o.getsRemaining < makerSends * o.paysRemaining then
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

/-- Cancel an open offer, returning `o.getsRemaining` to spendable balance in the
    model-only ledger and zeroing both remaining fields (`fees_offer_planning.rs:569-572`). -/
def cancelOffer (funds : MakerFunds) (o : Offer) : Option (MakerFunds × Offer) :=
  if o.state != .openOffer || funds.locked < o.getsRemaining then
    none
  else
    some (
      { spendable := funds.spendable + o.getsRemaining, locked := funds.locked - o.getsRemaining },
      { o with getsRemaining := 0, paysRemaining := 0, state := .canceled }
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

/-- Creating a fresh offer produces a well-formed open offer and conserves model-only
    maker funds (`spendable + locked`). -/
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
      refine ⟨⟨hbad.1.1, by omega, by omega, by simp, Nat.le_refl _,
        fun _ => ⟨by omega, by omega⟩, fun h => by contradiction, fun h => by contradiction⟩, ?_, rfl⟩
      dsimp only
      omega

/-- Creating a resting residual offer produces a well-formed open offer and conserves
    model-only maker funds (`spendable + locked`). -/
theorem createResidualOffer_wf_and_conserves_funds
    (f f' : MakerFunds) (ga pa : String) (og op rg rp : Nat) (o : Offer)
    (h : createResidualOffer f ga pa og op rg rp = some (f', o)) :
    o.WellFormed ∧
    f'.spendable + f'.locked = f.spendable + f.locked ∧
    o.state = .openOffer := by
  unfold createResidualOffer at h
  split at h
  · contradiction
  · rename_i hbad
    split at h
    · contradiction
    · rename_i hrem
      split at h
      · contradiction
      · rename_i hsp
        injection h with hpair
        injection hpair with hf' ho
        subst hf' ho
        simp only [Bool.or_eq_true, beq_iff_eq, decide_eq_true_eq, not_or] at hbad hrem
        dsimp only [Offer.WellFormed]
        refine ⟨⟨hbad.1.1.1.1, by omega, by omega, by omega, by omega,
          fun _ => ⟨by omega, by omega⟩, fun h => by contradiction, fun h => by contradiction⟩, ?_, rfl⟩
        dsimp only
        omega

/-- Every accepted fill preserves `Offer.WellFormed`, never overfills `origTakerGets`,
    honors the offer's remaining limit ratio (`ts * o.getsRemaining ≥ ms * o.paysRemaining`),
    and preserves model-only maker balance accounting
    (`f'.spendable + f'.locked + ms = f.spendable + f.locked`). -/
theorem fillOffer_preserves_wf_and_price
    (f f' : MakerFunds) (o o' : Offer) (ms ts : Nat)
    (hwf : o.WellFormed)
    (h : fillOffer f o ms ts = some (f', o')) :
    o'.WellFormed ∧
    o'.getsFilled ≤ o'.origTakerGets ∧
    ts * o.getsRemaining ≥ ms * o.paysRemaining ∧
    f'.spendable + f'.locked + ms = f.spendable + f.locked := by
  rcases hwf with ⟨hasset, hposG, hposP, hsum, hpaysLe, _, _, _⟩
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
            refine ⟨⟨hasset, hposG, hposP, by dsimp only; omega, by dsimp only; omega,
              fun h => by contradiction, fun _ => ⟨rfl, rfl⟩, fun h => by contradiction⟩,
              by dsimp only; omega, by omega, by dsimp only; omega⟩
          · rename_i hopen
            injection h with hpair
            injection hpair with hf' ho'
            subst hf' ho'
            simp only [Bool.or_eq_true, beq_iff_eq, not_or] at hopen
            refine ⟨⟨hasset, hposG, hposP, by dsimp only; omega, by dsimp only; omega,
              fun _ => ⟨by dsimp only; omega, by dsimp only; omega⟩,
              fun h => by contradiction, fun h => by contradiction⟩,
              by dsimp only; omega, by omega, by dsimp only; omega⟩

/-- Canceling an open offer preserves `Offer.WellFormed` (zeroing both remaining fields),
    conserves model-only maker funds (`spendable + locked`), and immediately rejects a
    subsequent fill or double-cancel on the post-state. -/
theorem cancelOffer_conserves_funds_and_blocks_reuse
    (f f' : MakerFunds) (o o' : Offer) (ms ts : Nat)
    (hwf : o.WellFormed)
    (h : cancelOffer f o = some (f', o')) :
    o'.WellFormed ∧
    f'.spendable + f'.locked = f.spendable + f.locked ∧
    fillOffer f' o' ms ts = none ∧
    cancelOffer f' o' = none := by
  rcases hwf with ⟨hasset, hposG, hposP, hsum, _, _, _, _⟩
  unfold cancelOffer at h
  split at h
  · contradiction
  · rename_i hok
    injection h with hpair
    injection hpair with hf' ho'
    subst hf' ho'
    simp only [Bool.or_eq_true, bne_iff_ne, decide_eq_true_eq, not_or] at hok
    refine ⟨⟨hasset, hposG, hposP, by dsimp only; omega, by dsimp only; omega,
      fun h => by contradiction, fun h => by contradiction, fun _ => ⟨rfl, rfl⟩⟩,
      by dsimp only; omega, ?_, ?_⟩
    · simp [fillOffer]
    · simp [cancelOffer]

end DexOrderbook
