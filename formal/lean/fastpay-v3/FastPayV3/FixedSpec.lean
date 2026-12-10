import FastPayV3.StateMachine

namespace FastPayV3

/-! ### Outcome lemmas for the fixed (recovery v2) reveal and decision

Every successful call of the two fixed recovery functions falls into a small number of
shapes. The conservation, safety and attestation theorems use these lemmas instead of
unfolding the functions again. -/

theorem mem_of_mem_dedupBy {α β : Type} [DecidableEq β] (key : α → β) :
    ∀ {l : List α} {x : α}, x ∈ dedupBy key l → x ∈ l
  | [], x, h => by simp [dedupBy] at h
  | a :: rest, x, h => by
    simp only [dedupBy] at h
    split at h
    · exact List.mem_cons_of_mem a (mem_of_mem_dedupBy key h)
    · cases h with
      | head => exact List.mem_cons_self
      | tail _ h' => exact List.mem_cons_of_mem a (mem_of_mem_dedupBy key h')

theorem eq_nil_of_dedupBy_eq_nil {α β : Type} [DecidableEq β] (key : α → β) :
    ∀ {l : List α}, dedupBy key l = [] → l = []
  | [], _ => rfl
  | a :: rest, h => by
    simp only [dedupBy] at h
    split at h
    · next hany =>
      rw [h] at hany
      simp at hany
    · cases h

