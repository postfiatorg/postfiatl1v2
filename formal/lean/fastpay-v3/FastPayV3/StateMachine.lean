import FastPayV3.Types

namespace FastPayV3

/-! ### Helper Primitives -/

/-- Check policy validity (`FastPayRecoveryPolicyV1::validate`, `fastpay_recovery_types.rs:98`). -/
def validPolicy (p : RecoveryPolicyV1) : Bool :=
  p.activationHeight > 0 &&
  p.maxValidityBlocks > 0 &&
  p.maxRecoveryBlocks > 0

/-- Check order recovery window (`FastPayOrderRecoveryV1::validate`, `fastpay_recovery_types.rs:398`). -/
def validRecoveryMeta (r : RecoveryMeta) (p : RecoveryPolicyV1) : Bool :=
  validPolicy p &&
  r.committeeEpoch > 0 &&
  r.validFromHeight > 0 &&
  r.validFromHeight ≤ r.expiresAtHeight &&
  r.expiresAtHeight < r.recoveryClosesAtHeight &&
  r.expiresAtHeight - r.validFromHeight ≤ p.maxValidityBlocks &&
  r.recoveryClosesAtHeight - r.expiresAtHeight ≤ p.maxRecoveryBlocks

/-- Check recovery domain, epoch, lock_id, and validity window
    (`validate_fastpay_v3_recovery`, `owned_transfer_recovery.rs:147-173`). -/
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
    `owned_transfer_recovery.rs:223-262`). -/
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
    `owned_transfer_recovery.rs:334-434`). -/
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

/-- Check owned-object capacity (`ensure_owned_object_capacity`, `owned_transfer.rs:50-66`). -/
def ensureOwnedObjectCapacity
    (current consumed created maxCap : Nat)
    : Except OwnedTransferError Unit :=
  if created ≤ consumed then .ok ()
  else if current + (created - consumed) > maxCap then .error .resourceLimitExceeded
  else .ok ()

/-- Check fence capacity (`ensure_fastpay_fence_capacity`, `owned_transfer_recovery.rs:576-581`). -/
def ensureFenceCapacity (s : LedgerState) (ctx : VerificationContext) : Except OwnedTransferError Unit :=
  if s.fences.length ≥ ctx.maxVersionFences then .error .resourceLimitExceeded
  else .ok ()

/-- Check whether a single `(id, version)` is fenced in `s`. -/
def isRefFenced (s : LedgerState) (ref : OwnedObjectRef) : Bool :=
  s.fences.any fun fence =>
    fence.inputs.any fun f => f.id == ref.id && f.version == ref.version

/-- Reject if any input `(id, version)` is already fenced
    (`ensure_fastpay_inputs_unfenced`, `owned_transfer_recovery.rs:583-598`). -/
def ensureInputsUnfenced
    (s : LedgerState)
    (inputs : List OwnedObjectRef)
    : Except OwnedTransferError Unit :=
  if inputs.any (isRefFenced s) then .error .versionFenced
  else .ok ()

/-- Compute `next_versions` (`next_fastpay_versions`, `owned_transfer_recovery.rs:600-615`). -/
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

/-- Build validated output objects for a transfer, rejecting zero values,
    mixed assets, and output ID collisions (`owned_transfer.rs:451-468,633-649`). -/
def buildOutputsAux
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
        let tail ← buildOutputsAux ctx existingIds owner nonce asset (idx + 1) (oid :: seenOutIds) rest
        .ok ({ id := oid, version := 1, owner := spec.owner, value := spec.value, asset := spec.asset } :: tail)

/-- Advance the version of each input object in place by `+1`
    (`owned_transfer_recovery.rs:869-876`). -/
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

