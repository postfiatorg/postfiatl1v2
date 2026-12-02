/-
  Hand-written model of transparent native PFT transfer execution from
  `crates/execution/src/entrypoints.rs` (`execute_transfer_checked`).

  Models amount/fee/reserve/sequence/key-binding/overflow checks for both
  distinct-account transfers (existing or newly created recipient) and
  self-transfers, proving supply conservation, sequence monotonicity,
  replay rejection, bound-key immutability, reserve preservation, and
  third-party isolation.
-/

import ExecutionLedger.Ledger

namespace ExecutionLedger

/-- Native PFT transfer request (after envelope domain and ML-DSA-65 signature verification). -/
structure TransferTx where
  fromAddr : String
  toAddr : String
  amount : Nat
  fee : Nat
  /-- Caller-computed weight-based base minimum fee (`minimum_transfer_fee` before creation fee). -/
  baseMinFee : Nat
  sequence : Nat
  pubKey : String
  deriving DecidableEq, Repr

/-- Whether `pubKey` matches an account's bound key (or the account has no bound key yet). -/
def keyMatches (boundKey : Option String) (pubKey : String) : Bool :=
  match boundKey with
  | none => true
  | some bound => bound == pubKey

/-- Minimum fee required for `tx` against `l`, including account-creation fee for new recipients. -/
def requiredTransferFee (l : Ledger) (tx : TransferTx) : Nat :=
  let base := max minTransferFee tx.baseMinFee
  match lookupAccount l.accounts tx.toAddr with
  | some _ => base
  | none => base + accountCreationFee

/-- Execute a transparent native PFT transfer, returning `none` on any rejection. -/
def executeTransfer (l : Ledger) (tx : TransferTx) : Option Ledger :=
  if tx.amount == 0 then
    none
  else if tx.fee < requiredTransferFee l tx then
    none
  else
    match lookupAccount l.accounts tx.fromAddr with
    | none => none
    | some sender =>
      let expectedSeq := sender.sequence + 1
      let totalDebit := tx.amount + tx.fee
      if !keyMatches sender.boundKey tx.pubKey then
        none
      else if expectedSeq > maxU64 || tx.sequence != expectedSeq then
        none
      else if totalDebit > maxU64 || sender.balance < totalDebit then
        none
      else
        let senderAfterDebit := sender.balance - totalDebit
        if tx.fromAddr == tx.toAddr then
          let senderFinal := senderAfterDebit + tx.amount
          if senderFinal > maxU64 || senderFinal < requiredAccountReserve tx.fromAddr then
            none
          else
            let nextSender : Account := {
              balance := senderFinal
              sequence := expectedSeq
              boundKey := some tx.pubKey
            }
            some {
              accounts := upsertAccount l.accounts tx.fromAddr nextSender
              burnedFees := l.burnedFees + tx.fee
            }
        else
          let existingRecip := lookupAccount l.accounts tx.toAddr
          let recipBase := match existingRecip with
            | some r => r.balance
            | none => 0
          let recipAfter := recipBase + tx.amount
          if recipAfter > maxU64 || senderAfterDebit < requiredAccountReserve tx.fromAddr ||
             recipAfter < requiredAccountReserve tx.toAddr then
            none
          else
            let nextSender : Account := {
              balance := senderAfterDebit
              sequence := expectedSeq
              boundKey := some tx.pubKey
            }
            let nextRecip : Account := match existingRecip with
              | some r => { r with balance := recipAfter }
              | none => { balance := recipAfter, sequence := 0, boundKey := none }
            let accs1 := upsertAccount l.accounts tx.fromAddr nextSender
            let accs2 := upsertAccount accs1 tx.toAddr nextRecip
            some {
              accounts := accs2
              burnedFees := l.burnedFees + tx.fee
            }

theorem transfer_rejects_zero_amount (l : Ledger) (tx : TransferTx) (h : tx.amount = 0) :
    executeTransfer l tx = none := by
  simp [executeTransfer, h]

theorem transfer_rejects_low_fee (l : Ledger) (tx : TransferTx)
    (h : tx.fee < requiredTransferFee l tx) :
    executeTransfer l tx = none := by
  unfold executeTransfer
  by_cases h0 : tx.amount == 0
  · simp [h0]
  · simp [h0, h]

