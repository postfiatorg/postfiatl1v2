namespace FastPayV3

/-- Canonical identifiers modeled as `Nat` for decidable equality, ordering,
    and clean kernel-checked arithmetic. -/
abbrev ObjectId    := Nat
abbrev OwnerId     := Nat
abbrev AddrId      := Nat
abbrev ValidatorId := Nat
abbrev AssetId     := Nat
abbrev DomainId    := Nat
abbrev SigVal      := Nat

/-- Native PFT asset identifier (`OWNED_NATIVE_ASSET = "PFT"` in `owned_transfer.rs`). -/
def nativeAssetId : AssetId := 0

/-- Account lane balance entry (`Account` in `account_owned_asset_types.rs`). -/
structure AccountEntry where
  addr    : AddrId
  balance : Nat
  deriving Repr, DecidableEq

/-- Owned-value UTXO (`OwnedObject` in `account_owned_asset_types.rs`). -/
structure OwnedObject where
  id      : ObjectId
  version : Nat
  owner   : OwnerId
  value   : Nat
  asset   : AssetId
  deriving Repr, DecidableEq

/-- Input reference at a specific version (`OwnedObjectRef` in `account_owned_asset_types.rs`). -/
structure OwnedObjectRef where
  id      : ObjectId
  version : Nat
  deriving Repr, DecidableEq

/-- Output specification (`OwnedOutputSpec` in `account_owned_asset_types.rs`). -/
structure OwnedOutputSpec where
  owner : OwnerId
  value : Nat
  asset : AssetId
  deriving Repr, DecidableEq

/-- Operation kind (`FastPayOperationKindV1` in `fastpay_recovery_types.rs`). -/
inductive OperationKind where
  | transfer
  | unwrap
  deriving Repr, DecidableEq

/-- Recovery window policy (`FastPayRecoveryPolicyV1` in `fastpay_recovery_types.rs`). -/
structure RecoveryPolicyV1 where
  activationHeight  : Nat
  maxValidityBlocks : Nat
  maxRecoveryBlocks : Nat
  deriving Repr, DecidableEq

/-- Order recovery window metadata (`FastPayOrderRecoveryV1` without `lock_id`). -/
structure RecoveryMeta where
  committeeEpoch         : Nat
  validFromHeight        : Nat
  expiresAtHeight        : Nat
  recoveryClosesAtHeight : Nat
  deriving Repr, DecidableEq

/-- Semantic payload of a FastPay v3 order (transfer or unwrap). -/
inductive OrderPayload where
  | transfer
      (inputs  : List OwnedObjectRef)
      (outputs : List OwnedOutputSpec)
      (fee     : Nat)
      (nonce   : Nat)
  | unwrap
      (inputs  : List OwnedObjectRef)
      (toAddr  : AddrId)
      (amount  : Nat)
      (asset   : AssetId)
      (fee     : Nat)
      (nonce   : Nat)
  deriving Repr, DecidableEq

/-- Preimage of an order's lock ID (`fastpay_{transfer,unwrap}_lock_preimage_v1`). -/
structure OrderCore where
  domainId : DomainId
  recovery : RecoveryMeta
  payload  : OrderPayload
  deriving Repr, DecidableEq

/-- Collision-free structural model of the domain-separated SHA3-384 `lock_id`
    (`fastpay_{transfer,unwrap}_lock_id_v1` in `fastpay_recovery_types.rs`).
    Using the canonical preimage directly gives provable injectivity with zero axioms. -/
abbrev LockId := OrderCore

/-- FastPay v3 order carrying its committed `lockId`
    (`OwnedTransferOrderV3` / `OwnedUnwrapOrderV3`). -/
structure FastPayOrderV3 where
  core   : OrderCore
  lockId : LockId
  deriving Repr, DecidableEq

def FastPayOrderV3.operation (o : FastPayOrderV3) : OperationKind :=
  match o.core.payload with
  | .transfer .. => .transfer
  | .unwrap ..   => .unwrap

def FastPayOrderV3.inputs (o : FastPayOrderV3) : List OwnedObjectRef :=
  match o.core.payload with
  | .transfer inputs _ _ _   => inputs
  | .unwrap inputs _ _ _ _ _ => inputs

def FastPayOrderV3.fee (o : FastPayOrderV3) : Nat :=
  match o.core.payload with
  | .transfer _ _ fee _   => fee
  | .unwrap _ _ _ _ fee _ => fee

