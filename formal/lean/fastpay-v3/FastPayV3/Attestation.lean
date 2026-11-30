import FastPayV3.FixedSpec
import FastPayV3.Quorum
import FastPayV3.Safety
import FastPayV3.Bugs

namespace FastPayV3

/-! ### Cancel attestations: a certified payment cannot be cancelled (model)

The fixed decision cancels a lock only with a quorum of cancel attestations
(`verifyCancelAttestations`). In Rust a validator signs a vote for an order only if it can
lock the order's inputs to the order's lock id, and signs a cancel attestation for lock `L`
only if it can lock the same inputs to `L` (`owned_sign_v3`, `owned_cancel_attest_v3`, one
durable lock table). `HonestVoteAttestLock` states that rule for honest validators. Under it,
and the usual quorum bound, a quorum certificate for one order and a cancel quorum for a
different lock on an overlapping input cannot both exist, so no decision can cancel another
lock over a certified payment's inputs. -/

/-- Honest validators never vote for an order and attest the cancellation of a different
    lock on an overlapping input (the attestation is a lock in the same table as the vote). -/
def HonestVoteAttestLock (ctx : VerificationContext) (byzantine : List ValidatorId) : Prop :=
  ∀ (v : ValidatorId) (o : FastPayOrderV3) (lock : LockId) (inputs : List OwnedObjectRef)
    (s1 s2 : SigVal),
    v ∈ ctx.committee →
    v ∉ byzantine →
    inputsOverlap o.inputs inputs = true →
    ctx.verifyValidatorSig v o s1 = true →
    ctx.verifyAttestationSig v lock inputs s2 = true →
    lock = o.lockId

/-- What a successful attestation check gives: distinct committee members, at least a
    quorum of them, each with a valid attestation signature for this order's lock and inputs. -/
theorem verifyCancelAttestations_spec
    {ctx : VerificationContext} {order : FastPayOrderV3} {atts : List CancelAttestation}
    (h : verifyCancelAttestations ctx order atts = .ok ()) :
    (atts.map (·.validatorId)).Nodup ∧
    (∀ v, v ∈ atts.map (·.validatorId) → v ∈ ctx.committee) ∧
    (atts.map (·.validatorId)).length ≥ ctx.quorum ∧
    (∀ v, v ∈ atts.map (·.validatorId) →
      ∃ sig, ctx.verifyAttestationSig v order.lockId order.inputs sig = true) := by
  unfold verifyCancelAttestations at h
  split at h
  · cases h
  · next hlen =>
    split at h
    · cases h
    · next hdup =>
      split at h
      · next hall =>
        have hdup_f : hasDupValidatorIds (atts.map (·.validatorId)) = false := by
          cases hb : hasDupValidatorIds (atts.map (·.validatorId))
          · rfl
          · exact absurd hb hdup
        refine ⟨(hasDupValidatorIds_false_iff_nodup _).mp hdup_f, ?_, ?_, ?_⟩
        · intro v hv
          rw [List.mem_map] at hv
          rcases hv with ⟨a, ha, rfl⟩
          have := List.all_eq_true.mp hall a ha
          simp only [Bool.and_eq_true] at this
          exact List.contains_iff_mem.mp this.1.1.1
        · rw [List.length_map]; omega
        · intro v hv
          rw [List.mem_map] at hv
          rcases hv with ⟨a, ha, rfl⟩
          have := List.all_eq_true.mp hall a ha
          simp only [Bool.and_eq_true, beq_iff_eq] at this
          rcases this with ⟨⟨⟨_, hlock⟩, hinp⟩, hsig⟩
          exact ⟨a.sig, by rw [← hlock, ← hinp]; exact hsig⟩
      · cases h

/-- **Certificate and cancel quorum are exclusive (model):** a valid quorum certificate and
    a valid cancel attestation quorum whose inputs overlap name the same lock. -/