theorem transfer_rejects_bad_sequence (l : Ledger) (tx : TransferTx) (sender : Account)
    (hsend : lookupAccount l.accounts tx.fromAddr = some sender)
    (hseq : tx.sequence ≠ sender.sequence + 1) :
    executeTransfer l tx = none := by
  unfold executeTransfer
  split
  · rfl
  · split
    · rfl
    · rw [hsend]
      dsimp only
      split
      · rfl
      · have hne : (tx.sequence != sender.sequence + 1) = true := bne_iff_ne.mpr hseq
        simp [hne]

theorem transfer_rejects_key_mismatch (l : Ledger) (tx : TransferTx) (sender : Account) (bound : String)
    (hsend : lookupAccount l.accounts tx.fromAddr = some sender)
    (hbound : sender.boundKey = some bound)
    (hne : bound ≠ tx.pubKey) :
    executeTransfer l tx = none := by
  unfold executeTransfer
  split
  · rfl
  · split
    · rfl
    · rw [hsend]
      dsimp only
      have hbeq : (bound == tx.pubKey) = false := beq_false_of_ne hne
      simp [keyMatches, hbound, hbeq]

theorem transfer_rejects_insufficient_funds (l : Ledger) (tx : TransferTx) (sender : Account)
    (hsend : lookupAccount l.accounts tx.fromAddr = some sender)
    (hinsuff : sender.balance < tx.amount + tx.fee) :
    executeTransfer l tx = none := by
  unfold executeTransfer
  split
  · rfl
  · split
    · rfl
    · rw [hsend]
      dsimp only
      split
      · rfl
      · split
        · rfl
        · simp [hinsuff]