def FastPayOrderV3.nonce (o : FastPayOrderV3) : Nat :=
  match o.core.payload with
  | .transfer _ _ _ nonce   => nonce
  | .unwrap _ _ _ _ _ nonce => nonce

def FastPayOrderV3.recovery (o : FastPayOrderV3) : RecoveryMeta :=
  o.core.recovery

/-- Expected `lock_id` derived canonically from the order preimage. -/
def expectedLockId (o : FastPayOrderV3) : LockId := o.core

/-- Collision-free structural model of `fastpay_{transfer,unwrap}_order_digest_v3`
    (`owned_transfer_recovery.rs`). Depends strictly on the full order
    (preimage + `lock_id`), independent of validator votes. -/
abbrev OrderDigest := FastPayOrderV3

def orderDigest (o : FastPayOrderV3) : OrderDigest := o

/-- Validator vote (`OwnedTransferVote` / `OwnedUnwrapVote`). -/
structure Vote where
  validatorId : ValidatorId
  sig         : SigVal
  deriving Repr, DecidableEq

/-- Insert a vote into a list sorted ascending by `validatorId`. -/
def insertVoteSorted (v : Vote) : List Vote → List Vote
  | [] => [v]
  | h :: t =>
    if v.validatorId ≤ h.validatorId then v :: h :: t
    else h :: insertVoteSorted v t

/-- Canonically sort votes by `validatorId` (mirrors `votes.sort_by(|l, r| l.validator_id.cmp(&r.validator_id))`
    in `owned_transfer_recovery.rs`). -/
def sortVotes : List Vote → List Vote
  | [] => []
  | h :: t => insertVoteSorted h (sortVotes t)

/-- Owner-signed v3 order (`FastPaySignedOrderV1`). -/
structure SignedOrderV3 where
  order       : FastPayOrderV3
  ownerPubkey : OwnerId
  ownerSig    : SigVal
  deriving Repr, DecidableEq

/-- FastPay v3 quorum certificate (`FastPayCertificateV1`). -/
structure FastPayCertificateV3 where
  order       : FastPayOrderV3
  ownerPubkey : OwnerId
  ownerSig    : SigVal
  votes       : List Vote
  deriving Repr, DecidableEq

/-- Collision-free structural model of `fastpay_{transfer,unwrap}_certificate_digest_v3`
    (`owned_transfer_recovery.rs`).
    Depends on `(orderDigest, ownerPubkey, ownerSig, sortVotes votes)`.
    In particular:
    - Order-independent with respect to vote arrival order (via `sortVotes`), AND
    - Strictly dependent on the chosen quorum vote subset! -/
structure CertDigest where
  orderDigest : OrderDigest
  ownerPubkey : OwnerId
  ownerSig    : SigVal
  sortedVotes : List Vote
  deriving Repr, DecidableEq

def certificateDigest (cert : FastPayCertificateV3) : CertDigest :=
  { orderDigest := orderDigest cert.order
    ownerPubkey := cert.ownerPubkey
    ownerSig    := cert.ownerSig
    sortedVotes := sortVotes cert.votes }

/-- On-chain reveal record (`FastPayRecoveryRevealV1` in `fastpay_recovery_types.rs`). -/
structure RecoveryRevealV1 where
  lockId            : LockId
  orderDigest       : OrderDigest
  certificateDigest : CertDigest
  revealedAtHeight  : Nat
  certificate       : FastPayCertificateV3
  deriving Repr, DecidableEq

/-- Terminal recovery decision (`FastPayRecoveryDecisionV1` in `fastpay_recovery_types.rs`). -/
inductive RecoveryDecisionV1 where
  | confirmed (orderDigest : OrderDigest) (certificateDigest : CertDigest)
  | cancelled
  deriving Repr, DecidableEq

/-- Origin of a version fence (`FastPayFenceOriginV1` in `fastpay_recovery_types.rs`). -/
inductive FenceOriginV1 where
  | consensusless
  | orderedRecovery
  deriving Repr, DecidableEq

/-- Terminal version fence (`FastPayVersionFenceV1` in `fastpay_recovery_types.rs`). -/
structure VersionFenceV1 where
  operation       : OperationKind
  origin          : FenceOriginV1
  committeeEpoch  : Nat
  lockId          : LockId
  inputs          : List OwnedObjectRef
  decision        : RecoveryDecisionV1
  certificate     : Option FastPayCertificateV3
  decidedAtHeight : Nat
  nextVersions    : List OwnedObjectRef
  deriving Repr, DecidableEq

