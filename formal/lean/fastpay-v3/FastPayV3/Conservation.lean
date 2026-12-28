import FastPayV3.FixedSpec

namespace FastPayV3

/-! ### Helper Sum Lemmas -/

theorem sumOwnedObjects_append (xs ys : List OwnedObject) :
    sumOwnedObjects (xs ++ ys) = sumOwnedObjects xs + sumOwnedObjects ys := by
  induction xs with
  | nil => simp [sumOwnedObjects]
  | cons x xs ih =>
    simp [sumOwnedObjects, ih]
    omega

theorem debitAccount_sum {accts accts' : List AccountEntry} {addr : AddrId} {amt : Nat}
    (h : debitAccount accts addr amt = .ok accts') :
    sumAccounts accts' + amt = sumAccounts accts := by
  induction accts generalizing accts' with
  | nil => simp [debitAccount] at h
  | cons a rest ih =>
    unfold debitAccount at h
    split at h
    · split at h
      · cases h
      · next hge =>
        cases h
        simp only [sumAccounts]
        omega
    · cases hrec : debitAccount rest addr amt with
      | error e => simp [hrec, bind, Except.bind] at h
      | ok rest' =>
        simp [hrec, bind, Except.bind] at h
        subst h
        have ih' := ih hrec
        simp only [sumAccounts]
        omega

theorem creditAccount_sum (accts : List AccountEntry) (addr : AddrId) (amt : Nat) :
    sumAccounts (creditAccount accts addr amt) = sumAccounts accts + amt := by
  induction accts with
  | nil => simp [creditAccount, sumAccounts]
  | cons a rest ih =>
    unfold creditAccount
    split
    · simp only [sumAccounts]
      omega
    · simp only [sumAccounts, ih]
      omega

theorem extractObject_sum {objs rem : List OwnedObject} {oid : ObjectId} {obj : OwnedObject}
    (h : extractObject objs oid = some (obj, rem)) :
    sumOwnedObjects objs = obj.value + sumOwnedObjects rem := by
  induction objs generalizing rem with
  | nil => simp [extractObject] at h
  | cons o rest ih =>
    unfold extractObject at h
    split at h
    · cases h
      simp [sumOwnedObjects]
    · cases hrec : extractObject rest oid with
      | none => simp [hrec] at h
      | some pair =>
        simp [hrec] at h
        rcases h with ⟨rfl, rfl⟩
        have ih' := ih hrec
        simp only [sumOwnedObjects]
        omega

theorem consumeInputs_sum
    {objs rem : List OwnedObject} {inputs : List OwnedObjectRef}
    {owner : OwnerId} {expectedAsset : Option AssetId} {val : Nat} {asset : AssetId}
    (h : consumeInputs objs inputs owner expectedAsset = .ok (rem, val, asset)) :
    sumOwnedObjects objs = val + sumOwnedObjects rem := by
  induction inputs generalizing objs rem expectedAsset val asset with
  | nil => simp [consumeInputs] at h
  | cons ref rest ih =>
    cases rest with
    | nil =>
      unfold consumeInputs at h
      cases hex : extractObject objs ref.id with
      | none => simp [hex, bind, Except.bind] at h
      | some pair =>
        rcases pair with ⟨obj, rem0⟩
        simp only [hex, bind, Except.bind] at h
        split at h
        · cases h
        · split at h
          · cases h
          · cases expectedAsset with
            | none =>
              cases h
              exact extractObject_sum hex
            | some a =>
              simp only at h
              split at h
              · cases h
              · cases h
                exact extractObject_sum hex
    | cons ref2 rest2 =>
      unfold consumeInputs at h
      split at h
      · cases h
      · cases hex : extractObject objs ref.id with
        | none => simp [hex, bind, Except.bind] at h
        | some pair =>
          rcases pair with ⟨obj, rem0⟩
          simp only [hex, bind, Except.bind] at h
          split at h
          · cases h
          · split at h
            · cases h
            · have hstep : ∀ (a0 : AssetId),
                (do
                  let (rem', restVal, _) ← consumeInputs rem0 (ref2 :: rest2) owner (some a0)
                  Except.ok (rem', obj.value + restVal, a0)) = Except.ok (rem, val, asset) →
                sumOwnedObjects objs = val + sumOwnedObjects rem := by
                intro a0 hdo
                cases hrec : consumeInputs rem0 (ref2 :: rest2) owner (some a0) with
                | error e => simp [hrec, bind, Except.bind] at hdo
                | ok triple =>
                  rcases triple with ⟨rem', restVal, a1⟩
                  simp only [hrec, bind, Except.bind] at hdo
                  cases hdo
                  have h1 := extractObject_sum hex
                  have h2 := ih hrec
                  omega
              cases expectedAsset with
              | none => exact hstep obj.asset h
              | some a =>
                simp only at h
                split at h
                · cases h
                · exact hstep a h

theorem buildOutputsAux_sum
    {versionFor : ObjectId → Nat} {ctx : VerificationContext} {existingIds seenOutIds : List ObjectId}
    {owner : OwnerId} {nonce asset idx : Nat}
    {outputs : List OwnedOutputSpec} {created : List OwnedObject}
    (h : buildOutputsAux versionFor ctx existingIds owner nonce asset idx seenOutIds outputs = .ok created) :
    sumOwnedObjects created = sumOutputs outputs := by
  induction outputs generalizing idx seenOutIds created with
  | nil =>
    cases h
    rfl
  | cons spec rest ih =>
    unfold buildOutputsAux at h
    split at h
    · cases h
    · split at h
      · cases h
      · dsimp only at h
        split at h
        · cases h
        · cases hrec : buildOutputsAux versionFor ctx existingIds owner nonce asset (idx + 1)
              (ctx.deriveOutputId owner nonce idx spec :: seenOutIds) rest with
          | error e => simp [hrec, bind, Except.bind] at h
          | ok tail =>
            simp [hrec, bind, Except.bind] at h
            subst h
            have ih' := ih hrec
            simp [sumOwnedObjects, sumOutputs, ih']

theorem advanceObjectVersions_sum (objs : List OwnedObject) (inputs : List OwnedObjectRef) :
    sumOwnedObjects (advanceObjectVersions objs inputs) = sumOwnedObjects objs := by
  induction objs with
  | nil => rfl
  | cons o rest ih =>
    unfold advanceObjectVersions
    simp only [List.map_cons]
    split <;> simp [sumOwnedObjects, advanceObjectVersions] at ih ⊢ <;> omega

/-! ### Per-Operation Value Conservation Theorems -/

/-- `wrapToOwned` strictly conserves live value and total value (zero fees burned). -/
theorem wrapToOwned_conserves
    {s s' : LedgerState} {fromAddr : AddrId} {owner : OwnerId} {amount : Nat}
    {asset : AssetId} {objectId : ObjectId} {ctx : VerificationContext} {obj : OwnedObject}
    (h : wrapToOwned s fromAddr owner amount asset objectId ctx = .ok (s', obj)) :
    liveValue s' = liveValue s ∧ totalValue s' = totalValue s ∧ s'.burnedFees = s.burnedFees := by
  unfold wrapToOwned at h
  split at h
  · cases h
  · split at h
    · cases h
    · split at h
      · cases h
      · cases hcap : ensureOwnedObjectCapacity s.ownedObjects.length 0 1 ctx.maxOwnedObjects with
        | error e => simp [hcap, bind, Except.bind] at h
        | ok u =>
          simp only [hcap, bind, Except.bind] at h
          cases hdeb : debitAccount s.accounts fromAddr amount with
          | error e => simp [hdeb] at h
          | ok accts' =>
            simp only [hdeb] at h
            cases h
            have hsum := debitAccount_sum hdeb
            have hlive : liveValue { s with accounts := accts', ownedObjects := s.ownedObjects ++ [{ id := objectId, version := mintVersion s objectId, owner := owner, value := amount, asset := asset }] } = liveValue s := by
              unfold liveValue
              simp only [sumOwnedObjects_append, sumOwnedObjects]
              omega
            exact ⟨hlive, by unfold totalValue; simp [hlive], rfl⟩

/-- `applyOwnedTransfer` strictly conserves value: `liveValue s' + fee = liveValue s`
    and `totalValue s' = totalValue s`. -/
theorem applyOwnedTransfer_conserves
    {s s' : LedgerState} {inputs : List OwnedObjectRef} {outputs : List OwnedOutputSpec}
    {fee nonce : Nat} {owner : OwnerId} {ctx : VerificationContext} {created : List OwnedObject}
    (h : applyOwnedTransfer s inputs outputs fee nonce owner ctx = .ok (s', created)) :
    liveValue s' + fee = liveValue s ∧
    totalValue s' = totalValue s ∧
    s'.burnedFees = s.burnedFees + fee := by
  unfold applyOwnedTransfer at h
  split at h
  · cases h
  · split at h
    · cases h
    · cases hcap : ensureOwnedObjectCapacity s.ownedObjects.length inputs.length outputs.length ctx.maxOwnedObjects with
      | error e => simp [hcap, bind, Except.bind] at h
      | ok u =>
        simp only [hcap, bind, Except.bind] at h
        cases hcons : consumeInputs s.ownedObjects inputs owner none with
        | error e => simp [hcons] at h
        | ok triple =>
          rcases triple with ⟨rem, inputValue, asset⟩
          simp only [hcons] at h
          cases hbuild : buildOutputsAux (mintVersion s) ctx (s.ownedObjects.map (·.id)) owner nonce asset 0 [] outputs with
          | error e => simp [hbuild] at h
          | ok created0 =>
            simp only [hbuild] at h
            split at h
            · cases h
            · next hbal =>
              cases h
              have hconsSum := consumeInputs_sum hcons
              have hbuildSum := buildOutputsAux_sum hbuild
              have hbalEq : sumOutputs outputs + fee = inputValue := by simpa using hbal
              have hlive : liveValue { s with ownedObjects := rem ++ created, burnedFees := s.burnedFees + fee } + fee = liveValue s := by
                unfold liveValue
                simp only [sumOwnedObjects_append]
                omega
              refine ⟨hlive, ?_, rfl⟩
              unfold totalValue
              simp only
              omega

/-- `applyOwnedUnwrap` strictly conserves value: `liveValue s' + fee = liveValue s`
    and `totalValue s' = totalValue s`. -/
theorem applyOwnedUnwrap_conserves
    {s s' : LedgerState} {inputs : List OwnedObjectRef} {toAddr : AddrId}
    {amount asset fee nonce : Nat} {owner : OwnerId} {ctx : VerificationContext}
    {changeObj : Option OwnedObject}
    (h : applyOwnedUnwrap s inputs toAddr amount asset fee nonce owner ctx = .ok (s', changeObj)) :
    liveValue s' + fee = liveValue s ∧
    totalValue s' = totalValue s ∧
    s'.burnedFees = s.burnedFees + fee := by
  unfold applyOwnedUnwrap at h
  split at h
  · cases h
  · split at h
    · cases h
    · split at h
      · cases h
      · cases hcons : consumeInputs s.ownedObjects inputs owner (some asset) with
        | error e => simp [hcons, bind, Except.bind] at h
        | ok triple =>
          rcases triple with ⟨rem, inputValue, asset0⟩
          simp only [hcons, bind, Except.bind] at h
          split at h
          · cases h
          · next hge =>
            have hge' : amount + fee ≤ inputValue := Nat.le_of_not_lt hge
            cases hcap : ensureOwnedObjectCapacity s.ownedObjects.length inputs.length
                (if inputValue - (amount + fee) > 0 then 1 else 0) ctx.maxOwnedObjects with
            | error e => simp [hcap] at h
            | ok u =>
              simp only [hcap] at h
              have hconsSum := consumeInputs_sum hcons
              have hcredSum := creditAccount_sum s.accounts toAddr amount
              split at h
              · next hpos =>
                split at h
                · cases h
                · cases h
                  have hlive : liveValue { s with
                      accounts := creditAccount s.accounts toAddr amount,
                      ownedObjects := rem ++ [{ id := ctx.deriveOutputId owner nonce 0 { owner := owner, value := inputValue - (amount + fee), asset := asset },
                                                version := mintVersion s (ctx.deriveOutputId owner nonce 0 { owner := owner, value := inputValue - (amount + fee), asset := asset }),
                                                owner := owner, value := inputValue - (amount + fee), asset := asset }],
                      burnedFees := s.burnedFees + fee } + fee = liveValue s := by
                    unfold liveValue
                    simp only [sumOwnedObjects_append, sumOwnedObjects]
                    omega
                  refine ⟨hlive, ?_, rfl⟩
                  unfold totalValue
                  simp only
                  omega
              · next hzero =>
                have hzero' : inputValue - (amount + fee) = 0 := by omega
                cases h
                have hlive : liveValue { s with
                    accounts := creditAccount s.accounts toAddr amount,
                    ownedObjects := rem,
                    burnedFees := s.burnedFees + fee } + fee = liveValue s := by
                  unfold liveValue
                  simp only
                  omega
                refine ⟨hlive, ?_, rfl⟩
                unfold totalValue
                simp only
                omega

/-- `applyOwnedTransferCertV3At` strictly conserves total value. -/
theorem applyOwnedTransferCertV3At_conserves
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh dh : Nat} {origin : FenceOriginV1} {fence : VersionFenceV1}
    (h : applyOwnedTransferCertV3At s cert ctx vh dh origin = .ok (s', fence)) :
    liveValue s' + cert.order.fee = liveValue s ∧
    totalValue s' = totalValue s ∧
    s'.burnedFees = s.burnedFees + cert.order.fee := by
  unfold applyOwnedTransferCertV3At at h
  cases hpay : cert.order.core.payload with
  | unwrap _ _ _ _ _ _ => simp [hpay] at h
  | transfer inputs outputs fee nonce =>
    simp only [hpay] at h
    cases hver : verifyCertificateV3 cert ctx vh with
    | error e => simp [hver, bind, Except.bind] at h
    | ok k =>
      simp only [hver, bind, Except.bind] at h
      cases hunf : ensureInputsUnfenced s inputs with
      | error e => simp [hunf] at h
      | ok u1 =>
        simp only [hunf] at h
        cases hfc : ensureFenceCapacity s ctx with
        | error e => simp [hfc] at h
        | ok u2 =>
          simp only [hfc] at h
          cases happ : applyOwnedTransfer s inputs outputs fee nonce cert.ownerPubkey ctx with
          | error e => simp [happ] at h
          | ok pair =>
            rcases pair with ⟨s1, created⟩
            simp only [happ] at h
            cases h
            have hc := applyOwnedTransfer_conserves happ
            have hfee : cert.order.fee = fee := by simp [FastPayOrderV3.fee, hpay]
            rw [hfee]
            exact hc

/-- `applyOwnedTransferCertV3` strictly conserves total value. -/
theorem applyOwnedTransferCertV3_conserves
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh : Nat} {fence : VersionFenceV1}
    (h : applyOwnedTransferCertV3 s cert ctx vh = .ok (s', fence)) :
    liveValue s' + cert.order.fee = liveValue s ∧
    totalValue s' = totalValue s ∧
    s'.burnedFees = s.burnedFees + cert.order.fee :=
  applyOwnedTransferCertV3At_conserves h

/-- `applyOwnedUnwrapCertV3At` strictly conserves total value. -/
theorem applyOwnedUnwrapCertV3At_conserves
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh dh : Nat} {origin : FenceOriginV1} {fence : VersionFenceV1}
    (h : applyOwnedUnwrapCertV3At s cert ctx vh dh origin = .ok (s', fence)) :
    liveValue s' + cert.order.fee = liveValue s ∧
    totalValue s' = totalValue s ∧
    s'.burnedFees = s.burnedFees + cert.order.fee := by
  unfold applyOwnedUnwrapCertV3At at h
  cases hpay : cert.order.core.payload with
  | transfer _ _ _ _ => simp [hpay] at h
  | unwrap inputs toAddr amount asset fee nonce =>
    simp only [hpay] at h
    cases hver : verifyCertificateV3 cert ctx vh with
    | error e => simp [hver, bind, Except.bind] at h
    | ok k =>
      simp only [hver, bind, Except.bind] at h
      cases hunf : ensureInputsUnfenced s inputs with
      | error e => simp [hunf] at h
      | ok u1 =>
        simp only [hunf] at h
        cases hfc : ensureFenceCapacity s ctx with
        | error e => simp [hfc] at h
        | ok u2 =>
          simp only [hfc] at h
          cases happ : applyOwnedUnwrap s inputs toAddr amount asset fee nonce cert.ownerPubkey ctx with
          | error e => simp [happ] at h
          | ok pair =>
            rcases pair with ⟨s1, changeObj⟩
            simp only [happ] at h
            cases h
            have hc := applyOwnedUnwrap_conserves happ
            have hfee : cert.order.fee = fee := by simp [FastPayOrderV3.fee, hpay]
            rw [hfee]
            exact hc

/-- `applyOwnedUnwrapCertV3` strictly conserves total value. -/
theorem applyOwnedUnwrapCertV3_conserves
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh : Nat} {fence : VersionFenceV1}
    (h : applyOwnedUnwrapCertV3 s cert ctx vh = .ok (s', fence)) :
    liveValue s' + cert.order.fee = liveValue s ∧
    totalValue s' = totalValue s ∧
    s'.burnedFees = s.burnedFees + cert.order.fee :=
  applyOwnedUnwrapCertV3At_conserves h

/-- `recordRecoveryRevealFixed` leaves accounts, owned objects, and burned fees completely untouched. -/
theorem recordRecoveryRevealFixed_conserves
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {ch : Nat} {rev : RecoveryRevealV1}
    (h : recordRecoveryRevealFixed s cert ctx ch = .ok (s', rev)) :
    liveValue s' = liveValue s ∧ totalValue s' = totalValue s ∧ s'.burnedFees = s.burnedFees := by
  have ⟨ha, ho, _, hb⟩ := recordRecoveryRevealFixed_frame h
  unfold totalValue liveValue
  rw [ha, ho, hb]
  exact ⟨rfl, rfl, rfl⟩

/-- `executeRecoveryDecisionFixed` conserves total value in every branch
    (idempotent fence replay, confirmed transfer, confirmed unwrap, and cancelled version advance). -/
theorem executeRecoveryDecisionFixed_conserves
    {s s' : LedgerState} {req : RecoveryDecisionRequestV1} {ctx : VerificationContext}
    {ch : Nat} {fence : VersionFenceV1}
    (h : executeRecoveryDecisionFixed s req ctx ch = .ok (s', fence)) :
    totalValue s' = totalValue s ∧ s.burnedFees ≤ s'.burnedFees := by
  rcases executeRecoveryDecisionFixed_cases h with ⟨rfl, _⟩ | ⟨reveal, _, _, happ | happ⟩ | ⟨_, _, _, _, _, rfl⟩
  · exact ⟨rfl, Nat.le_refl _⟩
  · have hc := applyOwnedTransferCertV3At_conserves happ
    exact ⟨hc.2.1, by omega⟩
  · have hc := applyOwnedUnwrapCertV3At_conserves happ
    exact ⟨hc.2.1, by omega⟩
  · refine ⟨?_, Nat.le_refl _⟩
    unfold totalValue liveValue
    simp [advanceObjectVersions_sum]

/-! ### Unified Single-Step and Multi-Step Trace Conservation Theorems -/

/-- **Single-Step Conservation Theorem:**
    Every operation in the Fixed FastPay v3 state machine preserves `totalValue` identically
    and never decreases `burnedFees` (hence `liveValue s' + ΔburnedFees = liveValue s`). -/
theorem stepFixed_conserves
    {ctx : VerificationContext} {s s' : LedgerState} {op : FastPayOp}
    (h : stepFixed ctx s op = .ok s') :
    totalValue s' = totalValue s ∧ s.burnedFees ≤ s'.burnedFees := by
  cases op with
  | wrap fromAddr owner amount asset objectId =>
    unfold stepFixed at h
    cases hw : wrapToOwned s fromAddr owner amount asset objectId ctx with
    | error e => simp [hw, Except.map] at h
    | ok pair =>
      simp [hw, Except.map] at h
      subst h
      have hc := wrapToOwned_conserves hw
      exact ⟨hc.2.1, by omega⟩
  | transferCert cert vh =>
    unfold stepFixed at h
    cases ht : applyOwnedTransferCertV3 s cert ctx vh with
    | error e => simp [ht, Except.map] at h
    | ok pair =>
      simp [ht, Except.map] at h
      subst h
      have hc := applyOwnedTransferCertV3_conserves ht
      exact ⟨hc.2.1, by omega⟩
  | unwrapCert cert vh =>
    unfold stepFixed at h
    cases hu : applyOwnedUnwrapCertV3 s cert ctx vh with
    | error e => simp [hu, Except.map] at h
    | ok pair =>
      simp [hu, Except.map] at h
      subst h
      have hc := applyOwnedUnwrapCertV3_conserves hu
      exact ⟨hc.2.1, by omega⟩
  | recoveryReveal cert ch =>
    unfold stepFixed at h
    cases hr : recordRecoveryRevealFixed s cert ctx ch with
    | error e => simp [hr, Except.map] at h
    | ok pair =>
      simp [hr, Except.map] at h
      subst h
      have hc := recordRecoveryRevealFixed_conserves hr
      exact ⟨hc.2.1, by omega⟩
  | recoveryDecision req ch =>
    unfold stepFixed at h
    cases hd : executeRecoveryDecisionFixed s req ctx ch with
    | error e => simp [hd, Except.map] at h
    | ok pair =>
      simp [hd, Except.map] at h
      subst h
      exact executeRecoveryDecisionFixed_conserves hd

/-- **Multi-Step Trace Conservation Theorem:**
    Across ANY arbitrary finite sequence of operations (`wrap`, `transferCert`, `unwrapCert`,
    `recoveryReveal`, `recoveryDecision`), total value across all accounts, live owned objects,
    and cumulative burned fees is strictly invariant! -/
theorem traceFixed_conserves
    {ctx : VerificationContext} {s s' : LedgerState} {ops : List FastPayOp}
    (h : runTraceFixed ctx s ops = .ok s') :
    totalValue s' = totalValue s ∧ s.burnedFees ≤ s'.burnedFees := by
  induction ops generalizing s with
  | nil =>
    cases h
    exact ⟨rfl, Nat.le_refl _⟩
  | cons op rest ih =>
    unfold runTraceFixed at h
    cases hstep : stepFixed ctx s op with
    | error e => simp [hstep, bind, Except.bind] at h
    | ok s1 =>
      simp only [hstep, bind, Except.bind] at h
      have h1 := stepFixed_conserves hstep
      have h2 := ih h
      exact ⟨h2.1.trans h1.1, Nat.le_trans h1.2 h2.2⟩

/-! ### The same invariants for the historical rules

Conservation does not depend on the fix: the historical reveal and decision conserve value
too. These two theorems are here so that the conservation results above are not read as
evidence for the fix. -/

theorem recordRecoveryRevealLive_conserves
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {ch : Nat} {rev : RecoveryRevealV1}
    (h : recordRecoveryRevealLive s cert ctx ch = .ok (s', rev)) :
    totalValue s' = totalValue s := by
  unfold recordRecoveryRevealLive at h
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
            · cases h; rfl
            · cases h; rfl

theorem executeRecoveryDecisionLive_conserves
    {s s' : LedgerState} {req : RecoveryDecisionRequestV1} {ctx : VerificationContext}
    {ch : Nat} {fence : VersionFenceV1}
    (h : executeRecoveryDecisionLive s req ctx ch = .ok (s', fence)) :
    totalValue s' = totalValue s := by
  unfold executeRecoveryDecisionLive at h
  dsimp only at h
  split at h
  · cases h
  · split at h
    · cases h
    · cases hfind : s.fences.find? (fun f => f.lockId == req.signedOrder.order.lockId &&
          f.inputs == req.signedOrder.order.inputs) with
      | some existing =>
        simp only [hfind] at h
        cases h
        rfl
      | none =>
        simp only [hfind] at h
        cases hunf : ensureInputsUnfenced s req.signedOrder.order.inputs with
        | error e => simp [hunf, bind, Except.bind] at h
        | ok u1 =>
          simp only [hunf, bind, Except.bind] at h
          cases hfc : ensureFenceCapacity s ctx with
          | error e => simp [hfc] at h
          | ok u2 =>
            simp only [hfc] at h
            split at h
            · cases h
            · cases hrev : dedupBy (·.certificateDigest)
                  (s.reveals.filter (fun r => r.lockId == req.signedOrder.order.lockId)) with
              | nil =>
                simp only [hrev] at h
                cases hadm : validateOrderV3Admission s req.signedOrder ctx
                    req.signedOrder.order.recovery.expiresAtHeight with
                | error e => simp [hadm] at h
                | ok u3 =>
                  simp only [hadm] at h
                  cases h
                  unfold totalValue liveValue
                  simp [advanceObjectVersions_sum]
              | cons reveal rest =>
                cases rest with
                | cons r2 rs => simp [hrev] at h
                | nil =>
                  simp only [hrev] at h
                  split at h
                  · cases h
                  · cases hpay : reveal.certificate.order.core.payload with
                    | transfer _ _ _ _ =>
                      simp only [hpay] at h
                      exact (applyOwnedTransferCertV3At_conserves h).2.1
                    | unwrap _ _ _ _ _ _ =>
                      simp only [hpay] at h
                      exact (applyOwnedUnwrapCertV3At_conserves h).2.1

end FastPayV3
