import FastPayV3.Types

namespace FastPayV3

/-! ### Helper Primitives -/

/-- Check policy validity (`FastPayRecoveryPolicyV1::validate`, `fastpay_recovery_types.rs`). -/
def validPolicy (p : RecoveryPolicyV1) : Bool :=
  p.activationHeight > 0 &&
  p.maxValidityBlocks > 0 &&
  p.maxRecoveryBlocks > 0

/-- Check order recovery window (`FastPayOrderRecoveryV1::validate`, `fastpay_recovery_types.rs`). -/
def validRecoveryMeta (r : RecoveryMeta) (p : RecoveryPolicyV1) : Bool :=
  validPolicy p &&
  r.committeeEpoch > 0 &&
  r.validFromHeight > 0 &&
  r.validFromHeight ≤ r.expiresAtHeight &&
  r.expiresAtHeight < r.recoveryClosesAtHeight &&
  r.expiresAtHeight - r.validFromHeight ≤ p.maxValidityBlocks &&
  r.recoveryClosesAtHeight - r.expiresAtHeight ≤ p.maxRecoveryBlocks

/-- Check recovery domain, epoch, lock_id, and validity window
    (`validate_fastpay_v3_recovery`, `owned_transfer_recovery.rs`). -/
def validateFastPayV3Recovery
    (order : FastPayOrderV3)
    (ctx : VerificationContext)
    (currentHeight : Nat)
    : Except OwnedTransferError Unit :=
  if order.core.domainId != ctx.expectedDomain
      || currentHeight < ctx.policy.activationHeight
      || order.recovery.committeeEpoch != ctx.committeeEpoch
      || order.lockId != expectedLockId order
      || !validRecoveryMeta order.recovery ctx.policy
  then .error .invalidRecovery
  else if currentHeight < order.recovery.validFromHeight then .error .notYetValid
  else if currentHeight > order.recovery.expiresAtHeight then .error .expired
  else .ok ()

/-- Check if a list of validator IDs contains duplicates. -/
def hasDupValidatorIds : List ValidatorId → Bool
  | [] => false
  | v :: rest => rest.contains v || hasDupValidatorIds rest

/-- Verify validator votes (`validate_commitment_shape` + `verify_fastpay_votes_v3`,
    `owned_transfer_recovery.rs`). -/
def verifyVotesAux
    (ctx : VerificationContext)
    (order : FastPayOrderV3)
    : List Vote → Nat → Except OwnedTransferError Nat
  | [], acc => .ok acc
  | v :: rest, acc =>
    if !ctx.committee.contains v.validatorId then .error .invalidRecovery
    else if ctx.verifyValidatorSig v.validatorId order v.sig then
      verifyVotesAux ctx order rest (acc + 1)
    else
      verifyVotesAux ctx order rest acc

def verifyVotesV3
    (ctx : VerificationContext)
    (order : FastPayOrderV3)
    (votes : List Vote)
    : Except OwnedTransferError Nat :=
  if votes.isEmpty then .error .invalidRecovery
  else if hasDupValidatorIds (votes.map (·.validatorId)) then .error .invalidRecovery
  else verifyVotesAux ctx order votes 0

/-- Verify a v3 certificate (`verify_owned_{transfer,unwrap}_certificate_v3`,
    `owned_transfer_recovery.rs`). -/
def verifyCertificateV3
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (currentHeight : Nat)
    : Except OwnedTransferError Nat := do
  validateFastPayV3Recovery cert.order ctx currentHeight
  if !ctx.verifyOwnerSig cert.ownerPubkey cert.order cert.ownerSig then
    .error .ownerAuthFailed
  else
    let valid ← verifyVotesV3 ctx cert.order cert.votes
    if valid < ctx.quorum then
      .error (.insufficientQuorum valid ctx.quorum)
    else
      .ok valid

/-- Check owned-object capacity (`ensure_owned_object_capacity`, `owned_transfer.rs`). -/
def ensureOwnedObjectCapacity
    (current consumed created maxCap : Nat)
    : Except OwnedTransferError Unit :=
  if created ≤ consumed then .ok ()
  else if current + (created - consumed) > maxCap then .error .resourceLimitExceeded
  else .ok ()

/-- Check fence capacity (`ensure_fastpay_fence_capacity`, `owned_transfer_recovery.rs`). -/
def ensureFenceCapacity (s : LedgerState) (ctx : VerificationContext) : Except OwnedTransferError Unit :=
  if s.fences.length ≥ ctx.maxVersionFences then .error .resourceLimitExceeded
  else .ok ()

