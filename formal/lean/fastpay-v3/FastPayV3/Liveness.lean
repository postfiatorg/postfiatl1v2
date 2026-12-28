import FastPayV3.StateMachine
import FastPayV3.Safety
import FastPayV3.Bugs

namespace FastPayV3

/-! ### Multi-Subset Reveal Idempotency & Batch Reveal -/

/-- Execute a sequence of `(certificate, height)` recovery reveals in the Fixed protocol. -/
def revealBatchFixed (ctx : VerificationContext) (s : LedgerState)
    : List (FastPayCertificateV3 × Nat) → Except OwnedTransferError LedgerState
  | [] => .ok s
  | (cert, h) :: rest => do
    let (s', _) ← recordRecoveryRevealFixed s cert ctx h
    revealBatchFixed ctx s' rest

/-- **Fixed Multi-Subset Reveal Idempotency (model):**
    Once a reveal for `(order.lockId, orderDigest order)` is recorded in `s.reveals`,
    revealing any other valid certificate `cert` for the same `order` — whichever quorum
    vote subset `cert.votes` uses, and even if `s.reveals.length ≥ ctx.maxRecoveryReveals` —
    returns `.ok (s, existing)` without changing state. -/
theorem fixed_reveal_idempotent_multisubset
    {s : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {h k : Nat} {existing : RecoveryRevealV1}
    (hh_gt : h > cert.order.recovery.expiresAtHeight)
    (hh_lt : h < cert.order.recovery.recoveryClosesAtHeight)
    (hunf : ensureInputsUnfenced s cert.order.inputs = .ok ())
    (hver : verifyCertificateV3 cert ctx cert.order.recovery.expiresAtHeight = .ok k)
    (hfind : s.reveals.find? (fun e => e.lockId == cert.order.lockId &&
      e.orderDigest == orderDigest cert.order) = some existing) :
    recordRecoveryRevealFixed s cert ctx h = .ok (s, existing) := by
  unfold recordRecoveryRevealFixed
  dsimp only
  have hle : ¬ (h ≤ cert.order.recovery.expiresAtHeight) := by omega
  have hge : ¬ (h ≥ cert.order.recovery.recoveryClosesAtHeight) := by omega
  simp [hle, hge, hunf, hver, hfind, bind, Except.bind]

/-- Helper: folding `revealBatchFixed` over arbitrarily many valid certificates for an already-revealed
    order leaves the state completely unchanged! -/
theorem revealBatchFixed_idempotent_tail
    {ctx : VerificationContext} {s : LedgerState} {order : FastPayOrderV3}
    {existing : RecoveryRevealV1} {batch : List (FastPayCertificateV3 × Nat)}
    (hunf : ensureInputsUnfenced s order.inputs = .ok ())
    (hfind : s.reveals.find? (fun e => e.lockId == order.lockId &&
      e.orderDigest == orderDigest order) = some existing)
    (hbatch : ∀ item ∈ batch,
      item.1.order = order ∧
      item.2 > order.recovery.expiresAtHeight ∧
      item.2 < order.recovery.recoveryClosesAtHeight ∧
      ∃ k, verifyCertificateV3 item.1 ctx order.recovery.expiresAtHeight = .ok k) :
    revealBatchFixed ctx s batch = .ok s := by
  induction batch with
  | nil => rfl
  | cons item rest ih =>
    rcases item with ⟨cert, h⟩
    have ⟨hord, hgt, hlt, k, hver⟩ := hbatch (cert, h) (List.Mem.head _)
    have hstep : recordRecoveryRevealFixed s cert ctx h = .ok (s, existing) := by
      apply fixed_reveal_idempotent_multisubset
      · rw [hord]; exact hgt
      · rw [hord]; exact hlt
      · rw [hord]; exact hunf
      · rw [hord]; exact hver
      · rw [hord]; exact hfind
    unfold revealBatchFixed
    simp only [hstep, bind, Except.bind]
    exact ih (fun x hx => hbatch x (List.Mem.tail _ hx))

/-- **Multi-Subset Reveal Batch Invariant:**
    Starting from `s0` with unfenced inputs, reveal capacity, and no prior reveal for `order.lockId`,
    revealing ANY non-empty list `(firstCert, h0) :: rest` of valid certificates for the same `order`
    (with ANY arbitrary quorum vote subsets!) succeeds and inserts **EXACTLY ONE** reveal entry
    for `order.lockId` (preserving accounts, owned objects, fences, and burned fees). -/
theorem fixed_reveal_batch_multisubset_invariant
    {ctx : VerificationContext} {s0 : LedgerState} {order : FastPayOrderV3}
    {firstCert : FastPayCertificateV3} {h0 k0 : Nat}
    {rest : List (FastPayCertificateV3 × Nat)}
    (hord0 : firstCert.order = order)
    (h0_gt : h0 > order.recovery.expiresAtHeight)
    (h0_lt : h0 < order.recovery.recoveryClosesAtHeight)
    (hver0 : verifyCertificateV3 firstCert ctx order.recovery.expiresAtHeight = .ok k0)
    (hunf : ensureInputsUnfenced s0 order.inputs = .ok ())
    (hcap : s0.reveals.length < ctx.maxRecoveryReveals)
    (hnoPrior : ∀ r ∈ s0.reveals, r.lockId ≠ order.lockId)
    (hrest : ∀ item ∈ rest,
      item.1.order = order ∧
      item.2 > order.recovery.expiresAtHeight ∧
      item.2 < order.recovery.recoveryClosesAtHeight ∧
      ∃ k, verifyCertificateV3 item.1 ctx order.recovery.expiresAtHeight = .ok k) :
    let rev0 : RecoveryRevealV1 :=
      { lockId            := order.lockId
        orderDigest       := orderDigest order
        certificateDigest := certificateDigest firstCert
        revealedAtHeight  := h0
        certificate       := firstCert }
    let s1 : LedgerState := { s0 with reveals := s0.reveals ++ [rev0] }
    revealBatchFixed ctx s0 ((firstCert, h0) :: rest) = .ok s1 ∧
    s1.reveals.filter (fun r => r.lockId == order.lockId) = [rev0] := by
  intro rev0 s1
  subst hord0
  have hfind0 : s0.reveals.find? (fun e => e.lockId == firstCert.order.lockId &&
      e.orderDigest == orderDigest firstCert.order) = none := by
    rw [List.find?_eq_none]
    intro r hr
    simp [hnoPrior r hr]
  have hfirst : recordRecoveryRevealFixed s0 firstCert ctx h0 = .ok (s1, rev0) := by
    unfold recordRecoveryRevealFixed
    dsimp only
    have hle : ¬ (h0 ≤ firstCert.order.recovery.expiresAtHeight) := by omega
    have hge : ¬ (h0 ≥ firstCert.order.recovery.recoveryClosesAtHeight) := by omega
    have hcap' : ¬ (s0.reveals.length ≥ ctx.maxRecoveryReveals) := by omega
    simp [hle, hge, hunf, hver0, hfind0, hcap', s1, rev0, bind, Except.bind]
  have hfind1 : s1.reveals.find? (fun e => e.lockId == firstCert.order.lockId &&
      e.orderDigest == orderDigest firstCert.order) = some rev0 := by
    have : ∀ (xs : List RecoveryRevealV1),
        (∀ r ∈ xs, r.lockId ≠ firstCert.order.lockId) →
        (xs ++ [rev0]).find? (fun e => e.lockId == firstCert.order.lockId &&
          e.orderDigest == orderDigest firstCert.order) = some rev0 := by
      intro xs hxs
      induction xs with
      | nil => simp [rev0]
      | cons x xs' ih =>
        have hne : x.lockId ≠ firstCert.order.lockId := hxs x (List.Mem.head _)
        have hbeq : (x.lockId == firstCert.order.lockId &&
            x.orderDigest == orderDigest firstCert.order) = false := by simp [hne]
        simp only [List.cons_append, List.find?_cons, hbeq]
        exact ih (fun r hr => hxs r (List.Mem.tail _ hr))
    exact this s0.reveals hnoPrior
  have htail := revealBatchFixed_idempotent_tail
    (s := s1) (order := firstCert.order) (existing := rev0) hunf hfind1 hrest
  have hfilt0 : s0.reveals.filter (fun r => r.lockId == firstCert.order.lockId) = [] := by
    rw [List.filter_eq_nil_iff]
    intro r hr
    simp [hnoPrior r hr]
  constructor
  · unfold revealBatchFixed
    simp only [hfirst, bind, Except.bind]
    exact htail
  · simp [s1, List.filter_append, hfilt0, rev0]

private theorem mintVersion_with_reveals (s : LedgerState) (rs : List RecoveryRevealV1) :
    mintVersion { s with reveals := rs } = mintVersion s := by
  funext id
  rfl

private theorem applyOwnedTransfer_with_reveals
    {s0 s1 : LedgerState} {inputs : List OwnedObjectRef} {outputs : List OwnedOutputSpec}
    {fee nonce : Nat} {owner : OwnerId} {ctx : VerificationContext} {created : List OwnedObject}
    (newReveals : List RecoveryRevealV1)
    (happ : applyOwnedTransfer s0 inputs outputs fee nonce owner ctx = .ok (s1, created)) :
    applyOwnedTransfer { s0 with reveals := newReveals } inputs outputs fee nonce owner ctx =
      .ok ({ s1 with reveals := newReveals }, created) := by
  unfold applyOwnedTransfer at happ ⊢
  split at happ
  · cases happ
  · next h1 =>
    split at happ
    · cases happ
    · next h2 =>
      cases hcap : ensureOwnedObjectCapacity s0.ownedObjects.length inputs.length outputs.length ctx.maxOwnedObjects with
      | error e => simp [hcap, bind, Except.bind] at happ
      | ok u =>
        simp only [hcap, bind, Except.bind] at happ
        cases hcons : consumeInputs s0.ownedObjects inputs owner none with
        | error e => simp [hcons] at happ
        | ok triple =>
          rcases triple with ⟨rem, inputValue, asset⟩
          simp only [hcons] at happ
          cases hbuild : buildOutputsAux (mintVersion s0) ctx (s0.ownedObjects.map (·.id)) owner nonce asset 0 [] outputs with
          | error e => simp [hbuild] at happ
          | ok created0 =>
            simp only [hbuild] at happ
            split at happ
            · cases happ
            · next hbal =>
              cases happ
              simp [mintVersion_with_reveals, h1, h2, hcap, hcons, hbuild, hbal, bind, Except.bind]

private theorem applyOwnedUnwrap_with_reveals
    {s0 s1 : LedgerState} {inputs : List OwnedObjectRef} {toAddr : AddrId}
    {amount asset fee nonce : Nat} {owner : OwnerId} {ctx : VerificationContext}
    {changeObj : Option OwnedObject}
    (newReveals : List RecoveryRevealV1)
    (happ : applyOwnedUnwrap s0 inputs toAddr amount asset fee nonce owner ctx = .ok (s1, changeObj)) :
    applyOwnedUnwrap { s0 with reveals := newReveals } inputs toAddr amount asset fee nonce owner ctx =
      .ok ({ s1 with reveals := newReveals }, changeObj) := by
  unfold applyOwnedUnwrap at happ ⊢
  split at happ
  · cases happ
  · next h1 =>
    split at happ
    · cases happ
    · next h2 =>
      split at happ
      · cases happ
      · next h3 =>
        cases hcons : consumeInputs s0.ownedObjects inputs owner (some asset) with
        | error e => simp [hcons, bind, Except.bind] at happ
        | ok triple =>
          rcases triple with ⟨rem, inputValue, asset0⟩
          simp only [hcons, bind, Except.bind] at happ
          split at happ
          · cases happ
          · next hge =>
            cases hcap : ensureOwnedObjectCapacity s0.ownedObjects.length inputs.length
                (if inputValue - (amount + fee) > 0 then 1 else 0) ctx.maxOwnedObjects with
            | error e => simp [hcap] at happ
            | ok u =>
              simp only [hcap] at happ
              split at happ
              · next hpos =>
                split at happ
                · cases happ
                · next hfresh =>
                  cases happ
                  simp only [hpos, ↓reduceIte] at hcap
                  simp [mintVersion_with_reveals, h1, h2, h3, hcons, hge, hcap, hpos, bind, Except.bind]
                  intro a ha hoid
                  apply hfresh
                  exact List.contains_iff_mem.mpr (List.mem_map.mpr ⟨a, ha, hoid⟩)
              · next hzero =>
                cases happ
                simp only [hzero, ↓reduceIte] at hcap
                simp [h1, h2, h3, hcons, hge, hcap, hzero, bind, Except.bind]

/-! ### Recovery Liveness Theorems (Confirmed & Cancelled Paths) -/

/-- **Recovery confirmation liveness (fixed model):**
    For ANY valid expired transfer or unwrap order `order` whose inputs remain unfenced and
    applicable, after revealing ANY non-empty sequence `(firstCert, h0) :: rest` of valid
    quorum certificates for `order` (regardless of how many distinct quorum vote subsets are
    revealed!), calling `executeRecoveryDecisionFixed` at ANY height
    `hDec ≥ order.recovery.recoveryClosesAtHeight` SUCCEEDS and emits a unique terminal
    `Confirmed` fence! -/
theorem fixed_recovery_confirm_liveness
    {ctx : VerificationContext} {s0 : LedgerState} {order : FastPayOrderV3}
    {firstCert : FastPayCertificateV3} {h0 k0 hDec : Nat}
    {rest : List (FastPayCertificateV3 × Nat)}
    (hord0 : firstCert.order = order)
    (hnonEmptyInputs : order.inputs ≠ [])
    (h0_gt : h0 > order.recovery.expiresAtHeight)
    (h0_lt : h0 < order.recovery.recoveryClosesAtHeight)
    (hDec_ge : hDec ≥ order.recovery.recoveryClosesAtHeight)
    (hDec_pos : hDec > 0)
    (hver0 : verifyCertificateV3 firstCert ctx order.recovery.expiresAtHeight = .ok k0)
    (hunf : ensureInputsUnfenced s0 order.inputs = .ok ())
    (hrevCap : s0.reveals.length < ctx.maxRecoveryReveals)
    (hfenceCap : s0.fences.length < ctx.maxVersionFences)
    (hnoFence : s0.fences.find? (fun f => f.lockId == order.lockId && f.inputs == order.inputs) = none)
    (hnoPrior : ∀ r ∈ s0.reveals, r.lockId ≠ order.lockId)
    (hrest : ∀ item ∈ rest,
      item.1.order = order ∧
      item.2 > order.recovery.expiresAtHeight ∧
      item.2 < order.recovery.recoveryClosesAtHeight ∧
      ∃ k, verifyCertificateV3 item.1 ctx order.recovery.expiresAtHeight = .ok k)
    (happlyable :
      match order.core.payload with
      | .transfer inputs outputs fee nonce =>
        ∃ s1 created, applyOwnedTransfer s0 inputs outputs fee nonce firstCert.ownerPubkey ctx = .ok (s1, created)
      | .unwrap inputs toAddr amount asset fee nonce =>
        ∃ s1 changeObj, applyOwnedUnwrap s0 inputs toAddr amount asset fee nonce firstCert.ownerPubkey ctx = .ok (s1, changeObj)) :
    ∃ sMid sFinal fence,
      revealBatchFixed ctx s0 ((firstCert, h0) :: rest) = .ok sMid ∧
      executeRecoveryDecisionFixed sMid
        { submittedAtHeight := hDec
          signedOrder := { order := order, ownerPubkey := firstCert.ownerPubkey, ownerSig := firstCert.ownerSig } }
        ctx hDec = .ok (sFinal, fence) ∧
      fence.decision = .confirmed (orderDigest order) (certificateDigest firstCert) ∧
      fence.origin = .orderedRecovery ∧
      fence.decidedAtHeight = hDec := by
  subst hord0
  have ⟨hbatch, hfilt⟩ := fixed_reveal_batch_multisubset_invariant
    rfl h0_gt h0_lt hver0 hunf hrevCap hnoPrior hrest
  let rev0 : RecoveryRevealV1 :=
    { lockId            := firstCert.order.lockId
      orderDigest       := orderDigest firstCert.order
      certificateDigest := certificateDigest firstCert
      revealedAtHeight  := h0
      certificate       := firstCert }
  let sMid : LedgerState := { s0 with reveals := s0.reveals ++ [rev0] }
  have ⟨hvalRec, hownerSig⟩ :
      validateFastPayV3Recovery firstCert.order ctx firstCert.order.recovery.expiresAtHeight = .ok () ∧
      ctx.verifyOwnerSig firstCert.ownerPubkey firstCert.order firstCert.ownerSig = true := by
    unfold verifyCertificateV3 at hver0
    cases hv : validateFastPayV3Recovery firstCert.order ctx firstCert.order.recovery.expiresAtHeight with
    | error e => simp [hv, bind, Except.bind] at hver0
    | ok u =>
      simp only [hv, bind, Except.bind] at hver0
      split at hver0
      · cases hver0
      · next hsig =>
        exact ⟨rfl, by simpa using hsig⟩
  have hinputsEmpty : firstCert.order.inputs.isEmpty = false := by
    cases hi : firstCert.order.inputs
    · exact absurd hi hnonEmptyInputs
    · rfl
  have hne0 : hDec ≠ 0 := by omega
  have hnotlt : ¬ (hDec < firstCert.order.recovery.recoveryClosesAtHeight) := by omega
  have hfc : ensureFenceCapacity sMid ctx = .ok () := by
    unfold ensureFenceCapacity
    have : ¬ (sMid.fences.length ≥ ctx.maxVersionFences) := by simp [sMid]; omega
    simp [this]
  have hunfMid : ensureInputsUnfenced sMid firstCert.order.inputs = .ok () := hunf
  have hnoFenceMid : sMid.fences.find? (fun f => f.lockId == firstCert.order.lockId && f.inputs == firstCert.order.inputs) = none :=
    hnoFence
  have hdedup : dedupBy (·.orderDigest) (sMid.reveals.filter (fun r => r.lockId == firstCert.order.lockId)) = [rev0] := by
    rw [hfilt]
    simp [dedupBy, rev0]
  cases hpay : firstCert.order.core.payload with
  | transfer inputs outputs fee nonce =>
    simp only [hpay] at happlyable
    rcases happlyable with ⟨s1, created, happ⟩
    have happ_mid := applyOwnedTransfer_with_reveals (s0.reveals ++ [rev0]) happ
    have hcertApp : applyOwnedTransferCertV3At sMid firstCert ctx
        firstCert.order.recovery.expiresAtHeight hDec .orderedRecovery =
        .ok ({ s1 with reveals := sMid.reveals, fences := s1.fences ++ [makeConfirmedFence firstCert hDec .orderedRecovery] },
             makeConfirmedFence firstCert hDec .orderedRecovery) := by
      unfold applyOwnedTransferCertV3At
      have hunf_in : ensureInputsUnfenced sMid inputs = .ok () := by
        have hinp : firstCert.order.inputs = inputs := by simp [FastPayOrderV3.inputs, hpay]
        rw [← hinp]; exact hunfMid
      simp [hpay, hver0, hunf_in, hfc, happ_mid, sMid, bind, Except.bind]
    refine ⟨sMid,
            { s1 with reveals := sMid.reveals, fences := s1.fences ++ [makeConfirmedFence firstCert hDec .orderedRecovery] },
            makeConfirmedFence firstCert hDec .orderedRecovery,
            hbatch, ?_, rfl, rfl, rfl⟩
    unfold executeRecoveryDecisionFixed
    dsimp only
    simp [hne0, hinputsEmpty, hnotlt, hvalRec, hownerSig, hnoFenceMid, hunfMid, hfc, hdedup,
          rev0, hpay, hcertApp, bind, Except.bind]
  | unwrap inputs toAddr amount asset fee nonce =>
    simp only [hpay] at happlyable
    rcases happlyable with ⟨s1, changeObj, happ⟩
    have happ_mid := applyOwnedUnwrap_with_reveals (s0.reveals ++ [rev0]) happ
    have hcertApp : applyOwnedUnwrapCertV3At sMid firstCert ctx
        firstCert.order.recovery.expiresAtHeight hDec .orderedRecovery =
        .ok ({ s1 with reveals := sMid.reveals, fences := s1.fences ++ [makeConfirmedFence firstCert hDec .orderedRecovery] },
             makeConfirmedFence firstCert hDec .orderedRecovery) := by
      unfold applyOwnedUnwrapCertV3At
      have hunf_in : ensureInputsUnfenced sMid inputs = .ok () := by
        have hinp : firstCert.order.inputs = inputs := by simp [FastPayOrderV3.inputs, hpay]
        rw [← hinp]; exact hunfMid
      simp [hpay, hver0, hunf_in, hfc, happ_mid, sMid, bind, Except.bind]
    refine ⟨sMid,
            { s1 with reveals := sMid.reveals, fences := s1.fences ++ [makeConfirmedFence firstCert hDec .orderedRecovery] },
            makeConfirmedFence firstCert hDec .orderedRecovery,
            hbatch, ?_, rfl, rfl, rfl⟩
    unfold executeRecoveryDecisionFixed
    dsimp only
    simp [hne0, hinputsEmpty, hnotlt, hvalRec, hownerSig, hnoFenceMid, hunfMid, hfc, hdedup,
          rev0, hpay, hcertApp, bind, Except.bind]

/-- **Recovery cancellation liveness (fixed model):**
    For ANY valid owner-signed expired order `signed` whose inputs are unfenced, pass admission,
    and have NO overlapping revealed certificate in `s0.reveals`, calling `executeRecoveryDecisionFixed`
    at ANY height `hDec ≥ signed.order.recovery.recoveryClosesAtHeight` SUCCEEDS, emits a terminal
    `Cancelled` fence, and advances every input object's version by `+1`! -/
theorem fixed_recovery_cancel_liveness
    {ctx : VerificationContext} {s0 : LedgerState} {signed : SignedOrderV3} {hDec : Nat}
    (hnonEmptyInputs : signed.order.inputs ≠ [])
    (hDec_ge : hDec ≥ signed.order.recovery.recoveryClosesAtHeight)
    (hDec_pos : hDec > 0)
    (hadm : validateOrderV3Admission s0 signed ctx signed.order.recovery.expiresAtHeight = .ok ())
    (hunf : ensureInputsUnfenced s0 signed.order.inputs = .ok ())
    (hfenceCap : s0.fences.length < ctx.maxVersionFences)
    (hnoFence : s0.fences.find? (fun f => f.lockId == signed.order.lockId && f.inputs == signed.order.inputs) = none)
    (hnoRevealForLock : ∀ r ∈ s0.reveals, r.lockId ≠ signed.order.lockId)
    (hnoOverlapReveal : anyRevealOverlapsInputs s0 signed.order.inputs = false)
    (atts : List CancelAttestation)
    (hatt : verifyCancelAttestations ctx signed.order atts = .ok ()) :
    ∃ sFinal fence,
      executeRecoveryDecisionFixed s0
        { submittedAtHeight := hDec, signedOrder := signed, cancelAttestations := atts }
        ctx hDec = .ok (sFinal, fence) ∧
      fence.decision = .cancelled ∧
      fence.origin = .orderedRecovery ∧
      fence.decidedAtHeight = hDec ∧
      sFinal.ownedObjects = advanceObjectVersions s0.ownedObjects signed.order.inputs := by
  have ⟨hvalRec, hownerSig⟩ :
      validateFastPayV3Recovery signed.order ctx signed.order.recovery.expiresAtHeight = .ok () ∧
      ctx.verifyOwnerSig signed.ownerPubkey signed.order signed.ownerSig = true := by
    unfold validateOrderV3Admission at hadm
    cases hv : validateFastPayV3Recovery signed.order ctx signed.order.recovery.expiresAtHeight with
    | error e => simp [hv, bind, Except.bind] at hadm
    | ok u =>
      simp only [hv, bind, Except.bind] at hadm
      split at hadm
      · cases hadm
      · next hsig => exact ⟨rfl, by simpa using hsig⟩
  have hinputsEmpty : signed.order.inputs.isEmpty = false := by
    cases hi : signed.order.inputs
    · exact absurd hi hnonEmptyInputs
    · rfl
  have hne0 : hDec ≠ 0 := by omega
  have hnotlt : ¬ (hDec < signed.order.recovery.recoveryClosesAtHeight) := by omega
  have hfc : ensureFenceCapacity s0 ctx = .ok () := by
    unfold ensureFenceCapacity
    have : ¬ (s0.fences.length ≥ ctx.maxVersionFences) := by omega
    simp [this]
  have hfilt : s0.reveals.filter (fun r => r.lockId == signed.order.lockId) = [] := by
    rw [List.filter_eq_nil_iff]
    intro r hr
    simp [hnoRevealForLock r hr]
  refine ⟨{ s0 with
              ownedObjects := advanceObjectVersions s0.ownedObjects signed.order.inputs,
              fences := s0.fences ++ [makeCancelledFence signed.order hDec] },
          makeCancelledFence signed.order hDec, ?_, rfl, rfl, rfl, rfl⟩
  unfold executeRecoveryDecisionFixed
  dsimp only
  simp [hne0, hinputsEmpty, hnotlt, hvalRec, hownerSig, hnoFence, hunf, hfc, hfilt, dedupBy,
        hnoOverlapReveal, hadm, hatt, bind, Except.bind]

/-- **A revealed certificate blocks a cross-lock cancellation (model):**
    if a reveal in `s.reveals` overlaps the inputs of an order `req` with a different `lockId`,
    `executeRecoveryDecisionFixed` rejects with `.error .invalidRecovery`. This covers only
    certificates already revealed; `Attestation.certified_payment_cannot_be_cancelled` covers
    certificates not yet revealed (under the honest-quorum assumption). -/
theorem fixed_blocks_cross_lock_cancellation
    {ctx : VerificationContext} {s : LedgerState} {req : RecoveryDecisionRequestV1}
    {ch : Nat} {rev : RecoveryRevealV1}
    (hnonEmptyInputs : req.signedOrder.order.inputs ≠ [])
    (hsub : req.submittedAtHeight = ch)
    (hchPos : ch > 0)
    (hge : ch ≥ req.signedOrder.order.recovery.recoveryClosesAtHeight)
    (hval : validateFastPayV3Recovery req.signedOrder.order ctx req.signedOrder.order.recovery.expiresAtHeight = .ok ())
    (hsig : ctx.verifyOwnerSig req.signedOrder.ownerPubkey req.signedOrder.order req.signedOrder.ownerSig = true)
    (hnoFence : s.fences.find? (fun f => f.lockId == req.signedOrder.order.lockId && f.inputs == req.signedOrder.order.inputs) = none)
    (hunf : ensureInputsUnfenced s req.signedOrder.order.inputs = .ok ())
    (hfc : ensureFenceCapacity s ctx = .ok ())
    (hnoSameLock : ∀ r ∈ s.reveals, r.lockId ≠ req.signedOrder.order.lockId)
    (hrevMem : rev ∈ s.reveals)
    (hoverlap : inputsOverlap rev.certificate.order.inputs req.signedOrder.order.inputs = true) :
    executeRecoveryDecisionFixed s req ctx ch = .error .invalidRecovery := by
  have hinputsEmpty : req.signedOrder.order.inputs.isEmpty = false := by
    cases hi : req.signedOrder.order.inputs
    · exact absurd hi hnonEmptyInputs
    · rfl
  have hne0 : ch ≠ 0 := by omega
  have hnotlt : ¬ (ch < req.signedOrder.order.recovery.recoveryClosesAtHeight) := by omega
  have hfilt : s.reveals.filter (fun r => r.lockId == req.signedOrder.order.lockId) = [] := by
    rw [List.filter_eq_nil_iff]
    intro r hr
    simp [hnoSameLock r hr]
  have hany : anyRevealOverlapsInputs s req.signedOrder.order.inputs = true := by
    unfold anyRevealOverlapsInputs
    rw [List.any_eq_true]
    exact ⟨rev, hrevMem, hoverlap⟩
  unfold executeRecoveryDecisionFixed
  dsimp only
  simp [hsub, hne0, hinputsEmpty, hnotlt, hval, hsig, hnoFence, hunf, hfc, hfilt, dedupBy,
        hany, bind, Except.bind]

/-! ### Concrete checks of the fixed model on the 6-validator fixtures -/

/-- On the exact `n = 6, q = 5` multi-subset scenario from `Bugs.live_multisubset_reveal_deadlock_6v`:
    - `recordRecoveryRevealFixed` accepts `certA_subset1`, treats `certA_subset2` idempotently
      (no duplicate reveal added!), AND
    - `executeRecoveryDecisionFixed` at height 120 SUCCEEDS with `.confirmed`, paying Bob 99 PFT! -/
theorem fixed_6v_multisubset_succeeds :
    ∃ s1 rev1 s2 fence,
      recordRecoveryRevealFixed fixtureLedger certA_subset1 fixtureCtx6 111 = .ok (s1, rev1) ∧
      recordRecoveryRevealFixed s1 certA_subset2 fixtureCtx6 112 = .ok (s1, rev1) ∧
      executeRecoveryDecisionFixed s1
        { submittedAtHeight := 120, signedOrder := signedOrderA }
        fixtureCtx6 120 = .ok (s2, fence) ∧
      fence.decision = .confirmed (orderDigest orderA) (certificateDigest certA_subset1) ∧
      totalValue s2 = totalValue fixtureLedger := by
  refine ⟨_, _, _, _, rfl, rfl, rfl, rfl, rfl⟩

/-- On the Bug 1 cross-lock cancellation fixture from `Bugs.live_cross_lock_cancellation_exploit`:
    - `recordRecoveryRevealFixed` records Bob's `certA_subset1`,
    - Alice's shadow order `orderB` is REJECTED with `.error .invalidRecovery`, AND
    - Bob's `orderA` subsequently CONFIRMS cleanly! -/
theorem fixed_6v_cross_lock_blocked :
    ∃ s1 revA s2 fenceA,
      recordRecoveryRevealFixed fixtureLedger certA_subset1 fixtureCtx6 111 = .ok (s1, revA) ∧
      executeRecoveryDecisionFixed s1
        { submittedAtHeight := 120, signedOrder := signedOrderB }
        fixtureCtx6 120 = .error .invalidRecovery ∧
      executeRecoveryDecisionFixed s1
        { submittedAtHeight := 120, signedOrder := signedOrderA }
        fixtureCtx6 120 = .ok (s2, fenceA) ∧
      fenceA.decision = .confirmed (orderDigest orderA) (certificateDigest certA_subset1) := by
  refine ⟨_, _, _, _, rfl, rfl, rfl, rfl⟩

end FastPayV3
