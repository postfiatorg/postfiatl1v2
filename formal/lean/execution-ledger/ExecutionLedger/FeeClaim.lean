/-
  Hand-written model of rejected-transaction fee claiming (`tec_` semantics)
  from `crates/execution/src/rejected_fee_claim.rs`.

  Models `FEE_CLAIM_EXCLUDED_REJECTION_CODES`, `rejection_code_is_fee_claimable`,
  `single_signer_fee_claim_debit`, and `apply_fee_claim_debit`.
-/

import ExecutionLedger.Transfer

namespace ExecutionLedger

/-- Rejection codes never fee-claimed (`FEE_CLAIM_EXCLUDED_REJECTION_CODES`). -/
def feeClaimExcludedCodes : List String := [
  "swap_expired",
  "atomic_swap_paused",
  "atomic_swap_not_active",
  "account_set_not_active",
  "issued_payment_v2_not_active",
  "yolo_target_inactive"
]

/-- Whether a receipt rejection code is eligible for `tec_` fee claiming. -/
def rejectionCodeIsFeeClaimable (code : String) : Bool :=
  !feeClaimExcludedCodes.contains code && !code.startsWith "tec_"

/-- Inputs to a single-signer rejected-transaction fee claim. -/
structure FeeClaimRequest where
  receiptAccepted : Bool
  receiptCode : String
  featureActive : Bool
  domainAndSigValid : Bool
  payer : String
  pubKey : String
  sequence : Nat
  fee : Nat
  minimumFee : Nat
  deriving DecidableEq, Repr

/-- Attempt to claim and burn the declared fee from a rejected transaction.
    Returns `(nextLedger, claimed, nextReceiptCode)`. -/
def claimRejectedFee (l : Ledger) (req : FeeClaimRequest) : Ledger × Bool × String :=
  if req.receiptAccepted || !req.featureActive || !rejectionCodeIsFeeClaimable req.receiptCode then
    (l, false, req.receiptCode)
  else if !req.domainAndSigValid then
    (l, false, req.receiptCode)
  else
    match lookupAccount l.accounts req.payer with
    | none => (l, false, req.receiptCode)
    | some acc =>
      let expectedSeq := acc.sequence + 1
      if !keyMatches acc.boundKey req.pubKey || expectedSeq > maxU64 || req.sequence != expectedSeq then
        (l, false, req.receiptCode)
      else if req.fee < req.minimumFee || acc.balance < req.fee then
        (l, false, req.receiptCode)
      else
        let balanceAfter := acc.balance - req.fee
        if balanceAfter < requiredAccountReserve req.payer then
          (l, false, req.receiptCode)
        else
          let nextAcc : Account := {
            balance := balanceAfter
            sequence := expectedSeq
            boundKey := some req.pubKey
          }
          ({ accounts := upsertAccount l.accounts req.payer nextAcc
             burnedFees := l.burnedFees + req.fee },
           true,
           "tec_" ++ req.receiptCode)

theorem fee_claim_excluded_never_claimed (l : Ledger) (req : FeeClaimRequest)
    (hexcl : feeClaimExcludedCodes.contains req.receiptCode = true) :
    claimRejectedFee l req = (l, false, req.receiptCode) := by
  unfold claimRejectedFee rejectionCodeIsFeeClaimable
  rw [hexcl]
  simp

theorem fee_claim_tec_never_double_claimed (l : Ledger) (req : FeeClaimRequest)
    (htec : req.receiptCode.startsWith "tec_" = true) :
    claimRejectedFee l req = (l, false, req.receiptCode) := by
  unfold claimRejectedFee rejectionCodeIsFeeClaimable
  rw [htec]
  simp

theorem fee_claim_inactive_never_claimed (l : Ledger) (req : FeeClaimRequest)
    (hina : req.featureActive = false) :
    claimRejectedFee l req = (l, false, req.receiptCode) := by
  simp [claimRejectedFee, hina]

theorem fee_claim_accepted_never_claimed (l : Ledger) (req : FeeClaimRequest)
    (hacc : req.receiptAccepted = true) :
    claimRejectedFee l req = (l, false, req.receiptCode) := by
  simp [claimRejectedFee, hacc]

/-- Every fee-claim attempt (claimed or unchanged) preserves `WellFormed`. -/
theorem fee_claim_preserves_nodup (l : Ledger) (req : FeeClaimRequest)
    (hwf : l.WellFormed) :
    (claimRejectedFee l req).1.WellFormed := by
  unfold claimRejectedFee
  split
  · exact hwf
  · split
    · exact hwf
    · cases hlook : lookupAccount l.accounts req.payer with
      | none => exact hwf
      | some acc =>
        dsimp only
        split
        · exact hwf
        · split
          · exact hwf
          · split
            · exact hwf
            · exact upsertAccount_preserves_nodup l.accounts req.payer _ hwf