/-- Check whether a single `(id, version)` is fenced in `s`. -/
def isRefFenced (s : LedgerState) (ref : OwnedObjectRef) : Bool :=
  s.fences.any fun fence =>
    fence.inputs.any fun f => f.id == ref.id && f.version == ref.version

/-- Reject if any input `(id, version)` is already fenced
    (`ensure_fastpay_inputs_unfenced`, `owned_transfer_recovery.rs`). -/
def ensureInputsUnfenced
    (s : LedgerState)
    (inputs : List OwnedObjectRef)
    : Except OwnedTransferError Unit :=
  if inputs.any (isRefFenced s) then .error .versionFenced
  else .ok ()

/-- Compute `next_versions` (`next_fastpay_versions`, `owned_transfer_recovery.rs`). -/
def nextVersions (inputs : List OwnedObjectRef) : List OwnedObjectRef :=
  inputs.map fun r => { r with version := r.version + 1 }

/-- Debit an account in the account lane. -/
def debitAccount : List AccountEntry → AddrId → Nat → Except OwnedTransferError (List AccountEntry)
  | [], _, _ => .error .unknownInput
  | a :: rest, addr, amt =>
    if a.addr == addr then
      if a.balance < amt then .error .notConserved
      else .ok ({ a with balance := a.balance - amt } :: rest)
    else do
      let rest' ← debitAccount rest addr amt
      .ok (a :: rest')

/-- Credit an account in the account lane (creating it if absent, matching `ensure_account`). -/
def creditAccount : List AccountEntry → AddrId → Nat → List AccountEntry
  | [], addr, amt => [{ addr := addr, balance := amt }]
  | a :: rest, addr, amt =>
    if a.addr == addr then { a with balance := a.balance + amt } :: rest
    else a :: creditAccount rest addr amt

/-- Extract the first owned object matching `oid`, returning `(found, remaining)`. -/
def extractObject : List OwnedObject → ObjectId → Option (OwnedObject × List OwnedObject)
  | [], _ => none
  | o :: rest, oid =>
    if o.id == oid then some (o, rest)
    else match extractObject rest oid with
      | none => none
      | some (found, rest') => some (found, o :: rest')

/-- Consume input objects one by one, validating uniqueness, existence, version,
    ownership, and single-asset consistency (`prepare_owned_{transfer,unwrap}`). -/
def consumeInputs
    (objs : List OwnedObject)
    (inputs : List OwnedObjectRef)
    (owner : OwnerId)
    (expectedAsset : Option AssetId)
    : Except OwnedTransferError (List OwnedObject × Nat × AssetId) :=
  match inputs with
  | [] => .error .emptyInputs
  | [ref] => do
    let (obj, rem) ← match extractObject objs ref.id with
      | some pair => .ok pair
      | none => .error .unknownInput
    if obj.version != ref.version then .error .versionMismatch
    else if obj.owner != owner then .error .notOwner
    else match expectedAsset with
      | some a =>
        if obj.asset != a then .error .mixedAssets
        else .ok (rem, obj.value, obj.asset)
      | none => .ok (rem, obj.value, obj.asset)
  | ref :: rest => do
    if rest.any (fun r => r.id == ref.id) then .error .duplicateInput
    else
      let (obj, rem) ← match extractObject objs ref.id with
        | some pair => .ok pair
        | none => .error .unknownInput
      if obj.version != ref.version then .error .versionMismatch
      else if obj.owner != owner then .error .notOwner
      else
        let asset ← match expectedAsset with
          | some a =>
            if obj.asset != a then .error .mixedAssets
            else .ok a
          | none => .ok obj.asset
        let (rem', restVal, _) ← consumeInputs rem rest owner (some asset)
        .ok (rem', obj.value + restVal, asset)

/-- Pruning raises the global floor past each retired input. The same maximum
    over retained inputs is local to the new object's ID. As elsewhere in this
    model, Nat represents the non-overflowing path of Rust checked arithmetic. -/
def aboveInputs (floor : Nat) : List OwnedObjectRef → Nat
  | [] => floor
  | i :: rest => max (i.version + 1) (aboveInputs floor rest)

theorem aboveInputs_strict {i : OwnedObjectRef} {inputs : List OwnedObjectRef}
    (floor : Nat) (h : i ∈ inputs) : i.version < aboveInputs floor inputs := by
  induction inputs with
  | nil => cases h
  | cons j rest ih =>
    rw [aboveInputs]
    rcases List.mem_cons.mp h with rfl | hm
    · exact Nat.le_max_left _ _
    · exact Nat.lt_of_lt_of_le (ih hm) (Nat.le_max_right _ _)

/-- `fastpay_object_mint_version` in owned_transfer.rs. -/
def mintVersion (s : LedgerState) (id : ObjectId) : Nat :=
  match s.mintFloor with
  | none => 1
  | some floor => aboveInputs floor ((s.fences.flatMap (·.inputs)).filter (·.id == id))

theorem mintVersion_above_retained {s : LedgerState} {floor : Nat}
    (active : s.mintFloor = some floor) {i : OwnedObjectRef}
    (h : i ∈ s.fences.flatMap (·.inputs)) : i.version < mintVersion s i.id := by
  rw [mintVersion, active]
  exact aboveInputs_strict _ (List.mem_filter.mpr ⟨h, by simp⟩)

theorem mintVersion_above_retired {s : LedgerState} {floor : Nat}
    {retired : List OwnedObjectRef} (hfloor : s.mintFloor = some (aboveInputs floor retired))
    {i : OwnedObjectRef} (h : i ∈ retired) (id : ObjectId) : i.version < mintVersion s id := by
  have bound (n : Nat) (xs : List OwnedObjectRef) : n ≤ aboveInputs n xs := by
    induction xs with
    | nil => exact Nat.le_refl _
    | cons j rest ih => exact Nat.le_trans ih (Nat.le_max_right _ _)
  rw [mintVersion, hfloor]
  exact Nat.lt_of_lt_of_le (aboveInputs_strict floor h) (bound _ _)

/-- Build validated output objects for a transfer, rejecting zero values,
    mixed assets, and output ID collisions (`owned_transfer.rs`). -/
def buildOutputsAux (versionFor : ObjectId → Nat)
    (ctx : VerificationContext)
    (existingIds : List ObjectId)
    (owner : OwnerId)
    (nonce : Nat)
    (asset : AssetId)
    (idx : Nat)
    (seenOutIds : List ObjectId)
    : List OwnedOutputSpec → Except OwnedTransferError (List OwnedObject)
  | [] => .ok []
  | spec :: rest =>
    if spec.asset != asset then .error .mixedAssets
    else if spec.value == 0 then .error .notConserved
    else
      let oid := ctx.deriveOutputId owner nonce idx spec
      if existingIds.contains oid || seenOutIds.contains oid then
        .error .duplicateOutput
      else do
        let tail ← buildOutputsAux versionFor ctx existingIds owner nonce asset (idx + 1) (oid :: seenOutIds) rest
        .ok ({ id := oid, version := versionFor oid, owner := spec.owner, value := spec.value, asset := spec.asset } :: tail)

/-- Advance the version of each input object in place by `+1`
    (`owned_transfer_recovery.rs`). -/
def advanceObjectVersions (objs : List OwnedObject) (inputs : List OwnedObjectRef) : List OwnedObject :=
  objs.map fun o =>
    if inputs.any (fun r => r.id == o.id && r.version == o.version) then
      { o with version := o.version + 1 }
    else o

/-- Generic list deduplication by key. -/
def dedupBy {α β : Type} [DecidableEq β] (key : α → β) : List α → List α
  | [] => []
  | a :: rest =>
    let tail := dedupBy key rest
    if tail.any (fun x => key x == key a) then tail else a :: tail

/-! ### Core Owned-Object Settlement Operations -/

/-- `wrap_to_owned` (`owned_transfer.rs`): debit native account balance
    and mint a fresh owned object of equal value. -/
def wrapToOwned
    (s : LedgerState)
    (fromAddr : AddrId)
    (owner : OwnerId)
    (amount : Nat)
    (asset : AssetId)
    (objectId : ObjectId)
    (ctx : VerificationContext)
    : Except OwnedTransferError (LedgerState × OwnedObject) :=
  if asset != nativeAssetId then .error .unsupportedAsset
  else if amount == 0 then .error .notConserved
  else if s.ownedObjects.any (fun o => o.id == objectId) then .error .duplicateOutput
  else do
    ensureOwnedObjectCapacity s.ownedObjects.length 0 1 ctx.maxOwnedObjects
    let accounts' ← debitAccount s.accounts fromAddr amount
    let obj : OwnedObject :=
      { id := objectId, version := mintVersion s objectId, owner := owner, value := amount, asset := asset }
    .ok ({ s with accounts := accounts', ownedObjects := s.ownedObjects ++ [obj] }, obj)

/-- `apply_owned_transfer` (`owned_transfer.rs`). -/
def applyOwnedTransfer
    (s : LedgerState)
    (inputs : List OwnedObjectRef)
    (outputs : List OwnedOutputSpec)
    (fee : Nat)
    (nonce : Nat)
    (owner : OwnerId)
    (ctx : VerificationContext)
    : Except OwnedTransferError (LedgerState × List OwnedObject) :=
  if inputs.isEmpty then .error .emptyInputs
  else if outputs.isEmpty then .error .emptyOutputs
  else do
    ensureOwnedObjectCapacity s.ownedObjects.length inputs.length outputs.length ctx.maxOwnedObjects
    let (rem, inputValue, asset) ← consumeInputs s.ownedObjects inputs owner none
    let existingIds := s.ownedObjects.map (·.id)
    let created ← buildOutputsAux (mintVersion s) ctx existingIds owner nonce asset 0 [] outputs
    let outputValue := sumOutputs outputs
    if outputValue + fee != inputValue then .error .notConserved
    else
      .ok ({ s with ownedObjects := rem ++ created, burnedFees := s.burnedFees + fee }, created)

/-- `apply_owned_unwrap` (`owned_transfer.rs`). -/
def applyOwnedUnwrap
    (s : LedgerState)
    (inputs : List OwnedObjectRef)
    (toAddr : AddrId)
    (amount : Nat)
    (asset : AssetId)
    (fee : Nat)
    (nonce : Nat)
    (owner : OwnerId)
    (ctx : VerificationContext)
    : Except OwnedTransferError (LedgerState × Option OwnedObject) :=
  if inputs.isEmpty then .error .emptyInputs
  else if amount == 0 then .error .notConserved
  else if asset != nativeAssetId then .error .unsupportedAsset
  else do
    let (rem, inputValue, _) ← consumeInputs s.ownedObjects inputs owner (some asset)
    let required := amount + fee
    if inputValue < required then .error .notConserved
    else
      let change := inputValue - required
      let createdCount := if change > 0 then 1 else 0
      ensureOwnedObjectCapacity s.ownedObjects.length inputs.length createdCount ctx.maxOwnedObjects
      let existingIds := s.ownedObjects.map (·.id)
      let changeObj ←
        if change > 0 then
          let spec : OwnedOutputSpec := { owner := owner, value := change, asset := asset }
          let cid := ctx.deriveOutputId owner nonce 0 spec
          if existingIds.contains cid then .error .duplicateOutput
          else .ok (some { id := cid, version := mintVersion s cid, owner := owner, value := change, asset := asset })
        else .ok none
      let accounts' := creditAccount s.accounts toAddr amount
      let owned' := match changeObj with
        | some obj => rem ++ [obj]
        | none => rem
      .ok ({ s with accounts := accounts', ownedObjects := owned', burnedFees := s.burnedFees + fee }, changeObj)

/-- Construct a `Confirmed` fence (`{transfer,unwrap}_confirmed_fence`,
    `owned_transfer_recovery.rs`). -/
def makeConfirmedFence
    (cert : FastPayCertificateV3)
    (decisionHeight : Nat)
    (origin : FenceOriginV1)
    : VersionFenceV1 :=
  { operation       := cert.order.operation
    origin          := origin
    committeeEpoch  := cert.order.recovery.committeeEpoch
    lockId          := cert.order.lockId
    inputs          := cert.order.inputs
    decision        := .confirmed (orderDigest cert.order) (certificateDigest cert)
    certificate     := some cert
    decidedAtHeight := decisionHeight
    nextVersions    := nextVersions cert.order.inputs }

/-- Construct a `Cancelled` fence (`owned_transfer_recovery.rs`). -/
def makeCancelledFence
    (order : FastPayOrderV3)
    (decisionHeight : Nat)
    : VersionFenceV1 :=
  { operation       := order.operation
    origin          := .orderedRecovery
    committeeEpoch  := order.recovery.committeeEpoch
    lockId          := order.lockId
    inputs          := order.inputs
    decision        := .cancelled
    certificate     := none
    decidedAtHeight := decisionHeight
    nextVersions    := nextVersions order.inputs }

/-- Apply a certified v3 transfer at an explicit decision height & origin
    (`apply_owned_transfer_certificate_v3_at_decision`, `owned_transfer_recovery.rs`). -/
def applyOwnedTransferCertV3At
    (s : LedgerState)
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (verificationHeight : Nat)
    (decisionHeight : Nat)
    (origin : FenceOriginV1)
    : Except OwnedTransferError (LedgerState × VersionFenceV1) := do
  match cert.order.core.payload with
  | .transfer inputs outputs fee nonce =>
    let _ ← verifyCertificateV3 cert ctx verificationHeight
    ensureInputsUnfenced s inputs
    ensureFenceCapacity s ctx
    let (s', _) ← applyOwnedTransfer s inputs outputs fee nonce cert.ownerPubkey ctx
    let fence := makeConfirmedFence cert decisionHeight origin
    .ok ({ s' with fences := s'.fences ++ [fence] }, fence)
  | .unwrap .. => .error .invalidRecovery

/-- Direct consensusless transfer certificate application
    (`apply_owned_transfer_certificate_v3`, `owned_transfer_recovery.rs`). -/
def applyOwnedTransferCertV3
    (s : LedgerState)
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (verificationHeight : Nat)
    : Except OwnedTransferError (LedgerState × VersionFenceV1) :=
  applyOwnedTransferCertV3At s cert ctx verificationHeight
    cert.order.recovery.validFromHeight .consensusless

/-- Apply a certified v3 unwrap at an explicit decision height & origin
    (`apply_owned_unwrap_certificate_v3_at_decision`, `owned_transfer_recovery.rs`). -/
def applyOwnedUnwrapCertV3At
    (s : LedgerState)
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (verificationHeight : Nat)
    (decisionHeight : Nat)
    (origin : FenceOriginV1)
    : Except OwnedTransferError (LedgerState × VersionFenceV1) := do
  match cert.order.core.payload with
  | .unwrap inputs toAddr amount asset fee nonce =>
    let _ ← verifyCertificateV3 cert ctx verificationHeight
    ensureInputsUnfenced s inputs
    ensureFenceCapacity s ctx
    let (s', _) ← applyOwnedUnwrap s inputs toAddr amount asset fee nonce cert.ownerPubkey ctx
    let fence := makeConfirmedFence cert decisionHeight origin
    .ok ({ s' with fences := s'.fences ++ [fence] }, fence)
  | .transfer .. => .error .invalidRecovery

/-- Direct consensusless unwrap certificate application
    (`apply_owned_unwrap_certificate_v3`, `owned_transfer_recovery.rs`). -/
def applyOwnedUnwrapCertV3
    (s : LedgerState)
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (verificationHeight : Nat)
    : Except OwnedTransferError (LedgerState × VersionFenceV1) :=
  applyOwnedUnwrapCertV3At s cert ctx verificationHeight
    cert.order.recovery.validFromHeight .consensusless

/-- Validate owner admission of a signed v3 order (`validate_owned_{transfer,unwrap}_v3_admission`,
    `owned_transfer_recovery.rs`). -/
def validateOrderV3Admission
    (s : LedgerState)
    (signed : SignedOrderV3)
    (ctx : VerificationContext)
    (currentHeight : Nat)
    : Except OwnedTransferError Unit := do
  validateFastPayV3Recovery signed.order ctx currentHeight
  if !ctx.verifyOwnerSig signed.ownerPubkey signed.order signed.ownerSig then
    .error .ownerAuthFailed
  else
    match signed.order.core.payload with
    | .transfer inputs outputs fee nonce =>
      let _ ← applyOwnedTransfer s inputs outputs fee nonce signed.ownerPubkey ctx
      .ok ()
    | .unwrap inputs toAddr amount asset fee nonce =>
      let _ ← applyOwnedUnwrap s inputs toAddr amount asset fee nonce signed.ownerPubkey ctx
      .ok ()

/-! ### LIVE Recovery State Machine (historical rules, before recovery v2 activation)

Hand-written model (not checked against Rust) of `record_fastpay_recovery_reveal_v1` and
`execute_fastpay_recovery_decision_v1` in `crates/execution/src/owned_transfer_recovery.rs`
as of `main` at commit `cade001b2`; this PR keeps those two functions unchanged and runs
them before `fastpay_recovery_v2_activation_height`. -/

/-- Hand-written model (not checked against Rust) of `record_fastpay_recovery_reveal_v1`:
    - the capacity check runs before deduplication;
    - deduplication is keyed only on `certificate_digest`, not on `(lock_id, order_digest)`. -/
def recordRecoveryRevealLive
    (s : LedgerState)
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (currentHeight : Nat)
    : Except OwnedTransferError (LedgerState × RecoveryRevealV1) :=
  let recMeta := cert.order.recovery
  if currentHeight ≤ recMeta.expiresAtHeight then .error .notYetValid
  else if currentHeight ≥ recMeta.recoveryClosesAtHeight then .error .expired
  else do
    ensureInputsUnfenced s cert.order.inputs
    if s.reveals.length ≥ ctx.maxRecoveryReveals then .error .resourceLimitExceeded
    else
      let _ ← verifyCertificateV3 cert ctx recMeta.expiresAtHeight
      let oDigest := orderDigest cert.order
      let cDigest := certificateDigest cert
      match s.reveals.find? (fun existing => existing.certificateDigest == cDigest) with
      | some existing => .ok (s, existing)
      | none =>
        let reveal : RecoveryRevealV1 :=
          { lockId            := cert.order.lockId
            orderDigest       := oDigest
            certificateDigest := cDigest
            revealedAtHeight  := currentHeight
            certificate       := cert }
        .ok ({ s with reveals := s.reveals ++ [reveal] }, reveal)

/-- Hand-written model (not checked against Rust) of `execute_fastpay_recovery_decision_v1`:
    - the idempotent fence return runs before any request authentication;
    - reveals are filtered only by `reveal.lock_id == lock_id`;
    - reveals are deduplicated by `certificate_digest`, and more than one is `.invalidRecovery`;
    - a cancellation needs no validator evidence. -/
def executeRecoveryDecisionLive
    (s : LedgerState)
    (req : RecoveryDecisionRequestV1)
    (ctx : VerificationContext)
    (currentHeight : Nat)
    : Except OwnedTransferError (LedgerState × VersionFenceV1) :=
  let order := req.signedOrder.order
  let inputs := order.inputs
  if req.submittedAtHeight == 0 || inputs.isEmpty then .error .invalidRecovery
  else if req.submittedAtHeight != currentHeight
       || currentHeight < order.recovery.recoveryClosesAtHeight then .error .notYetValid
  else
    match s.fences.find? (fun f => f.lockId == order.lockId && f.inputs == inputs) with
    | some existing => .ok (s, existing)
    | none => do
      ensureInputsUnfenced s inputs
      ensureFenceCapacity s ctx
      let filtered := s.reveals.filter (fun r => r.lockId == order.lockId)
      let revealed := dedupBy (·.certificateDigest) filtered
      if revealed.length > 1 then .error .invalidRecovery
      else match revealed with
        | [reveal] =>
          if reveal.orderDigest != orderDigest order
              || reveal.certificate.order.operation != order.operation
              || reveal.certificate.order.inputs != inputs then
            .error .invalidRecovery
          else
            let verHeight := reveal.certificate.order.recovery.expiresAtHeight
            match reveal.certificate.order.core.payload with
            | .transfer .. =>
              applyOwnedTransferCertV3At s reveal.certificate ctx verHeight currentHeight .orderedRecovery
            | .unwrap .. =>
              applyOwnedUnwrapCertV3At s reveal.certificate ctx verHeight currentHeight .orderedRecovery
        | [] => do
          validateOrderV3Admission s req.signedOrder ctx order.recovery.expiresAtHeight
          let fence := makeCancelledFence order currentHeight
          let owned' := advanceObjectVersions s.ownedObjects inputs
          .ok ({ s with ownedObjects := owned', fences := s.fences ++ [fence] }, fence)
        | _ => .error .invalidRecovery

/-! ### FIXED Recovery State Machine (recovery v2)

Hand-written model (not checked against Rust) of `record_fastpay_recovery_reveal_v2` and
`execute_fastpay_recovery_decision_v2` in `crates/execution/src/owned_transfer_recovery.rs`
(PR #366). Not modelled: the input-count cap, the per-committee domain and epoch fields of an
attestation, and the choice of the attesting committee (`fastpay_cancel_relevant_committees`);
the model has one committee, the context's. -/

/-- Whether two input reference lists share any `(id, version)`. -/
def inputsOverlap (xs ys : List OwnedObjectRef) : Bool :=
  xs.any fun x => ys.any fun y => x.id == y.id && x.version == y.version

/-- Whether any reveal in `s.reveals` touches any input `(id, version)` in `inputs`
    (`reveals_overlap_inputs`). -/
def anyRevealOverlapsInputs (s : LedgerState) (inputs : List OwnedObjectRef) : Bool :=
  s.reveals.any fun r => inputsOverlap r.certificate.order.inputs inputs

/-- `verify_fastpay_cancel_attestations_v1` for the one relevant committee (the context's):
    at least `quorum` attestations, from distinct members, each for exactly this order's lock
    id and inputs, each with a valid signature. Any bad attestation fails the request. -/
def verifyCancelAttestations
    (ctx : VerificationContext)
    (order : FastPayOrderV3)
    (atts : List CancelAttestation)
    : Except OwnedTransferError Unit :=
  if atts.length < ctx.quorum then .error (.insufficientQuorum atts.length ctx.quorum)
  else if hasDupValidatorIds (atts.map (·.validatorId)) then .error .invalidRecovery
  else if atts.all (fun a =>
      ctx.committee.contains a.validatorId && a.lockId == order.lockId &&
      a.inputs == order.inputs && ctx.verifyAttestationSig a.validatorId a.lockId a.inputs a.sig)
  then .ok ()
  else .error .invalidRecovery

/-- `fastpay_replay_owner_matches`: an idempotent replay answers only the fence's owner — the
    certificate's owner key (confirmed), or the key that owns every advanced object (cancelled). -/
def replayOwnerMatches (s : LedgerState) (fence : VersionFenceV1) (owner : OwnerId) : Bool :=
  match fence.decision with
  | .confirmed _ _ =>
    match fence.certificate with
    | some cert => cert.ownerPubkey == owner
    | none => false
  | .cancelled =>
    !fence.nextVersions.isEmpty &&
    fence.nextVersions.all fun n =>
      s.ownedObjects.any fun o => o.id == n.id && o.version == n.version && o.owner == owner

/-- Model of `record_fastpay_recovery_reveal_v2`: window, fences, then one lookup of an
    existing reveal with the same `(lock_id, order_digest)`; a new reveal at a full table is
    refused before the certificate is verified; a duplicate is verified and then returns the
    existing reveal unchanged. -/
def recordRecoveryRevealFixed
    (s : LedgerState)
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (currentHeight : Nat)
    : Except OwnedTransferError (LedgerState × RecoveryRevealV1) :=
  let recMeta := cert.order.recovery
  if currentHeight ≤ recMeta.expiresAtHeight then .error .notYetValid
  else if currentHeight ≥ recMeta.recoveryClosesAtHeight then .error .expired
  else do
    ensureInputsUnfenced s cert.order.inputs
    let oDigest := orderDigest cert.order
    let existing := s.reveals.find? (fun e => e.lockId == cert.order.lockId && e.orderDigest == oDigest)
    if existing.isNone && s.reveals.length ≥ ctx.maxRecoveryReveals then .error .resourceLimitExceeded
    else do
      let _ ← verifyCertificateV3 cert ctx recMeta.expiresAtHeight
      match existing with
      | some e => .ok (s, e)
      | none =>
        let reveal : RecoveryRevealV1 :=
          { lockId            := cert.order.lockId
            orderDigest       := oDigest
            certificateDigest := certificateDigest cert
            revealedAtHeight  := currentHeight
            certificate       := cert }
        .ok ({ s with reveals := s.reveals ++ [reveal] }, reveal)

/-- Additional admission rules for record_fastpay_recovery_reveal_v2_with_pricing.
    Error precedence and signature work are abstracted away. -/
def currentInputs (s : LedgerState) (cert : FastPayCertificateV3) : Bool :=
  cert.order.inputs.all fun i =>
    s.ownedObjects.any fun o => o.id == i.id && o.version == i.version

def duplicateReveal (s : LedgerState) (cert : FastPayCertificateV3) : Bool :=
  s.reveals.any fun r =>
    r.lockId == cert.order.lockId && r.orderDigest == orderDigest cert.order

def recordRecoveryRevealWithRules (pricing : Bool) (s : LedgerState)
    (cert : FastPayCertificateV3) (ctx : VerificationContext) (height : Nat) :
    Except OwnedTransferError (LedgerState × RecoveryRevealV1) :=
  if s.mintFloor.isSome && !currentInputs s cert then .error .versionMismatch
  else if pricing && duplicateReveal s cert then .error .invalidRecovery
  else recordRecoveryRevealFixed s cert ctx height

theorem admitted_reveal_guards {pricing : Bool} {s : LedgerState}
    {cert : FastPayCertificateV3} {ctx : VerificationContext} {height : Nat} {result}
    (h : recordRecoveryRevealWithRules pricing s cert ctx height = .ok result) :
    (s.mintFloor.isSome → currentInputs s cert) ∧
    (pricing → duplicateReveal s cert = false) ∧
    recordRecoveryRevealFixed s cert ctx height = .ok result := by
  unfold recordRecoveryRevealWithRules at h
  split at h
  · cases h
  next input =>
    split at h
    · cases h
    next fresh =>
      simp at input fresh
      exact ⟨input, fresh, h⟩

/-- Model of `execute_fastpay_recovery_decision_v2`:
    1. Authenticates the request (recovery fields, owner signature) before any lookup.
    2. Answers an idempotent replay only for the fence's owner (`replayOwnerMatches`), and
       confirms a revealed certificate only for a request signed by its owner key.
    3. Deduplicates reveals for `lock_id` by `order_digest`.
    4. Cancels only if no reveal spends an input and a quorum of cancel attestations for this
       order's lock id and inputs verifies (`verifyCancelAttestations`). -/
def executeRecoveryDecisionFixed
    (s : LedgerState)
    (req : RecoveryDecisionRequestV1)
    (ctx : VerificationContext)
    (currentHeight : Nat)
    : Except OwnedTransferError (LedgerState × VersionFenceV1) :=
  let order := req.signedOrder.order
  let inputs := order.inputs
  if req.submittedAtHeight == 0 || inputs.isEmpty then .error .invalidRecovery
  else if req.submittedAtHeight != currentHeight
       || currentHeight < order.recovery.recoveryClosesAtHeight then .error .notYetValid
  else do
    validateFastPayV3Recovery order ctx order.recovery.expiresAtHeight
    if !ctx.verifyOwnerSig req.signedOrder.ownerPubkey order req.signedOrder.ownerSig then
      .error .ownerAuthFailed
    else
      match s.fences.find? (fun f => f.lockId == order.lockId && f.inputs == inputs) with
      | some existing =>
        if replayOwnerMatches s existing req.signedOrder.ownerPubkey then .ok (s, existing)
        else .error .ownerAuthFailed
      | none => do
        ensureInputsUnfenced s inputs
        ensureFenceCapacity s ctx
        let filtered := s.reveals.filter (fun r => r.lockId == order.lockId)
        let revealed := dedupBy (·.orderDigest) filtered
        if revealed.length > 1 then .error .invalidRecovery
        else match revealed with
          | [reveal] =>
            if reveal.orderDigest != orderDigest order
                || reveal.certificate.order.operation != order.operation
                || reveal.certificate.order.inputs != inputs then
              .error .invalidRecovery
            else if reveal.certificate.ownerPubkey != req.signedOrder.ownerPubkey then
              .error .ownerAuthFailed
            else
              let verHeight := reveal.certificate.order.recovery.expiresAtHeight
              match reveal.certificate.order.core.payload with
              | .transfer .. =>
                applyOwnedTransferCertV3At s reveal.certificate ctx verHeight currentHeight .orderedRecovery
              | .unwrap .. =>
                applyOwnedUnwrapCertV3At s reveal.certificate ctx verHeight currentHeight .orderedRecovery
          | [] =>
            if anyRevealOverlapsInputs s inputs then .error .invalidRecovery
            else do
              validateOrderV3Admission s req.signedOrder ctx order.recovery.expiresAtHeight
              verifyCancelAttestations ctx order req.cancelAttestations
              let fence := makeCancelledFence order currentHeight
              let owned' := advanceObjectVersions s.ownedObjects inputs
              .ok ({ s with ownedObjects := owned', fences := s.fences ++ [fence] }, fence)
          | _ => .error .invalidRecovery

/-! ### Unified Step Relation for the Fixed State Machine -/

/-- All protocol operations in the Fixed FastPay v3 state machine. -/
inductive FastPayOp where
  | wrap (fromAddr : AddrId) (owner : OwnerId) (amount : Nat) (asset : AssetId) (objectId : ObjectId)
  | transferCert (cert : FastPayCertificateV3) (verificationHeight : Nat)
  | unwrapCert (cert : FastPayCertificateV3) (verificationHeight : Nat)
  | recoveryReveal (cert : FastPayCertificateV3) (currentHeight : Nat)
  | recoveryDecision (req : RecoveryDecisionRequestV1) (currentHeight : Nat)
  deriving Repr

/-- Single-step execution of the Fixed FastPay v3 state machine. -/
def stepFixed (ctx : VerificationContext) (s : LedgerState) : FastPayOp → Except OwnedTransferError LedgerState
  | .wrap fromAddr owner amount asset objectId =>
    (wrapToOwned s fromAddr owner amount asset objectId ctx).map Prod.fst
  | .transferCert cert h =>
    (applyOwnedTransferCertV3 s cert ctx h).map Prod.fst
  | .unwrapCert cert h =>
    (applyOwnedUnwrapCertV3 s cert ctx h).map Prod.fst
  | .recoveryReveal cert h =>
    (recordRecoveryRevealFixed s cert ctx h).map Prod.fst
  | .recoveryDecision req h =>
    (executeRecoveryDecisionFixed s req ctx h).map Prod.fst

/-- Multi-step execution of a trace of operations. -/
def runTraceFixed (ctx : VerificationContext) (s : LedgerState) : List FastPayOp → Except OwnedTransferError LedgerState
  | [] => .ok s
  | op :: rest => do
    let s' ← stepFixed ctx s op
    runTraceFixed ctx s' rest

end FastPayV3