/-- Structural decomposition of any accepted `executeTransfer`. -/
private theorem executeTransfer_some_cases (l l' : Ledger) (tx : TransferTx)
    (h : executeTransfer l tx = some l') :
    ∃ sender,
      lookupAccount l.accounts tx.fromAddr = some sender ∧
      tx.amount > 0 ∧
      tx.fee ≥ requiredTransferFee l tx ∧
      (∀ bound, sender.boundKey = some bound → bound = tx.pubKey) ∧
      tx.sequence = sender.sequence + 1 ∧
      sender.sequence + 1 ≤ maxU64 ∧
      tx.amount + tx.fee ≤ maxU64 ∧
      tx.amount + tx.fee ≤ sender.balance ∧
      ((tx.fromAddr = tx.toAddr ∧
        (sender.balance - (tx.amount + tx.fee)) + tx.amount ≤ maxU64 ∧
        (sender.balance - (tx.amount + tx.fee)) + tx.amount ≥ requiredAccountReserve tx.fromAddr ∧
        l' = {
          accounts := upsertAccount l.accounts tx.fromAddr {
            balance := (sender.balance - (tx.amount + tx.fee)) + tx.amount
            sequence := sender.sequence + 1
            boundKey := some tx.pubKey
          }
          burnedFees := l.burnedFees + tx.fee
        }) ∨
       (tx.fromAddr ≠ tx.toAddr ∧
        sender.balance - (tx.amount + tx.fee) ≥ requiredAccountReserve tx.fromAddr ∧
        (match lookupAccount l.accounts tx.toAddr with
         | some r =>
           r.balance + tx.amount ≤ maxU64 ∧
           r.balance + tx.amount ≥ requiredAccountReserve tx.toAddr ∧
           l' = {
             accounts := upsertAccount
               (upsertAccount l.accounts tx.fromAddr {
                 balance := sender.balance - (tx.amount + tx.fee)
                 sequence := sender.sequence + 1
                 boundKey := some tx.pubKey
               })
               tx.toAddr { r with balance := r.balance + tx.amount }
             burnedFees := l.burnedFees + tx.fee
           }
         | none =>
           tx.amount ≤ maxU64 ∧
           tx.amount ≥ requiredAccountReserve tx.toAddr ∧
           l' = {
             accounts := upsertAccount
               (upsertAccount l.accounts tx.fromAddr {
                 balance := sender.balance - (tx.amount + tx.fee)
                 sequence := sender.sequence + 1
                 boundKey := some tx.pubKey
               })
               tx.toAddr { balance := tx.amount, sequence := 0, boundKey := none }
             burnedFees := l.burnedFees + tx.fee
           }))) := by
  unfold executeTransfer at h
  split at h
  · contradiction
  · rename_i hzero
    split at h
    · contradiction
    · rename_i hfee
      cases hsend : lookupAccount l.accounts tx.fromAddr with
      | none => rw [hsend] at h; contradiction
      | some sender =>
        rw [hsend] at h
        dsimp only at h
        split at h
        · contradiction
        · rename_i hkey
          split at h
          · contradiction
          · rename_i hseq
            split at h
            · contradiction
            · rename_i hbal
              have hkey_prop : ∀ bound, sender.boundKey = some bound → bound = tx.pubKey := by
                intro bound hb
                simp only [keyMatches, hb] at hkey
                cases hbe : (bound == tx.pubKey) with
                | true => exact beq_iff_eq.mp hbe
                | false => simp [hbe] at hkey
              have hamt_pos : tx.amount > 0 := by
                simp only [beq_iff_eq] at hzero
                omega
              have hfee_ge : tx.fee ≥ requiredTransferFee l tx := by omega
              simp only [Bool.or_eq_true, decide_eq_true_eq, bne_iff_ne, not_or] at hseq hbal
              have hseq_max : sender.sequence + 1 ≤ maxU64 := by omega
              have hseq_eq : tx.sequence = sender.sequence + 1 := by omega
              have hdeb_max : tx.amount + tx.fee ≤ maxU64 := by omega
              have hdeb_le : tx.amount + tx.fee ≤ sender.balance := by omega
              refine ⟨sender, rfl, hamt_pos, hfee_ge, hkey_prop, hseq_eq, hseq_max, hdeb_max, hdeb_le, ?_⟩
              split at h
              · rename_i hself
                have hself_eq : tx.fromAddr = tx.toAddr := beq_iff_eq.mp hself
                split at h
                · contradiction
                · rename_i hsf
                  simp only [Bool.or_eq_true, decide_eq_true_eq, not_or] at hsf
                  injection h with hl'
                  exact Or.inl ⟨hself_eq, by omega, by omega, hl'.symm⟩
              · rename_i hnotself
                have hne : tx.fromAddr ≠ tx.toAddr := by
                  intro heq
                  exact hnotself (beq_iff_eq.mpr heq)
                cases hrec : lookupAccount l.accounts tx.toAddr with
                | none =>
                  rw [hrec] at h
                  dsimp only at h
                  split at h
                  · contradiction
                  · rename_i hrc
                    simp only [Bool.or_eq_true, decide_eq_true_eq, not_or] at hrc
                    injection h with hl'
                    refine Or.inr ⟨hne, by omega, ?_⟩
                    simp only [Nat.zero_add] at hl'
                    exact ⟨by omega, by omega, hl'.symm⟩
                | some r =>
                  rw [hrec] at h
                  dsimp only at h
                  split at h
                  · contradiction
                  · rename_i hrc
                    simp only [Bool.or_eq_true, decide_eq_true_eq, not_or] at hrc
                    injection h with hl'
                    refine Or.inr ⟨hne, by omega, ?_⟩
                    exact ⟨by omega, by omega, hl'.symm⟩