theorem cancel_attestations_exclude_conflicting_certificate
    {ctx : VerificationContext} {byzantine : List ValidatorId} {f : Nat}
    {cert : FastPayCertificateV3} {order : FastPayOrderV3} {atts : List CancelAttestation}
    {h k : Nat}
    (hquorum : 2 * ctx.quorum > ctx.committee.length + f)
    (hbyz : byzantine.length ≤ f)
    (hhonest : HonestVoteAttestLock ctx byzantine)
    (hcert : verifyCertificateV3 cert ctx h = .ok k)
    (hatt : verifyCancelAttestations ctx order atts = .ok ())
    (hoverlap : inputsOverlap cert.order.inputs order.inputs = true) :
    order.lockId = cert.order.lockId := by
  have ⟨hn1, hsub1, hlen1, hsig1⟩ := verifyCertificateV3_validVoters hcert
  have ⟨hn2, hsub2, hlen2, hsig2⟩ := verifyCancelAttestations_spec hatt
  obtain ⟨v, hv_comm, hv1, hv2, hv_honest⟩ :=
    quorum_intersection_honest hn1 hn2 hsub1 hsub2 hlen1 hlen2 hbyz hquorum
  obtain ⟨s1, hs1⟩ := hsig1 v hv1
  obtain ⟨s2, hs2⟩ := hsig2 v hv2
  exact hhonest v cert.order order.lockId order.inputs s1 s2 hv_comm hv_honest hoverlap hs1 hs2