/-- Validator cancel attestation (`FastPayCancelAttestationV1`, recovery v2): validator
    `validatorId` states it holds no lock for any other order on `inputs` and has locked
    them to `lockId`. The attesting committee is the context's committee; the Rust rule
    that picks the one committee that can still certify the inputs
    (`fastpay_cancel_relevant_committees`) is not modelled. -/
structure CancelAttestation where
  validatorId : ValidatorId
  lockId      : LockId
  inputs      : List OwnedObjectRef
  sig         : SigVal
  deriving Repr, DecidableEq

/-- Ordered recovery decision request (`FastPayRecoveryDecisionRequestV1`). -/
structure RecoveryDecisionRequestV1 where
  submittedAtHeight  : Nat
  signedOrder        : SignedOrderV3
  cancelAttestations : List CancelAttestation := []
  deriving Repr, DecidableEq

/-- Error enum matching `OwnedTransferError` (`owned_transfer.rs`). -/
inductive OwnedTransferError where
  | emptyInputs
  | emptyOutputs
  | duplicateInput
  | unknownInput
  | versionMismatch
  | notOwner
  | mixedAssets
  | notConserved
  | ownerAuthFailed
  | insufficientQuorum (actual : Nat) (need : Nat)
  | resourceLimitExceeded
  | unsupportedAsset
  | expired
  | duplicateOutput
  | invalidRecovery
  | notYetValid
  | versionFenced
  deriving Repr, DecidableEq

/-- Rust quorum formula (`FastPayRecoveryCommitteeV1::expected_quorum` in
    `fastpay_recovery_types.rs`): `n - (n - 1) / 3` for `n > 0`. -/
def expectedQuorum (validatorCount : Nat) : Nat :=
  if validatorCount = 0 then 0 else validatorCount - (validatorCount - 1) / 3

/-- Verification context (`FastPayRecoveryVerificationContext` in `owned_transfer_recovery.rs`),
    parameterized by abstract signature verification functions (zero custom axioms). -/
structure VerificationContext where
  committee          : List ValidatorId
  expectedDomain     : DomainId
  committeeEpoch     : Nat
  policy             : RecoveryPolicyV1
  quorum             : Nat
  maxOwnedObjects    : Nat := 65536
  maxRecoveryReveals : Nat := 4096
  maxVersionFences   : Nat := 65536
  verifyOwnerSig     : OwnerId → FastPayOrderV3 → SigVal → Bool
  verifyValidatorSig : ValidatorId → FastPayOrderV3 → SigVal → Bool
  /-- Cancel attestation signature check (abstract predicate, like the two above).
      Defaults to rejecting every attestation. -/
  verifyAttestationSig : ValidatorId → LockId → List OwnedObjectRef → SigVal → Bool :=
    fun _ _ _ _ => false
  /-- Deterministic fresh output-ID generator (models `owned_output_id` hash). -/
  deriveOutputId     : OwnerId → Nat → Nat → OwnedOutputSpec → ObjectId

/-- Replicated ledger state relevant to FastPay v3 settlement & recovery.
    `burnedFees` is a ghost/accounting counter tracking cumulative fees burned by
    confirmed transfers and unwraps so total value conservation is an exact invariant. -/
structure LedgerState where
  accounts     : List AccountEntry
  ownedObjects : List OwnedObject
  reveals      : List RecoveryRevealV1
  fences       : List VersionFenceV1
  mintFloor    : Option Nat := none
  burnedFees   : Nat := 0
  deriving Repr, DecidableEq

def LedgerState.empty : LedgerState :=
  { accounts := [], ownedObjects := [], reveals := [], fences := [], burnedFees := 0 }

/-- Total balance across the account lane. -/
def sumAccounts : List AccountEntry → Nat
  | [] => 0
  | a :: rest => a.balance + sumAccounts rest

/-- Total value across all live owned objects. -/
def sumOwnedObjects : List OwnedObject → Nat
  | [] => 0
  | o :: rest => o.value + sumOwnedObjects rest

/-- Total value across output specifications. -/
def sumOutputs : List OwnedOutputSpec → Nat
  | [] => 0
  | o :: rest => o.value + sumOutputs rest

/-- Total live value across both lanes (accounts + owned objects). -/
def liveValue (s : LedgerState) : Nat :=
  sumAccounts s.accounts + sumOwnedObjects s.ownedObjects

/-- Total conserved value (live value + cumulative burned fees). -/
def totalValue (s : LedgerState) : Nat :=
  liveValue s + s.burnedFees

end FastPayV3