/-- `wrap_to_owned` (`owned_transfer.rs:667-707`): debit native account balance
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
      { id := objectId, version := 1, owner := owner, value := amount, asset := asset }
    .ok ({ s with accounts := accounts', ownedObjects := s.ownedObjects ++ [obj] }, obj)

/-- `apply_owned_transfer` (`owned_transfer.rs:376-476`). -/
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
    let created ← buildOutputsAux ctx existingIds owner nonce asset 0 [] outputs
    let outputValue := sumOutputs outputs
    if outputValue + fee != inputValue then .error .notConserved
    else
      .ok ({ s with ownedObjects := rem ++ created, burnedFees := s.burnedFees + fee }, created)

/-- `apply_owned_unwrap` (`owned_transfer.rs:482-609`). -/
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
          else .ok (some { id := cid, version := 1, owner := owner, value := change, asset := asset })
        else .ok none
      let accounts' := creditAccount s.accounts toAddr amount
      let owned' := match changeObj with
        | some obj => rem ++ [obj]
        | none => rem
      .ok ({ s with accounts := accounts', ownedObjects := owned', burnedFees := s.burnedFees + fee }, changeObj)

/-- Construct a `Confirmed` fence (`{transfer,unwrap}_confirmed_fence`,
    `owned_transfer_recovery.rs:617-673`). -/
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

/-- Construct a `Cancelled` fence (`owned_transfer_recovery.rs:853-865`). -/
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
    (`apply_owned_transfer_certificate_v3_at_decision`, `owned_transfer_recovery.rs:452-479`). -/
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
    (`apply_owned_transfer_certificate_v3`, `owned_transfer_recovery.rs:436-450`). -/
def applyOwnedTransferCertV3
    (s : LedgerState)
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (verificationHeight : Nat)
    : Except OwnedTransferError (LedgerState × VersionFenceV1) :=
  applyOwnedTransferCertV3At s cert ctx verificationHeight
    cert.order.recovery.validFromHeight .consensusless

/-- Apply a certified v3 unwrap at an explicit decision height & origin
    (`apply_owned_unwrap_certificate_v3_at_decision`, `owned_transfer_recovery.rs:497-524`). -/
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
    (`apply_owned_unwrap_certificate_v3`, `owned_transfer_recovery.rs:481-495`). -/
def applyOwnedUnwrapCertV3
    (s : LedgerState)
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (verificationHeight : Nat)
    : Except OwnedTransferError (LedgerState × VersionFenceV1) :=
  applyOwnedUnwrapCertV3At s cert ctx verificationHeight
    cert.order.recovery.validFromHeight .consensusless

/-- Validate owner admission of a signed v3 order (`validate_owned_{transfer,unwrap}_v3_admission`,
    `owned_transfer_recovery.rs:264-332`). -/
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

/-! ### LIVE (Current Rust) Recovery State Machine — Faithful to `owned_transfer_recovery.rs:675-879` -/

/-- Exact model of `record_fastpay_recovery_reveal_v1` (`owned_transfer_recovery.rs:675-744`).
    Faithfully reproduces:
    - Capacity check BEFORE deduplication (line 689 vs 724)
    - Deduplication keyed ONLY on `certificate_digest` (line 727), NOT on `(lock_id, order_digest)`. -/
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

/-- Exact model of `execute_fastpay_recovery_decision_v1` (`owned_transfer_recovery.rs:746-879`).
    Faithfully reproduces:
    - Idempotent fence early return BEFORE request auth (lines 761-765)
    - Filtering reveals ONLY by `reveal.lock_id == lock_id` (line 773)
    - Deduplicating reveals by `certificate_digest` and returning `.invalidRecovery` if `> 1` (lines 775-779). -/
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

/-! ### FIXED Recovery State Machine -/

/-- Whether two input reference lists share any `(id, version)`. -/
def inputsOverlap (xs ys : List OwnedObjectRef) : Bool :=
  xs.any fun x => ys.any fun y => x.id == y.id && x.version == y.version

/-- Whether any reveal in `s.reveals` touches any input `(id, version)` in `inputs`. -/
def anyRevealOverlapsInputs (s : LedgerState) (inputs : List OwnedObjectRef) : Bool :=
  s.reveals.any fun r => inputsOverlap r.certificate.order.inputs inputs

/-- Fixed `record_fastpay_recovery_reveal_v1`:
    1. Verifies window, unfenced inputs, and certificate BEFORE touching state.
    2. Deduplicates by `lock_id` + `order_digest` BEFORE the capacity check:
       - Same `(lock_id, order_digest)` with ANY valid quorum vote subset is idempotent!
       - Same `lock_id` with a *conflicting* `order_digest` fails closed with `.invalidRecovery`
         (and is impossible under honest quorum intersection!).
    3. Checks reveal capacity only when actually inserting a new reveal. -/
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
    let _ ← verifyCertificateV3 cert ctx recMeta.expiresAtHeight
    let oDigest := orderDigest cert.order
    let cDigest := certificateDigest cert
    match s.reveals.find? (fun existing => existing.lockId == cert.order.lockId) with
    | some existing =>
      if existing.orderDigest == oDigest then .ok (s, existing)
      else .error .invalidRecovery
    | none =>
      if s.reveals.length ≥ ctx.maxRecoveryReveals then .error .resourceLimitExceeded
      else
        let reveal : RecoveryRevealV1 :=
          { lockId            := cert.order.lockId
            orderDigest       := oDigest
            certificateDigest := cDigest
            revealedAtHeight  := currentHeight
            certificate       := cert }
        .ok ({ s with reveals := s.reveals ++ [reveal] }, reveal)

/-- Fixed `execute_fastpay_recovery_decision_v1`:
    1. Authenticates request recovery metadata & owner signature BEFORE idempotent fence replay.
    2. Deduplicates reveals for `lock_id` by `order_digest` (not `certificate_digest`):
       multiple valid quorum vote subsets of the SAME order never deadlock recovery!
    3. Before executing `Cancelled`, verifies that NO reveal in `s.reveals` overlaps any input
       `(id, version)` (blocking the cross-lock cancellation exploit!). -/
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
    -- Authenticate request before any state lookup / idempotent fence return (Fix 4)
    validateFastPayV3Recovery order ctx order.recovery.expiresAtHeight
    if !ctx.verifyOwnerSig req.signedOrder.ownerPubkey order req.signedOrder.ownerSig then
      .error .ownerAuthFailed
    else
      match s.fences.find? (fun f => f.lockId == order.lockId && f.inputs == inputs) with
      | some existing => .ok (s, existing)
      | none => do
        ensureInputsUnfenced s inputs
        ensureFenceCapacity s ctx
        -- Deduplicate reveals for this lockId by orderDigest, NOT certificateDigest (Fix 1)
        let filtered := s.reveals.filter (fun r => r.lockId == order.lockId)
        let revealed := dedupBy (·.orderDigest) filtered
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
          | [] =>
            -- Block cross-lock cancellation when any revealed certificate touches these inputs (Fix 2)
            if anyRevealOverlapsInputs s inputs then .error .invalidRecovery
            else do
              validateOrderV3Admission s req.signedOrder ctx order.recovery.expiresAtHeight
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