/-- A confirmed application always emits the confirmed fence. -/
theorem applyOwnedTransferCertV3At_fence
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh dh : Nat} {origin : FenceOriginV1} {fence : VersionFenceV1}
    (h : applyOwnedTransferCertV3At s cert ctx vh dh origin = .ok (s', fence)) :
    fence = makeConfirmedFence cert dh origin := by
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
            simp only [happ] at h
            cases h
            rfl

theorem applyOwnedUnwrapCertV3At_fence
    {s s' : LedgerState} {cert : FastPayCertificateV3} {ctx : VerificationContext}
    {vh dh : Nat} {origin : FenceOriginV1} {fence : VersionFenceV1}
    (h : applyOwnedUnwrapCertV3At s cert ctx vh dh origin = .ok (s', fence)) :
    fence = makeConfirmedFence cert dh origin := by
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
            simp only [happ] at h
            cases h
            rfl

/-- A decision that emits a new cancelled fence verified a quorum of cancel attestations for
    exactly the fence's lock and inputs. -/
theorem executeRecoveryDecisionFixed_new_cancel
    {s s' : LedgerState} {req : RecoveryDecisionRequestV1} {ctx : VerificationContext}
    {ch : Nat} {fence : VersionFenceV1}
    (hdec : executeRecoveryDecisionFixed s req ctx ch = .ok (s', fence))
    (hnew : fence ∉ s.fences)
    (hcancel : fence.decision = .cancelled) :
    verifyCancelAttestations ctx req.signedOrder.order req.cancelAttestations = .ok () ∧
    fence = makeCancelledFence req.signedOrder.order ch ∧
    s'.fences = s.fences ++ [fence] := by
  rcases executeRecoveryDecisionFixed_cases hdec with
    ⟨_, hmem⟩ | ⟨reveal, _, _, happ | happ⟩ | ⟨_, _, _, hatt, hfence, hs⟩
  · exact absurd hmem hnew
  · rw [applyOwnedTransferCertV3At_fence happ] at hcancel
    simp [makeConfirmedFence] at hcancel
  · rw [applyOwnedUnwrapCertV3At_fence happ] at hcancel
    simp [makeConfirmedFence] at hcancel
  · subst hfence
    exact ⟨hatt, rfl, by rw [hs]⟩

/-- **A certified payment cannot be cancelled (model, one decision):** under honest quorum
    intersection (`2q > n + f`, at most `f` faulty validators, `HonestVoteAttestLock`), if a
    quorum certificate exists for `cert`, any decision that creates a new cancelled fence over
    one of `cert`'s inputs cancels `cert`'s own lock. Its own lock is cancelled only after its
    reveal window has closed with no reveal (a revealed certificate confirms instead). -/
theorem certified_payment_cannot_be_cancelled
    {ctx : VerificationContext} {byzantine : List ValidatorId} {f : Nat}
    {cert : FastPayCertificateV3} {hc k : Nat}
    {s s' : LedgerState} {req : RecoveryDecisionRequestV1} {ch : Nat} {fence : VersionFenceV1}
    (hquorum : 2 * ctx.quorum > ctx.committee.length + f)
    (hbyz : byzantine.length ≤ f)
    (hhonest : HonestVoteAttestLock ctx byzantine)
    (hcert : verifyCertificateV3 cert ctx hc = .ok k)
    (hdec : executeRecoveryDecisionFixed s req ctx ch = .ok (s', fence))
    (hnew : fence ∉ s.fences)
    (hcancel : fence.decision = .cancelled)
    (hoverlap : inputsOverlap cert.order.inputs fence.inputs = true) :
    fence.lockId = cert.order.lockId := by
  have ⟨hatt, hfence, _⟩ := executeRecoveryDecisionFixed_new_cancel hdec hnew hcancel
  subst hfence
  exact cancel_attestations_exclude_conflicting_certificate hquorum hbyz hhonest hcert hatt hoverlap

/-- Same, under `n ≥ 3f + 1` and Rust's quorum formula. -/
theorem certified_payment_cannot_be_cancelled_bft
    {ctx : VerificationContext} {byzantine : List ValidatorId} {f : Nat}
    {cert : FastPayCertificateV3} {hc k : Nat}
    {s s' : LedgerState} {req : RecoveryDecisionRequestV1} {ch : Nat} {fence : VersionFenceV1}
    (hbft : ctx.committee.length ≥ 3 * f + 1)
    (hq : ctx.quorum = expectedQuorum ctx.committee.length)
    (hbyz : byzantine.length ≤ f)
    (hhonest : HonestVoteAttestLock ctx byzantine)
    (hcert : verifyCertificateV3 cert ctx hc = .ok k)
    (hdec : executeRecoveryDecisionFixed s req ctx ch = .ok (s', fence))
    (hnew : fence ∉ s.fences)
    (hcancel : fence.decision = .cancelled)
    (hoverlap : inputsOverlap cert.order.inputs fence.inputs = true) :
    fence.lockId = cert.order.lockId := by
  have hbound : 2 * ctx.quorum > ctx.committee.length + f := by
    rw [hq]
    exact expectedQuorum_bft_bound ctx.committee.length f hbft
  exact certified_payment_cannot_be_cancelled hbound hbyz hhonest hcert hdec hnew hcancel hoverlap

/-! ### Over any trace -/

/-- Every cancelled fence over one of `cert`'s inputs cancels `cert`'s own lock. -/
def CancelsRespect (cert : FastPayCertificateV3) (s : LedgerState) : Prop :=
  ∀ fence ∈ s.fences, fence.decision = .cancelled →
    inputsOverlap cert.order.inputs fence.inputs = true → fence.lockId = cert.order.lockId

theorem wrapToOwned_fences
    {s s' : LedgerState} {fromAddr : AddrId} {owner : OwnerId} {amount asset : Nat}
    {objectId : ObjectId} {ctx : VerificationContext} {obj : OwnedObject}
    (h : wrapToOwned s fromAddr owner amount asset objectId ctx = .ok (s', obj)) :
    s'.fences = s.fences := by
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
            rfl

private theorem cancelsRespect_append_confirmed
    {cert : FastPayCertificateV3} {s s' : LedgerState} {fence : VersionFenceV1}
    (hinv : CancelsRespect cert s)
    (hf : s'.fences = s.fences ++ [fence])
    (hconf : fence.decision ≠ .cancelled) :
    CancelsRespect cert s' := by
  intro g hg hgc hov
  rw [hf, List.mem_append] at hg
  rcases hg with hg | hg
  · exact hinv g hg hgc hov
  · rw [List.mem_singleton] at hg
    subst hg
    exact absurd hgc hconf

/-- One step of the fixed state machine preserves `CancelsRespect cert`. -/
theorem stepFixed_preserves_cancelsRespect
    {ctx : VerificationContext} {byzantine : List ValidatorId} {f : Nat}
    {cert : FastPayCertificateV3} {hc k : Nat}
    {s s' : LedgerState} {op : FastPayOp}
    (hquorum : 2 * ctx.quorum > ctx.committee.length + f)
    (hbyz : byzantine.length ≤ f)
    (hhonest : HonestVoteAttestLock ctx byzantine)
    (hcert : verifyCertificateV3 cert ctx hc = .ok k)
    (hstep : stepFixed ctx s op = .ok s')
    (hinv : CancelsRespect cert s) :
    CancelsRespect cert s' := by
  cases op with
  | wrap fromAddr owner amount asset objectId =>
    unfold stepFixed at hstep
    cases hw : wrapToOwned s fromAddr owner amount asset objectId ctx with
    | error e => simp [hw, Except.map] at hstep
    | ok pair =>
      simp only [hw, Except.map] at hstep
      cases hstep
      intro g hg
      rw [wrapToOwned_fences hw] at hg
      exact hinv g hg
  | transferCert c vh =>
    unfold stepFixed applyOwnedTransferCertV3 at hstep
    cases ht : applyOwnedTransferCertV3At s c ctx vh c.order.recovery.validFromHeight .consensusless with
    | error e => simp [ht, Except.map] at hstep
    | ok pair =>
      simp only [ht, Except.map] at hstep
      cases hstep
      have ⟨hf, _⟩ := applyOwnedTransferCertV3At_safety ht
      refine cancelsRespect_append_confirmed hinv hf ?_
      rw [applyOwnedTransferCertV3At_fence ht]
      simp [makeConfirmedFence]
  | unwrapCert c vh =>
    unfold stepFixed applyOwnedUnwrapCertV3 at hstep
    cases hu : applyOwnedUnwrapCertV3At s c ctx vh c.order.recovery.validFromHeight .consensusless with
    | error e => simp [hu, Except.map] at hstep
    | ok pair =>
      simp only [hu, Except.map] at hstep
      cases hstep
      have ⟨hf, _⟩ := applyOwnedUnwrapCertV3At_safety hu
      refine cancelsRespect_append_confirmed hinv hf ?_
      rw [applyOwnedUnwrapCertV3At_fence hu]
      simp [makeConfirmedFence]
  | recoveryReveal c ch =>
    unfold stepFixed at hstep
    cases hr : recordRecoveryRevealFixed s c ctx ch with
    | error e => simp [hr, Except.map] at hstep
    | ok pair =>
      simp only [hr, Except.map] at hstep
      cases hstep
      intro g hg
      rw [(recordRecoveryRevealFixed_frame hr).2.2.1] at hg
      exact hinv g hg
  | recoveryDecision req ch =>
    unfold stepFixed at hstep
    cases hd : executeRecoveryDecisionFixed s req ctx ch with
    | error e => simp [hd, Except.map] at hstep
    | ok pair =>
      simp only [hd, Except.map] at hstep
      cases hstep
      by_cases hold : pair.2 ∈ s.fences
      · -- A replay (state unchanged) or a confirmation (one confirmed fence appended).
        rcases executeRecoveryDecisionFixed_cases hd with
          ⟨hs, _⟩ | ⟨reveal, _, _, happ | happ⟩ | ⟨_, _, _, _, hfence, hs⟩
        · rw [hs]; exact hinv
        · have ⟨hf, _⟩ := applyOwnedTransferCertV3At_safety happ
          refine cancelsRespect_append_confirmed hinv hf ?_
          rw [applyOwnedTransferCertV3At_fence happ]
          simp [makeConfirmedFence]
        · have ⟨hf, _⟩ := applyOwnedUnwrapCertV3At_safety happ
          refine cancelsRespect_append_confirmed hinv hf ?_
          rw [applyOwnedUnwrapCertV3At_fence happ]
          simp [makeConfirmedFence]
        · -- The cancelled fence appended is `pair.2` itself.
          intro g hg hgc hov
          rw [hs, List.mem_append] at hg
          rcases hg with hg | hg
          · exact hinv g hg hgc hov
          · rw [List.mem_singleton] at hg
            subst hg
            rw [← hfence] at hgc hov ⊢
            exact hinv pair.2 hold hgc hov
      · by_cases hc : pair.2.decision = .cancelled
        · have ⟨_, _, hf⟩ := executeRecoveryDecisionFixed_new_cancel hd hold hc
          intro g hg hgc hov
          rw [hf, List.mem_append] at hg
          rcases hg with hg | hg
          · exact hinv g hg hgc hov
          · rw [List.mem_singleton] at hg
            subst hg
            exact certified_payment_cannot_be_cancelled hquorum hbyz hhonest hcert hd hold hgc hov
        · rcases executeRecoveryDecisionFixed_cases hd with
            ⟨hs, _⟩ | ⟨reveal, _, _, happ | happ⟩ | ⟨_, _, _, _, hfence, _⟩
          · rw [hs]; exact hinv
          · exact cancelsRespect_append_confirmed hinv (applyOwnedTransferCertV3At_safety happ).1 hc
          · exact cancelsRespect_append_confirmed hinv (applyOwnedUnwrapCertV3At_safety happ).1 hc
          · exact absurd (by rw [hfence]; rfl) hc

/-- **A certified payment is never cancelled by another lock, over any trace (model):** from
    any state in which no cancelled fence already cancels another lock over `cert`'s inputs
    (for example a state with no fences), every state reachable by the fixed state machine
    keeps that property. -/
theorem traceFixed_certified_payment_never_cancelled
    {ctx : VerificationContext} {byzantine : List ValidatorId} {f : Nat}
    {cert : FastPayCertificateV3} {hc k : Nat}
    {s s' : LedgerState} {ops : List FastPayOp}
    (hquorum : 2 * ctx.quorum > ctx.committee.length + f)
    (hbyz : byzantine.length ≤ f)
    (hhonest : HonestVoteAttestLock ctx byzantine)
    (hcert : verifyCertificateV3 cert ctx hc = .ok k)
    (htrace : runTraceFixed ctx s ops = .ok s')
    (hinv : CancelsRespect cert s) :
    CancelsRespect cert s' := by
  induction ops generalizing s with
  | nil =>
    cases htrace
    exact hinv
  | cons op rest ih =>
    unfold runTraceFixed at htrace
    cases hstep : stepFixed ctx s op with
    | error e => simp [hstep, bind, Except.bind] at htrace
    | ok s1 =>
      simp only [hstep, bind, Except.bind] at htrace
      exact ih htrace (stepFixed_preserves_cancelsRespect hquorum hbyz hhonest hcert hstep hinv)

/-! ### The reviewer's timing attack, in the fixed model -/

/-- Shadow order B whose recovery window closes (102) before certified A (valid 100..110)
    can even be revealed (a reveal needs height > 110). -/
def orderBEarlyCore : OrderCore :=
  { domainId := 1
    recovery := { committeeEpoch := 7, validFromHeight := 100, expiresAtHeight := 101,
                  recoveryClosesAtHeight := 102 }
    payload := .transfer [{ id := obj1Id, version := 1 }]
      [{ owner := aliceId, value := 99, asset := nativeAssetId }] 1 2 }

def orderBEarly : FastPayOrderV3 := { core := orderBEarlyCore, lockId := orderBEarlyCore }

def signedOrderBEarly : SignedOrderV3 :=
  { order := orderBEarly, ownerPubkey := aliceId, ownerSig := aliceId * 100 + 2 }

/-- Counter-example (live model): B is cancelled at 102 and Bob's certified A can then never
    be revealed nor confirmed. This is the attack the reveal-overlap check alone missed. -/
theorem live_cross_lock_cancel_before_reveal_window :
    (∃ k, verifyCertificateV3 certA_subset1 fixtureCtx6 105 = .ok k) ∧
    ∃ s1 fenceB,
      executeRecoveryDecisionLive fixtureLedger
        { submittedAtHeight := 102, signedOrder := signedOrderBEarly } fixtureCtx6 102 = .ok (s1, fenceB) ∧
      fenceB.decision = .cancelled ∧
      recordRecoveryRevealLive s1 certA_subset1 fixtureCtx6 111 = .error .versionFenced ∧
      executeRecoveryDecisionLive s1
        { submittedAtHeight := 120, signedOrder := signedOrderA } fixtureCtx6 120 = .error .versionFenced := by
  refine ⟨⟨5, rfl⟩, _, _, rfl, rfl, rfl, rfl⟩

/-- Fixed model, no attestations: the shadow cancellation is refused for lack of a quorum. -/
theorem fixed_refuses_unattested_shadow_cancel :
    executeRecoveryDecisionFixed fixtureLedger
      { submittedAtHeight := 102, signedOrder := signedOrderBEarly } fixtureCtx6 102 =
      .error (.insufficientQuorum 0 5) := rfl

/-- **The reviewer's counter-example no longer holds (fixed model):** for any committee
    context in which `certA_subset1` is a valid quorum certificate and honest quorum
    intersection holds, no list of cancel attestations lets Alice cancel shadow order B. -/
theorem fixed_refuses_reviewer_cross_lock_cancel
    {ctx : VerificationContext} {byzantine : List ValidatorId} {f k : Nat}
    (hquorum : 2 * ctx.quorum > ctx.committee.length + f)
    (hbyz : byzantine.length ≤ f)
    (hhonest : HonestVoteAttestLock ctx byzantine)
    (hcertA : verifyCertificateV3 certA_subset1 ctx 105 = .ok k)
    (atts : List CancelAttestation) (s1 : LedgerState) (fenceB : VersionFenceV1) :
    executeRecoveryDecisionFixed fixtureLedger
      { submittedAtHeight := 102, signedOrder := signedOrderBEarly, cancelAttestations := atts }
      ctx 102 ≠ .ok (s1, fenceB) := by
  intro hdec
  have hnew : fenceB ∉ fixtureLedger.fences := by simp [fixtureLedger]
  rcases executeRecoveryDecisionFixed_cases hdec with
    ⟨_, hmem⟩ | ⟨reveal, hmem, _, _⟩ | ⟨_, _, _, _, hfence, _⟩
  · exact hnew hmem
  · simp [fixtureLedger] at hmem
  · have hfence' : fenceB = makeCancelledFence orderBEarly 102 := hfence
    have hcancel : fenceB.decision = .cancelled := by rw [hfence']; rfl
    have hov : inputsOverlap certA_subset1.order.inputs fenceB.inputs = true := by
      rw [hfence']; decide
    have hlock := certified_payment_cannot_be_cancelled hquorum hbyz hhonest hcertA hdec hnew hcancel hov
    rw [hfence'] at hlock
    exact absurd hlock (by decide)

/-! ### The assumptions are satisfiable together with a certificate and an honest cancel

A context in which honest validators voted only for order A (object 42) and attested only
the cancellation of order C (object 43). `HonestVoteAttestLock` holds with no faulty
validator, A's certificate verifies, and C's attested cancellation succeeds, so the theorems
above are not vacuous. -/

def orderCCore : OrderCore :=
  { domainId := 1
    recovery := { committeeEpoch := 7, validFromHeight := 100, expiresAtHeight := 101,
                  recoveryClosesAtHeight := 102 }
    payload := .transfer [{ id := 43, version := 1 }]
      [{ owner := aliceId, value := 49, asset := nativeAssetId }] 1 3 }

def orderC : FastPayOrderV3 := { core := orderCCore, lockId := orderCCore }

def witnessCtx : VerificationContext :=
  { fixtureCtx6 with
    verifyValidatorSig   := fun _ o _ => o == orderA
    verifyAttestationSig := fun _ lock inputs _ => lock == orderC.lockId && inputs == orderC.inputs }

def witnessLedger : LedgerState :=
  { fixtureLedger with
    ownedObjects := fixtureLedger.ownedObjects ++
      [{ id := 43, version := 1, owner := aliceId, value := 50, asset := nativeAssetId }] }

def witnessCancelC : RecoveryDecisionRequestV1 :=
  { submittedAtHeight := 102
    signedOrder := { order := orderC, ownerPubkey := aliceId, ownerSig := aliceId * 100 + 3 }
    cancelAttestations := [1, 2, 3, 4, 5].map fun v =>
      { validatorId := v, lockId := orderC.lockId, inputs := orderC.inputs, sig := 0 } }

theorem honest_vote_attest_lock_is_satisfiable :
    HonestVoteAttestLock witnessCtx [] ∧
    (∃ k, verifyCertificateV3 certA_subset1 witnessCtx 105 = .ok k) ∧
    ∃ s' fence,
      executeRecoveryDecisionFixed witnessLedger witnessCancelC witnessCtx 102 = .ok (s', fence) ∧
      fence.decision = .cancelled := by
  refine ⟨?_, ⟨5, rfl⟩, _, _, rfl, rfl⟩
  intro v o lock inputs s1 s2 _ _ hov hvote hatt
  have ho : o = orderA := by simpa [witnessCtx] using hvote
  have hi : inputs = orderC.inputs := by
    simp only [witnessCtx, Bool.and_eq_true, beq_iff_eq] at hatt
    exact hatt.2
  subst ho hi
  exact absurd hov (by decide)

end FastPayV3