/-- Every fee-claim attempt (claimed or unchanged) conserves total native supply
    (`totalBalance + burnedFees`). -/
theorem fee_claim_conserves_supply (l : Ledger) (req : FeeClaimRequest)
    (hwf : l.WellFormed) :
    totalSupply (claimRejectedFee l req).1 = totalSupply l := by
  unfold claimRejectedFee
  split
  · rfl
  · split
    · rfl
    · cases hlook : lookupAccount l.accounts req.payer with
      | none => rfl
      | some acc =>
        dsimp only
        split
        · rfl
        · split
          · rfl
          · rename_i hfee
            simp only [Bool.or_eq_true, decide_eq_true_eq, not_or] at hfee
            split
            · rfl
            · unfold totalSupply
              dsimp only
              have h1 := totalBalance_upsert_existing l.accounts req.payer acc
                { balance := acc.balance - req.fee
                  sequence := acc.sequence + 1
                  boundKey := some req.pubKey } hwf hlook
              dsimp only at h1
              omega

/-- When a fee claim succeeds, the payer's sequence advances by 1, the payer can
    afford and burns `req.fee` while retaining at least its required reserve,
    `pubKey` is bound, and the receipt code receives `tec_`. -/
theorem fee_claim_claimed_effects (l l' : Ledger) (req : FeeClaimRequest) (code' : String)
    (h : claimRejectedFee l req = (l', true, code')) :
    ∃ prev next,
      lookupAccount l.accounts req.payer = some prev ∧
      lookupAccount l'.accounts req.payer = some next ∧
      next.sequence = prev.sequence + 1 ∧
      req.fee ≤ prev.balance ∧
      next.balance = prev.balance - req.fee ∧
      l'.burnedFees = l.burnedFees + req.fee ∧
      next.balance ≥ requiredAccountReserve req.payer ∧
      next.boundKey = some req.pubKey ∧
      code' = "tec_" ++ req.receiptCode := by
  unfold claimRejectedFee at h
  split at h
  · simp at h
  · split at h
    · simp at h
    · cases hlook : lookupAccount l.accounts req.payer with
      | none => rw [hlook] at h; simp at h
      | some acc =>
        rw [hlook] at h
        dsimp only at h
        split at h
        · simp at h
        · split at h
          · simp at h
          · rename_i hfee
            simp only [Bool.or_eq_true, decide_eq_true_eq, not_or] at hfee
            split at h
            · simp at h
            · rename_i hres
              simp only [Prod.mk.injEq] at h
              rcases h with ⟨hl', _, hcode⟩
              subst hl'
              subst hcode
              refine ⟨acc, _, rfl, upsertAccount_lookup_self _ _ _, rfl, by omega, rfl, rfl, ?_, rfl, rfl⟩
              dsimp only
              omega

/-- Replaying a claimed rejected transaction with the original receipt code never
    claims a second fee because the payer's sequence has already advanced. -/
theorem fee_claim_no_replay_with_original_code (l l' : Ledger) (req : FeeClaimRequest) (code' : String)
    (h : claimRejectedFee l req = (l', true, code')) :
    (claimRejectedFee l' req).2.1 = false := by
  unfold claimRejectedFee at h
  split at h
  · simp at h
  · split at h
    · simp at h
    · cases hlook : lookupAccount l.accounts req.payer with
      | none => rw [hlook] at h; simp at h
      | some acc =>
        rw [hlook] at h
        dsimp only at h
        split at h
        · simp at h
        · rename_i hseq
          split at h
          · simp at h
          · split at h
            · simp at h
            · simp only [Prod.mk.injEq] at h
              rcases h with ⟨hl', _, _⟩
              subst hl'
              simp only [Bool.or_eq_true, decide_eq_true_eq, bne_iff_ne, not_or] at hseq
              unfold claimRejectedFee
              split
              · rfl
              · split
                · rfl
                · rename_i hdom
                  dsimp only at hdom
                  rw [upsertAccount_lookup_self] at hdom
                  injection hdom with hacc
                  subst hacc
                  dsimp only
                  have hne : (req.sequence != (acc.sequence + 1) + 1) = true :=
                    bne_iff_ne.mpr (by omega)
                  simp [hne]

/-- A rejected-transaction fee claim never modifies any account other than `req.payer`. -/
theorem fee_claim_preserves_other_accounts (l : Ledger) (req : FeeClaimRequest) (other : String)
    (hne : other ≠ req.payer) :
    lookupAccount (claimRejectedFee l req).1.accounts other = lookupAccount l.accounts other := by
  unfold claimRejectedFee
  split
  · rfl
  · split
    · rfl
    · cases hlook : lookupAccount l.accounts req.payer with
      | none => rfl
      | some acc =>
        dsimp only
        split
        · rfl
        · split
          · rfl
          · split
            · rfl
            · exact upsertAccount_lookup_other l.accounts req.payer other _ hne

end ExecutionLedger