theorem transfer_preserves_nodup (l l' : Ledger) (tx : TransferTx)
    (hwf : l.WellFormed)
    (h : executeTransfer l tx = some l') :
    l'.WellFormed := by
  rcases executeTransfer_some_cases l l' tx h with
    ⟨_, _, _, _, _, _, _, _, _, hcase⟩
  rcases hcase with ⟨_, _, _, hl'⟩ | ⟨_, _, hmatch⟩
  · subst hl'
    exact upsertAccount_preserves_nodup l.accounts tx.fromAddr _ hwf
  · cases hrec : lookupAccount l.accounts tx.toAddr with
    | none =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, _, hl'⟩
      subst hl'
      exact upsertAccount_preserves_nodup _ tx.toAddr _
        (upsertAccount_preserves_nodup l.accounts tx.fromAddr _ hwf)
    | some r =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, _, hl'⟩
      subst hl'
      exact upsertAccount_preserves_nodup _ tx.toAddr _
        (upsertAccount_preserves_nodup l.accounts tx.fromAddr _ hwf)

/-- Main safety theorem: every accepted transfer conserves total native supply
    (`totalBalance + burnedFees`) across both distinct-account transfers (new or
    existing recipient) and self-transfers. -/
theorem transfer_conserves_supply (l l' : Ledger) (tx : TransferTx)
    (hwf : l.WellFormed)
    (h : executeTransfer l tx = some l') :
    totalSupply l' = totalSupply l := by
  unfold totalSupply
  rcases executeTransfer_some_cases l l' tx h with
    ⟨sender, hsend, _, _, _, _, _, _, hdeb_le, hcase⟩
  rcases hcase with ⟨_, _, _, hl'⟩ | ⟨hne, _, hmatch⟩
  · subst hl'
    dsimp only
    have h1 := totalBalance_upsert_existing l.accounts tx.fromAddr sender
      { balance := (sender.balance - (tx.amount + tx.fee)) + tx.amount
        sequence := sender.sequence + 1
        boundKey := some tx.pubKey } hwf hsend
    dsimp only at h1
    omega
  · let nextSender : Account := {
      balance := sender.balance - (tx.amount + tx.fee)
      sequence := sender.sequence + 1
      boundKey := some tx.pubKey
    }
    have h1 := totalBalance_upsert_existing l.accounts tx.fromAddr sender nextSender hwf hsend
    dsimp only [nextSender] at h1
    have hnd1 : AccountsNodup (upsertAccount l.accounts tx.fromAddr nextSender) :=
      upsertAccount_preserves_nodup l.accounts tx.fromAddr nextSender hwf
    cases hrec : lookupAccount l.accounts tx.toAddr with
    | none =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, _, hl'⟩
      subst hl'
      dsimp only
      have hlook2 : lookupAccount (upsertAccount l.accounts tx.fromAddr nextSender) tx.toAddr = none := by
        rw [upsertAccount_lookup_other l.accounts tx.fromAddr tx.toAddr nextSender (Ne.symm hne), hrec]
      have h2 := totalBalance_upsert_new (upsertAccount l.accounts tx.fromAddr nextSender)
        tx.toAddr { balance := tx.amount, sequence := 0, boundKey := none } hlook2
      dsimp only [nextSender] at h2
      omega
    | some r =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, _, hl'⟩
      subst hl'
      dsimp only
      have hlook2 : lookupAccount (upsertAccount l.accounts tx.fromAddr nextSender) tx.toAddr = some r := by
        rw [upsertAccount_lookup_other l.accounts tx.fromAddr tx.toAddr nextSender (Ne.symm hne), hrec]
      have h2 := totalBalance_upsert_existing (upsertAccount l.accounts tx.fromAddr nextSender)
        tx.toAddr r { r with balance := r.balance + tx.amount } hnd1 hlook2
      dsimp only [nextSender] at h2
      omega

/-- Every accepted transfer strictly increments the sender's sequence by 1, binds
    `tx.pubKey`, and leaves the sender at or above its required reserve. -/
theorem transfer_updates_sender (l l' : Ledger) (tx : TransferTx)
    (h : executeTransfer l tx = some l') :
    ∃ prev next,
      lookupAccount l.accounts tx.fromAddr = some prev ∧
      lookupAccount l'.accounts tx.fromAddr = some next ∧
      next.sequence = prev.sequence + 1 ∧
      next.boundKey = some tx.pubKey ∧
      (∀ bound, prev.boundKey = some bound → next.boundKey = some bound) ∧
      next.balance ≥ requiredAccountReserve tx.fromAddr := by
  rcases executeTransfer_some_cases l l' tx h with
    ⟨sender, hsend, _, _, hkey_prop, _, _, _, _, hcase⟩
  rcases hcase with ⟨_, _, hres, hl'⟩ | ⟨hne, hres, hmatch⟩
  · subst hl'
    refine ⟨sender, _, hsend, upsertAccount_lookup_self _ _ _, rfl, rfl, ?_, hres⟩
    intro bound hb
    rw [hkey_prop bound hb]
  · let nextSender : Account := {
      balance := sender.balance - (tx.amount + tx.fee)
      sequence := sender.sequence + 1
      boundKey := some tx.pubKey
    }
    cases hrec : lookupAccount l.accounts tx.toAddr with
    | none =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, _, hl'⟩
      subst hl'
      have hlook : lookupAccount
          (upsertAccount (upsertAccount l.accounts tx.fromAddr nextSender) tx.toAddr
            { balance := tx.amount, sequence := 0, boundKey := none }) tx.fromAddr =
          some nextSender := by
        rw [upsertAccount_lookup_other _ tx.toAddr tx.fromAddr _ hne]
        exact upsertAccount_lookup_self _ _ _
      refine ⟨sender, nextSender, hsend, hlook, rfl, rfl, ?_, hres⟩
      intro bound hb
      rw [hkey_prop bound hb]
    | some r =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, _, hl'⟩
      subst hl'
      have hlook : lookupAccount
          (upsertAccount (upsertAccount l.accounts tx.fromAddr nextSender) tx.toAddr
            { r with balance := r.balance + tx.amount }) tx.fromAddr =
          some nextSender := by
        rw [upsertAccount_lookup_other _ tx.toAddr tx.fromAddr _ hne]
        exact upsertAccount_lookup_self _ _ _
      refine ⟨sender, nextSender, hsend, hlook, rfl, rfl, ?_, hres⟩
      intro bound hb
      rw [hkey_prop bound hb]

/-- Every accepted transfer leaves the recipient at or above its required reserve. -/
theorem transfer_preserves_recipient_reserve (l l' : Ledger) (tx : TransferTx)
    (h : executeTransfer l tx = some l') :
    ∃ recip,
      lookupAccount l'.accounts tx.toAddr = some recip ∧
      recip.balance ≥ requiredAccountReserve tx.toAddr := by
  rcases executeTransfer_some_cases l l' tx h with
    ⟨sender, _, _, _, _, _, _, _, _, hcase⟩
  rcases hcase with ⟨hself, _, hres, hl'⟩ | ⟨_, _, hmatch⟩
  · subst hl'
    rw [← hself]
    exact ⟨_, upsertAccount_lookup_self _ _ _, hres⟩
  · cases hrec : lookupAccount l.accounts tx.toAddr with
    | none =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, hres, hl'⟩
      subst hl'
      exact ⟨_, upsertAccount_lookup_self _ _ _, hres⟩
    | some r =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, hres, hl'⟩
      subst hl'
      exact ⟨_, upsertAccount_lookup_self _ _ _, hres⟩

/-- Replaying an accepted transfer against the resulting ledger always fails. -/
theorem transfer_rejects_replay (l l' : Ledger) (tx : TransferTx)
    (h : executeTransfer l tx = some l') :
    executeTransfer l' tx = none := by
  rcases executeTransfer_some_cases l l' tx h with
    ⟨sender, hsend, _, _, _, hseq_eq, _, _, _, _⟩
  rcases transfer_updates_sender l l' tx h with
    ⟨prev, next, hsend2, hnext, hnext_seq, _, _, _⟩
  rw [hsend] at hsend2
  injection hsend2 with hprev
  subst hprev
  exact transfer_rejects_bad_sequence l' tx next hnext (by omega)

/-- Any account other than sender and recipient is completely untouched by a transfer. -/
theorem transfer_preserves_third_party (l l' : Ledger) (tx : TransferTx) (other : String)
    (h : executeTransfer l tx = some l')
    (hneFrom : other ≠ tx.fromAddr)
    (hneTo : other ≠ tx.toAddr) :
    lookupAccount l'.accounts other = lookupAccount l.accounts other := by
  rcases executeTransfer_some_cases l l' tx h with
    ⟨_, _, _, _, _, _, _, _, _, hcase⟩
  rcases hcase with ⟨_, _, _, hl'⟩ | ⟨_, _, hmatch⟩
  · subst hl'
    exact upsertAccount_lookup_other _ tx.fromAddr other _ hneFrom
  · cases hrec : lookupAccount l.accounts tx.toAddr with
    | none =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, _, hl'⟩
      subst hl'
      dsimp only
      rw [upsertAccount_lookup_other _ tx.toAddr other _ hneTo]
      exact upsertAccount_lookup_other _ tx.fromAddr other _ hneFrom
    | some r =>
      rw [hrec] at hmatch
      rcases hmatch with ⟨_, _, hl'⟩
      subst hl'
      dsimp only
      rw [upsertAccount_lookup_other _ tx.toAddr other _ hneTo]
      exact upsertAccount_lookup_other _ tx.fromAddr other _ hneFrom

end ExecutionLedger