/-- A fixed reveal changes nothing but the reveal table. -/
theorem recordRecoveryRevealFixed_frame
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {ch : Nat} {rev : RecoveryRevealV1}
    (h : recordRecoveryRevealFixed s cert ctx ch = .ok (s', rev)) :
    s'.accounts = s.accounts ∧ s'.ownedObjects = s.ownedObjects ∧
    s'.fences = s.fences ∧ s'.burnedFees = s.burnedFees := by
  unfold recordRecoveryRevealFixed at h
  dsimp only at h
  split at h
  · cases h
  · split at h
    · cases h
    · cases hunf : ensureInputsUnfenced s cert.order.inputs with
      | error e => simp [hunf, bind, Except.bind] at h
      | ok u =>
        simp only [hunf, bind, Except.bind] at h
        split at h
        · cases h
        · cases hver : verifyCertificateV3 cert ctx cert.order.recovery.expiresAtHeight with
          | error e => simp [hver] at h
          | ok k =>
            simp only [hver] at h
            split at h
            · cases h; exact ⟨rfl, rfl, rfl, rfl⟩
            · cases h; exact ⟨rfl, rfl, rfl, rfl⟩

/-- Every successful fixed decision is an owner-bound replay of an existing fence, the
    confirmation of a revealed certificate for the request's lock, or an attested
    cancellation of exactly the request's order. -/
theorem executeRecoveryDecisionFixed_cases
    {s s' : LedgerState} {req : RecoveryDecisionRequestV1} {ctx : VerificationContext}
    {ch : Nat} {fence : VersionFenceV1}
    (h : executeRecoveryDecisionFixed s req ctx ch = .ok (s', fence)) :
    (s' = s ∧ fence ∈ s.fences) ∨
    (∃ reveal, reveal ∈ s.reveals ∧ reveal.lockId = req.signedOrder.order.lockId ∧
      (applyOwnedTransferCertV3At s reveal.certificate ctx
          reveal.certificate.order.recovery.expiresAtHeight ch .orderedRecovery = .ok (s', fence) ∨
       applyOwnedUnwrapCertV3At s reveal.certificate ctx
          reveal.certificate.order.recovery.expiresAtHeight ch .orderedRecovery = .ok (s', fence))) ∨
    (ensureInputsUnfenced s req.signedOrder.order.inputs = .ok () ∧
     (∀ r ∈ s.reveals, r.lockId ≠ req.signedOrder.order.lockId) ∧
     anyRevealOverlapsInputs s req.signedOrder.order.inputs = false ∧
     verifyCancelAttestations ctx req.signedOrder.order req.cancelAttestations = .ok () ∧
     fence = makeCancelledFence req.signedOrder.order ch ∧
     s' = { s with
              ownedObjects := advanceObjectVersions s.ownedObjects req.signedOrder.order.inputs,
              fences := s.fences ++ [makeCancelledFence req.signedOrder.order ch] }) := by
  unfold executeRecoveryDecisionFixed at h
  dsimp only at h
  split at h
  · cases h
  · split at h
    · cases h
    · cases hval : validateFastPayV3Recovery req.signedOrder.order ctx
          req.signedOrder.order.recovery.expiresAtHeight with
      | error e => simp [hval, bind, Except.bind] at h
      | ok u =>
        simp only [hval, bind, Except.bind] at h
        split at h
        · cases h
        · cases hfind : s.fences.find? (fun f => f.lockId == req.signedOrder.order.lockId &&
              f.inputs == req.signedOrder.order.inputs) with
          | some existing =>
            simp only [hfind] at h
            split at h
            · cases h
              exact Or.inl ⟨rfl, List.mem_of_find?_eq_some hfind⟩
            · cases h
          | none =>
            simp only [hfind] at h
            cases hunf : ensureInputsUnfenced s req.signedOrder.order.inputs with
            | error e => simp [hunf] at h
            | ok u1 =>
              simp only [hunf] at h
              cases hfc : ensureFenceCapacity s ctx with
              | error e => simp [hfc] at h
              | ok u2 =>
                simp only [hfc] at h
                split at h
                · cases h
                · cases hrev : dedupBy (·.orderDigest)
                      (s.reveals.filter (fun r => r.lockId == req.signedOrder.order.lockId)) with
                  | nil =>
                    simp only [hrev] at h
                    have hfilt := eq_nil_of_dedupBy_eq_nil _ hrev
                    have hnone : ∀ r ∈ s.reveals, r.lockId ≠ req.signedOrder.order.lockId := by
                      intro r hr heq
                      have : r ∈ s.reveals.filter (fun r => r.lockId == req.signedOrder.order.lockId) :=
                        List.mem_filter.mpr ⟨hr, by simp [heq]⟩
                      rw [hfilt] at this
                      cases this
                    split at h
                    · cases h
                    · next hover =>
                      cases hadm : validateOrderV3Admission s req.signedOrder ctx
                          req.signedOrder.order.recovery.expiresAtHeight with
                      | error e => simp [hadm] at h
                      | ok u3 =>
                        simp only [hadm] at h
                        cases hatt : verifyCancelAttestations ctx req.signedOrder.order
                            req.cancelAttestations with
                        | error e => simp [hatt] at h
                        | ok u4 =>
                          simp only [hatt] at h
                          cases h
                          have hover' : anyRevealOverlapsInputs s req.signedOrder.order.inputs = false := by
                            simpa using hover
                          exact Or.inr (Or.inr ⟨rfl, hnone, hover', rfl, rfl, rfl⟩)
                  | cons reveal rest =>
                    cases rest with
                    | cons r2 rs => simp [hrev] at h
                    | nil =>
                      simp only [hrev] at h
                      have hmem : reveal ∈ s.reveals.filter
                          (fun r => r.lockId == req.signedOrder.order.lockId) :=
                        mem_of_mem_dedupBy _ (by rw [hrev]; exact List.mem_cons_self)
                      have ⟨hin, hlock⟩ := List.mem_filter.mp hmem
                      have hlock' : reveal.lockId = req.signedOrder.order.lockId := by
                        simpa using hlock
                      split at h
                      · cases h
                      · split at h
                        · cases h
                        · cases hpay : reveal.certificate.order.core.payload with
                          | transfer _ _ _ _ =>
                            simp only [hpay] at h
                            exact Or.inr (Or.inl ⟨reveal, hin, hlock', Or.inl h⟩)
                          | unwrap _ _ _ _ _ _ =>
                            simp only [hpay] at h
                            exact Or.inr (Or.inl ⟨reveal, hin, hlock', Or.inr h⟩)

end FastPayV3
