import FastPayV3.StateMachine
import FastPayV3.FixedSpec

namespace FastPayV3

/-! # FastPay v3 Compact Recovery, Option D Epoch Authority, and Fee Floor

This module models and proves four extensions to the FastPay v3 recovery layer:

1. **Height-gated compact recovery & profile cap switch** (`fastpay_compact_recovery_activation_height`):
   - Pre-activation root-key profile cap: `(N = 7, max_inputs = 16)` (`FASTPAY_LAUNCH_COMMITTEE_CAP`, `fastpay_input_limit`).
   - Post-activation root-key profile cap: `(N = 25, max_inputs = 64)` (PR #604 `FastPayProfileRules::COMPACT`).
   - Root-key profile gating: compact filings are refused outside the root-key profile and below activation.
   - Exact wire-byte arithmetic reproducing the ML-DSA-87 compact reveal (`116,398` B) and compact cancel
     (`116,425` B) sizes at `N = 25` (`q = 17`), `64` inputs, `8` outputs, `4` memos (`512` B), proving both
     stay strictly within the `131,072`-byte request frame bound (`FASTSWAP_MAX_INTENT_BYTES` / `MAX_ROOT_RPC_BYTES`).

2. **Compact binary reveal/cancel encoding & expansion** (`fastpay_compact_filing.rs`, tags 9 & 10):
   - Round-trip correctness (`expandCompactFiling (compactFiling x) = ok x`),
   - Canonical uniqueness / injectivity (`compact_expand_injective_on_canonical`),
   - Signed preimage preservation (`compact_expand_preserves_signed_preimage`),
   - Identical ledger execution to legacy tag 6/7 filings (`compact_and_legacy_produce_identical_ledger_step`),
   - Refusal below activation height or outside the root-key profile (`compact_rejected_below_activation_or_non_root_profile`).

3. **Option D epoch-bound FastPay certificates & guard invariants**
   (`crates/types/src/root_accounts.rs`, `crates/execution/src/root_accounts.rs`,
    `crates/execution/src/owned_transfer.rs`, `crates/execution/src/owned_transfer_recovery.rs`):
   - `certified_fastpay_settles_across_everyday_key_rotation` (R3 `(account, key_epoch)` history preserves settlement),
   - `uncertified_vote_rejected_after_epoch_supersede`,
   - `fastpay_guard_blocks_everyday_spend_above_limit`,
   - `change_object_preserves_root_owner`.

4. **Sui-inspired minimum fee floor** (`fastpay_minimum_fee_atoms`, `crates/execution/src/owned_transfer.rs`):
   - `25 + ceil(bytes / 512) + max(0, outputs - inputs) * 1000 + inputs` is strictly positive (`≥ 25`)
     and monotone in both `weightBytes` and `outputsCreated`.
-/

/-! ## Section 1: Height-Gated Activation, Profile Caps & Exact 131,072-Byte Arithmetic -/

/-- Launch root-key profile committee ceiling (`FASTPAY_LAUNCH_COMMITTEE_CAP` in `fastpay_recovery_types.rs`). -/
def fastpayLaunchCommitteeCap : Nat := 7

/-- Launch root-key profile input cap (`fastpay_input_limit(true)` in `fastpay_recovery_types.rs`). -/
def fastpayLaunchInputCap : Nat := 16

/-- Post-activation compact root-key profile committee cap (`FASTPAY_COMPACT_COMMITTEE_CAP`). -/
def fastpayCompactCommitteeCap : Nat := 25

/-- Post-activation compact root-key profile input cap (`FASTPAY_COMPACT_INPUT_CAP`). -/
def fastpayCompactInputCap : Nat := 64

/-- Legacy non-root committee cap (`MAX_FASTPAY_RECOVERY_VALIDATORS`). -/
def fastpayLegacyCommitteeCap : Nat := 128

/-- Legacy non-root input cap (`MAX_OWNED_INPUTS_PER_TRANSFER`). -/
def fastpayLegacyInputCap : Nat := 2048

/-- Maximum FastPay recovery filing / RPC request frame in bytes (`128 KiB = 131,072` B). -/
def fastpayMaxRequestFrameBytes : Nat := 131072

/-- FIPS 204 ML-DSA-87 public key length in raw bytes (`ML_DSA_87_PUBLIC_KEY_BYTES`). -/
def mlDsa87PublicKeyBytes : Nat := 2592

/-- FIPS 204 ML-DSA-87 signature length in raw bytes (`ML_DSA_87_SIGNATURE_BYTES`). -/
def mlDsa87SignatureBytes : Nat := 4627

/-- SHA3-384 digest length in raw bytes (`HASH_BYTES = 48`, 96 lowercase hex chars). -/
def sha3_384DigestBytes : Nat := 48

/-- Maximum outputs per owned transfer (`MAX_OWNED_OUTPUTS_PER_TRANSFER`). -/
def fastpayMaxOutputsPerTransfer : Nat := 8

/-- Maximum payment memos per order (`MAX_PAYMENT_MEMOS`). -/
def fastpayMaxPaymentMemos : Nat := 4

/-- Maximum combined memo payload bytes (`MAX_PAYMENT_MEMO_TOTAL_BYTES`). -/
def fastpayMaxMemoTotalBytes : Nat := 512

/-- Maximum chain ID byte length (`valid_owned_certificate_domain`). -/
def fastpayMaxChainIdBytes : Nat := 128

/-- Maximum validator ID byte length encoded in 1 length byte (`1..=255`). -/
def fastpayMaxValidatorIdBytes : Nat := 255

/-- Maximum issued asset ID hex length (`ISSUED_ASSET_ID_HEX_LEN`). -/
def fastpayMaxAssetIdBytes : Nat := 96

/-- Primary operation tag for legacy reveal (`FastPayRecoveryReveal`). -/
def fastlanePrimaryLegacyRevealTag : Nat := 6

/-- Primary operation tag for legacy decision/cancel (`FastPayRecoveryDecision`). -/
def fastlanePrimaryLegacyDecisionTag : Nat := 7

/-- Primary operation tag for compact reveal (expands to tag 6). -/
def fastlanePrimaryCompactRevealTag : Nat := 9

/-- Primary operation tag for compact decision/cancel (expands to tag 7). -/
def fastlanePrimaryCompactDecisionTag : Nat := 10

/-- Magic header byte length (`b"PFFASTLANEPRIMARY"` = 17 bytes). -/
def fastlanePrimaryMagicBytes : Nat := 17

/-- Genesis configuration governing FastPay compact recovery activation. -/
structure CompactRecoveryConfig where
  /-- Whether the chain runs the Option D root-key profile (`everyday_key_owners.is_some()`). -/
  rootKeyProfile          : Bool
  /-- Optional genesis `fastpay_compact_recovery_activation_height`. -/
  compactActivationHeight : Option Nat
  deriving Repr, DecidableEq

/-- Active validator and input caps for a given chain profile and height. -/
structure FastPayProfileCaps where
  maxValidators : Nat
  maxInputs     : Nat
  deriving Repr, DecidableEq

/-- Whether compact binary recovery filings and the `(25, 64)` profile caps are active at `height`.
    Compact recovery requires both the root-key profile and a positive activation height reached at `height`. -/
def compactRecoveryActive (cfg : CompactRecoveryConfig) (height : Nat) : Bool :=
  cfg.rootKeyProfile &&
    match cfg.compactActivationHeight with
    | some act => decide (act > 0) && decide (height ≥ act)
    | none     => false

/-- Effective `(maxValidators, maxInputs)` caps at `height`. -/
def activeProfileCaps (cfg : CompactRecoveryConfig) (height : Nat) : FastPayProfileCaps :=
  if !cfg.rootKeyProfile then
    { maxValidators := fastpayLegacyCommitteeCap, maxInputs := fastpayLegacyInputCap }
  else if compactRecoveryActive cfg height then
    { maxValidators := fastpayCompactCommitteeCap, maxInputs := fastpayCompactInputCap }
  else
    { maxValidators := fastpayLaunchCommitteeCap, maxInputs := fastpayLaunchInputCap }

/-- Compact recovery can never activate outside the root-key profile. -/
theorem compactRecoveryActive_requires_root_profile
    {cfg : CompactRecoveryConfig} {height : Nat}
    (h : compactRecoveryActive cfg height = true) :
    cfg.rootKeyProfile = true := by
  unfold compactRecoveryActive at h
  cases hroot : cfg.rootKeyProfile
  · simp [hroot] at h
  · rfl

/-- Compact recovery activation is one-way monotone in block height. -/
theorem compactRecoveryActive_mono
    {cfg : CompactRecoveryConfig} {h1 h2 : Nat}
    (hact : compactRecoveryActive cfg h1 = true)
    (hle : h1 ≤ h2) :
    compactRecoveryActive cfg h2 = true := by
  unfold compactRecoveryActive at hact ⊢
  cases hroot : cfg.rootKeyProfile
  · simp [hroot] at hact
  · simp only [hroot, Bool.true_and] at hact ⊢
    cases hcfg : cfg.compactActivationHeight with
    | none => simp [hcfg] at hact
    | some act =>
      simp only [hcfg, Bool.and_eq_true, decide_eq_true_eq] at hact ⊢
      exact ⟨hact.1, Nat.le_trans hact.2 hle⟩

/-- Before activation (or when `fastpay_compact_recovery_activation_height` is unset),
    a root-key profile chain enforces `(N = 7, max_inputs = 16)`. -/
theorem activeProfileCaps_pre_activation
    {cfg : CompactRecoveryConfig} {height : Nat}
    (hroot : cfg.rootKeyProfile = true)
    (hinact : compactRecoveryActive cfg height = false) :
    activeProfileCaps cfg height = { maxValidators := 7, maxInputs := 16 } := by
  simp [activeProfileCaps, hroot, hinact, fastpayLaunchCommitteeCap, fastpayLaunchInputCap]

/-- At or after a positive activation height on a root-key profile chain,
    caps switch from `(7, 16)` to `(25, 64)`. -/
theorem activeProfileCaps_post_activation
    {cfg : CompactRecoveryConfig} {act height : Nat}
    (hroot : cfg.rootKeyProfile = true)
    (hcfg : cfg.compactActivationHeight = some act)
    (hpos : act > 0)
    (hge : height ≥ act) :
    activeProfileCaps cfg height = { maxValidators := 25, maxInputs := 64 } := by
  have hact : compactRecoveryActive cfg height = true := by
    simp [compactRecoveryActive, hroot, hcfg, hpos, hge]
  simp [activeProfileCaps, hroot, hact, fastpayCompactCommitteeCap, fastpayCompactInputCap]

/-- BFT quorum at the launch cap (`N = 7` -> `q = 5`). -/
theorem expectedQuorum_7_eq_5 : expectedQuorum 7 = 5 := by decide

/-- BFT quorum at the compact cap (`N = 25` -> `q = 17`). -/
theorem expectedQuorum_25_eq_17 : expectedQuorum 25 = 17 := by decide

/-! ### Exact Compact Binary Wire-Size Model (`fastpay_compact_filing.rs`) -/

/-- Exact byte length of an encoded `OwnedCertificateDomain` with canonical schema and 48-byte hashes. -/
def compactDomainBytes (chainIdBytes : Nat) : Nat :=
  1 + (4 + chainIdBytes) + (1 + sha3_384DigestBytes) + 4 + (1 + sha3_384DigestBytes)

/-- Exact byte length of an encoded root-profile `FastPayOrderRecoveryV1` with elided computed `lock_id`. -/
def compactRecoveryMetaBytes : Nat :=
  (1 + 8) + 1 + 8 + 1 + 8 + 8 + 8

/-- Exact byte length of `numInputs` compact `OwnedObjectRef` entries (`u16` count + 57 B each). -/
def compactInputsBytes (numInputs : Nat) : Nat :=
  2 + numInputs * (1 + sha3_384DigestBytes + 8)

/-- Exact byte length of `numOutputs` compact `OwnedOutputSpec` entries with ML-DSA-87 keys. -/
def compactOutputsBytes (numOutputs assetBytes : Nat) : Nat :=
  2 + numOutputs * ((1 + mlDsa87PublicKeyBytes) + 8 + (4 + assetBytes))

/-- Worst-case byte length of `numMemos` memos totaling `totalMemoBytes` text bytes
    (each memo has 3 fields, each with 1-byte `HEX_TEXT` tag + 4-byte `u32` length). -/
def compactMemosWorstBytes (numMemos totalMemoBytes : Nat) : Nat :=
  2 + numMemos * 3 * (1 + 4) + totalMemoBytes

/-- Exact byte length of a compactly encoded `SignedOwnedTransferOrderV3` under ML-DSA-87. -/
def compactSignedTransferOrderBytes
    (numInputs numOutputs numMemos totalMemoBytes chainIdBytes assetBytes : Nat) : Nat :=
  1 + compactDomainBytes chainIdBytes + compactRecoveryMetaBytes +
  compactInputsBytes numInputs + compactOutputsBytes numOutputs assetBytes +
  8 + 8 + compactMemosWorstBytes numMemos totalMemoBytes +
  (1 + mlDsa87PublicKeyBytes) + (1 + mlDsa87SignatureBytes)

/-- Exact byte length of a compact reveal filing (tag 9) with `numSigners` ML-DSA-87 votes. -/
def compactRevealBytes
    (numSigners numInputs numOutputs numMemos totalMemoBytes
     chainIdBytes validatorIdBytes assetBytes : Nat) : Nat :=
  fastlanePrimaryMagicBytes + 1 +
  compactSignedTransferOrderBytes numInputs numOutputs numMemos totalMemoBytes chainIdBytes assetBytes +
  2 + numSigners * ((1 + validatorIdBytes) + (1 + mlDsa87SignatureBytes))

/-- Exact byte length of a compact cancel filing (tag 10) with `numSigners` compact ML-DSA-87 attestations. -/
def compactCancelBytes
    (numSigners numInputs numOutputs numMemos totalMemoBytes
     chainIdBytes validatorIdBytes assetBytes : Nat) : Nat :=
  fastlanePrimaryMagicBytes + 1 + 8 +
  compactSignedTransferOrderBytes numInputs numOutputs numMemos totalMemoBytes chainIdBytes assetBytes +
  2 + 2 + numSigners * (1 + (1 + validatorIdBytes) + (1 + mlDsa87SignatureBytes))

/-- Exact worst-case ML-DSA-87 compact reveal size at `N = 25` (`q = 17`), `64` inputs,
    `8` outputs, `4` memos (`512` B), `128`-B chain ID, `255`-B validator IDs, `96`-B assets: `116,398` B. -/
theorem compact_reveal_exact_25v_64inputs :
    compactRevealBytes (expectedQuorum 25) 64 8 4 512 128 255 96 = 116398 := by
  decide

/-- Exact worst-case ML-DSA-87 compact cancel size at `N = 25` (`q = 17`), `64` inputs,
    `8` outputs, `4` memos (`512` B), `128`-B chain ID, `255`-B validator IDs, `96`-B assets: `116,425` B. -/
theorem compact_cancel_exact_25v_64inputs :
    compactCancelBytes (expectedQuorum 25) 64 8 4 512 128 255 96 = 116425 := by
  decide

/-- Every valid compact reveal and compact cancel within the `(N = 25, q = 17, max_inputs = 64)`
    profile bounds fits strictly inside the `131,072`-byte request frame limit. -/
theorem compact_size_bound_25v_64inputs_le_131072
    {numSigners numInputs numOutputs numMemos totalMemoBytes
     chainIdBytes validatorIdBytes assetBytes : Nat}
    (hSig : numSigners ≤ expectedQuorum 25)
    (hIn : numInputs ≤ fastpayCompactInputCap)
    (hOut : numOutputs ≤ fastpayMaxOutputsPerTransfer)
    (hMemo : numMemos ≤ fastpayMaxPaymentMemos)
    (hMemoBytes : totalMemoBytes ≤ fastpayMaxMemoTotalBytes)
    (hChain : chainIdBytes ≤ fastpayMaxChainIdBytes)
    (hVal : validatorIdBytes ≤ fastpayMaxValidatorIdBytes)
    (hAsset : assetBytes ≤ fastpayMaxAssetIdBytes) :
    compactRevealBytes numSigners numInputs numOutputs numMemos totalMemoBytes
      chainIdBytes validatorIdBytes assetBytes ≤ fastpayMaxRequestFrameBytes ∧
    compactCancelBytes numSigners numInputs numOutputs numMemos totalMemoBytes
      chainIdBytes validatorIdBytes assetBytes ≤ fastpayMaxRequestFrameBytes := by
  have hq : expectedQuorum 25 = 17 := expectedQuorum_25_eq_17
  rw [hq] at hSig
  unfold compactRevealBytes compactCancelBytes compactSignedTransferOrderBytes
    compactDomainBytes compactRecoveryMetaBytes compactInputsBytes compactOutputsBytes
    compactMemosWorstBytes fastpayMaxRequestFrameBytes fastlanePrimaryMagicBytes
    sha3_384DigestBytes mlDsa87PublicKeyBytes mlDsa87SignatureBytes
  unfold fastpayCompactInputCap fastpayMaxOutputsPerTransfer fastpayMaxPaymentMemos
    fastpayMaxMemoTotalBytes fastpayMaxChainIdBytes fastpayMaxValidatorIdBytes
    fastpayMaxAssetIdBytes at *
  have h1 : numOutputs * ((1 + 2592) + 8 + (4 + assetBytes)) ≤ 8 * ((1 + 2592) + 8 + (4 + 96)) :=
    Nat.mul_le_mul hOut (by omega)
  have h2 : numSigners * ((1 + validatorIdBytes) + (1 + 4627)) ≤ 17 * ((1 + 255) + (1 + 4627)) :=
    Nat.mul_le_mul hSig (by omega)
  have h3 : numSigners * (1 + (1 + validatorIdBytes) + (1 + 4627)) ≤ 17 * (1 + (1 + 255) + (1 + 4627)) :=
    Nat.mul_le_mul hSig (by omega)
  omega

/-- At `N = 30` (`q = 21`), the worst-case compact cancel exceeds the `131,072`-byte limit (`135,965` B). -/
theorem compact_cancel_30v_exceeds_131072 :
    compactCancelBytes (expectedQuorum 30) 64 8 4 512 128 255 96 > fastpayMaxRequestFrameBytes := by
  decide


/-! ## Section 2: Compact Binary Reveal/Cancel Encoding, Expansion & Ledger Equivalence -/

/-- Decoded recovery filing (legacy tags 6 & 7, or expanded from compact tags 9 & 10). -/
inductive RecoveryFiling where
  | reveal (cert : FastPayCertificateV3)
  | decision (req : RecoveryDecisionRequestV1)
  deriving Repr, DecidableEq

/-- Signed preimage extracted from a recovery filing:
    `(orderCore, lockId)` plus (for decisions) the list of `(validatorId, lockId, inputs)` tuples
    covered by validator cancel attestations. -/
structure FilingSignedPreimage where
  orderCore        : OrderCore
  orderLockId      : LockId
  attestationScope : List (ValidatorId × LockId × List OwnedObjectRef)
  deriving Repr, DecidableEq

def filingSignedPreimage : RecoveryFiling → FilingSignedPreimage
  | .reveal cert =>
    { orderCore := cert.order.core
      orderLockId := cert.order.lockId
      attestationScope := [] }
  | .decision req =>
    { orderCore := req.signedOrder.order.core
      orderLockId := req.signedOrder.order.lockId
      attestationScope := req.cancelAttestations.map fun a => (a.validatorId, a.lockId, a.inputs) }

/-- Compact representation of a single cancel attestation (`fastpay_compact_filing.rs`):
    - `.compact` (flag 0): elides `lockId` and `inputs` because they match the order;
    - `.explicit` (flag 1): carries `lockId` and `inputs` explicitly (ONLY valid when at least one differs). -/
inductive CompactAttestationEntry where
  | compact (validatorId : ValidatorId) (sig : SigVal)
  | explicit (validatorId : ValidatorId) (lockId : LockId) (inputs : List OwnedObjectRef) (sig : SigVal)
  deriving Repr, DecidableEq

/-- Compact binary wire representation of a recovery filing (primary tags 9 and 10).
    `explicitLockId = none` encodes flag 0 (rebuilt from `core`); `some l` encodes flag 1
    and is rejected as non-minimal if `l = core`. -/
inductive CompactRecoveryFiling where
  | reveal
      (ownerKeyEpoch  : Nat)
      (core           : OrderCore)
      (explicitLockId : Option LockId)
      (ownerPubkey    : OwnerId)
      (ownerSig       : SigVal)
      (votes          : List Vote)
  | decision
      (ownerKeyEpoch     : Nat)
      (submittedAtHeight : Nat)
      (core              : OrderCore)
      (explicitLockId    : Option LockId)
      (ownerPubkey       : OwnerId)
      (ownerSig          : SigVal)
      (attestations      : List CompactAttestationEntry)
  deriving Repr, DecidableEq

/-- Codec and admission errors for compact recovery filings. -/
inductive CompactCodecError where
  | outsideRootProfile
  | compactNotActive
  | legacyFormRetired
  | inputCapExceeded
  | validatorCapExceeded
  | nonMinimalEncoding
  deriving Repr, DecidableEq

/-- Extract the input list from an `OrderCore`. -/
def OrderCore.inputs (c : OrderCore) : List OwnedObjectRef :=
  match c.payload with
  | .transfer inputs _ _ _   => inputs
  | .unwrap inputs _ _ _ _ _ => inputs

/-- Encode one cancel attestation canonically relative to `order`. -/
def compactAttestation (order : FastPayOrderV3) (a : CancelAttestation) : CompactAttestationEntry :=
  if a.lockId == order.lockId && a.inputs == order.inputs then
    .compact a.validatorId a.sig
  else
    .explicit a.validatorId a.lockId a.inputs a.sig

/-- Expand one compact cancel attestation relative to `order`, refusing non-minimal forms
    and oversized explicit input lists. -/
def expandAttestation (order : FastPayOrderV3) :
    CompactAttestationEntry → Except CompactCodecError CancelAttestation
  | .compact v sig =>
    .ok { validatorId := v, lockId := order.lockId, inputs := order.inputs, sig := sig }
  | .explicit v l ins sig =>
    if l == order.lockId && ins == order.inputs then
      .error .nonMinimalEncoding
    else if ins.length > fastpayCompactInputCap then
      .error .inputCapExceeded
    else
      .ok { validatorId := v, lockId := l, inputs := ins, sig := sig }

/-- Expand a list of compact cancel attestations structurally. -/
def expandAttestations (order : FastPayOrderV3) :
    List CompactAttestationEntry → Except CompactCodecError (List CancelAttestation)
  | [] => .ok []
  | e :: rest => do
    let a ← expandAttestation order e
    let tail ← expandAttestations order rest
    .ok (a :: tail)

/-- Check that every attestation's input count fits the compact bound. -/
def attestationsWithinInputCap : List CancelAttestation → Bool
  | [] => true
  | a :: rest => decide (a.inputs.length ≤ fastpayCompactInputCap) && attestationsWithinInputCap rest

/-- Encode a recovery filing (tag 6 or 7) into its canonical compact form (tag 9 or 10).
    Requires `ownerKeyEpoch = some ep` (root-key profile) and `(N ≤ 25, inputs ≤ 64)`. -/
def compactFiling (f : RecoveryFiling) (ownerKeyEpoch : Option Nat) :
    Except CompactCodecError CompactRecoveryFiling :=
  match ownerKeyEpoch with
  | none => .error .outsideRootProfile
  | some ep =>
    match f with
    | .reveal cert =>
      if cert.order.inputs.length > fastpayCompactInputCap then
        .error .inputCapExceeded
      else if cert.votes.length > fastpayCompactCommitteeCap then
        .error .validatorCapExceeded
      else
        let expLock :=
          if cert.order.lockId == expectedLockId cert.order then none
          else some cert.order.lockId
        .ok (.reveal ep cert.order.core expLock cert.ownerPubkey cert.ownerSig cert.votes)
    | .decision req =>
      let ord := req.signedOrder.order
      if ord.inputs.length > fastpayCompactInputCap then
        .error .inputCapExceeded
      else if req.cancelAttestations.length > fastpayCompactCommitteeCap then
        .error .validatorCapExceeded
      else if !attestationsWithinInputCap req.cancelAttestations then
        .error .inputCapExceeded
      else
        let expLock :=
          if ord.lockId == expectedLockId ord then none
          else some ord.lockId
        .ok (.decision ep req.submittedAtHeight ord.core expLock
          req.signedOrder.ownerPubkey req.signedOrder.ownerSig
          (req.cancelAttestations.map (compactAttestation ord)))

/-- Resolve the canonical lock ID from `(core, explicitLockId)`, refusing non-minimal `some core`. -/
def resolveCompactLock (core : OrderCore) (expLock : Option LockId) :
    Except CompactCodecError FastPayOrderV3 :=
  match expLock with
  | some l =>
    if l == core then .error .nonMinimalEncoding
    else .ok { core := core, lockId := l }
  | none => .ok { core := core, lockId := core }

/-- Expand a compact recovery filing (tag 9 or 10) back into `(RecoveryFiling, ownerKeyEpoch)`.
    Refuses non-minimal lock-id or attestation encodings and enforces `(N ≤ 25, inputs ≤ 64)`. -/
def expandCompactFiling :
    CompactRecoveryFiling → Except CompactCodecError (RecoveryFiling × Nat)
  | .reveal ep core expLock pk sig votes =>
    if core.inputs.length > fastpayCompactInputCap then
      .error .inputCapExceeded
    else if votes.length > fastpayCompactCommitteeCap then
      .error .validatorCapExceeded
    else do
      let ord ← resolveCompactLock core expLock
      .ok (.reveal { order := ord, ownerPubkey := pk, ownerSig := sig, votes := votes }, ep)
  | .decision ep subH core expLock pk sig atts =>
    if core.inputs.length > fastpayCompactInputCap then
      .error .inputCapExceeded
    else if atts.length > fastpayCompactCommitteeCap then
      .error .validatorCapExceeded
    else do
      let ord ← resolveCompactLock core expLock
      let expanded ← expandAttestations ord atts
      .ok (.decision
        { submittedAtHeight := subH
          signedOrder := { order := ord, ownerPubkey := pk, ownerSig := sig }
          cancelAttestations := expanded }, ep)

private theorem order_inputs_eq_core_inputs (ord : FastPayOrderV3) :
    ord.inputs = ord.core.inputs := by
  cases h : ord.core.payload <;> simp [FastPayOrderV3.inputs, OrderCore.inputs, h]

private theorem resolveCompactLock_roundtrip (ord : FastPayOrderV3) :
    resolveCompactLock ord.core
      (if ord.lockId == expectedLockId ord then none else some ord.lockId) = .ok ord := by
  by_cases hlock : ord.lockId = ord.core
  · have hbeq : (ord.lockId == expectedLockId ord) = true := by simp [expectedLockId, hlock]
    simp only [hbeq, ↓reduceIte, resolveCompactLock]
    rcases ord with ⟨core, lockId⟩
    simp only at hlock
    subst hlock
    rfl
  · have hbeq : (ord.lockId == expectedLockId ord) = false := by simp [expectedLockId, hlock]
    have hbeq' : (ord.lockId == ord.core) = false := by simp [hlock]
    simp [hbeq, resolveCompactLock, hbeq']

private theorem resolveCompactLock_injective
    {c1 c2 : OrderCore} {e1 e2 : Option LockId} {ord : FastPayOrderV3}
    (h1 : resolveCompactLock c1 e1 = .ok ord)
    (h2 : resolveCompactLock c2 e2 = .ok ord) :
    c1 = c2 ∧ e1 = e2 := by
  cases e1 with
  | none =>
    cases e2 with
    | none =>
      simp only [resolveCompactLock] at h1 h2
      rw [← h1] at h2
      cases h2; exact ⟨rfl, rfl⟩
    | some l2 =>
      simp only [resolveCompactLock] at h1 h2
      split at h2
      · cases h2
      · next hneq =>
        rw [← h1] at h2
        cases h2
        simp at hneq
  | some l1 =>
    cases e2 with
    | none =>
      simp only [resolveCompactLock] at h1 h2
      split at h1
      · cases h1
      · next hneq =>
        rw [← h1] at h2
        cases h2
        simp at hneq
    | some l2 =>
      simp only [resolveCompactLock] at h1 h2
      split at h1
      · cases h1
      · split at h2
        · cases h2
        · rw [← h1] at h2
          cases h2; exact ⟨rfl, rfl⟩

private theorem expandAttestations_compactAttestation_roundtrip
    (ord : FastPayOrderV3) :
    ∀ {atts : List CancelAttestation},
      attestationsWithinInputCap atts = true →
      expandAttestations ord (atts.map (compactAttestation ord)) = .ok atts
  | [], _ => rfl
  | a :: rest, hcap => by
    simp only [attestationsWithinInputCap, Bool.and_eq_true, decide_eq_true_eq] at hcap
    have hrest := expandAttestations_compactAttestation_roundtrip ord hcap.2
    simp only [List.map_cons, expandAttestations, bind, Except.bind]
    by_cases hmatch : a.lockId = ord.lockId ∧ a.inputs = ord.inputs
    · have hcond : (a.lockId == ord.lockId && a.inputs == ord.inputs) = true := by
        simp [hmatch.1, hmatch.2]
      have hcomp : compactAttestation ord a = .compact a.validatorId a.sig := by
        simp [compactAttestation, hcond]
      rw [hcomp]
      simp only [expandAttestation, hrest]
      rcases a with ⟨vid, lid, ins, s⟩
      simp only at hmatch
      rcases hmatch with ⟨rfl, rfl⟩
      rfl
    · have hcond : (a.lockId == ord.lockId && a.inputs == ord.inputs) = false := by
        simp only [Bool.and_eq_false_iff, beq_eq_false_iff_ne]
        by_cases hl : a.lockId = ord.lockId
        · exact Or.inr (fun hi => hmatch ⟨hl, hi⟩)
        · exact Or.inl hl
      have hcomp : compactAttestation ord a = .explicit a.validatorId a.lockId a.inputs a.sig := by
        simp [compactAttestation, hcond]
      have hgt : ¬ (a.inputs.length > fastpayCompactInputCap) := Nat.not_lt.mpr hcap.1
      rw [hcomp]
      simp [expandAttestation, hcond, hgt, hrest]

/-- Round-trip theorem (`expand (compact x) = ok x`):
    expanding any successfully compacted recovery filing recovers the exact original filing and epoch. -/
theorem compact_expand_roundtrip
    {f : RecoveryFiling} {ep : Option Nat} {c : CompactRecoveryFiling}
    (h : compactFiling f ep = .ok c) :
    ∃ e, ep = some e ∧ expandCompactFiling c = .ok (f, e) := by
  cases ep with
  | none => simp [compactFiling] at h
  | some e =>
    cases f with
    | reveal cert =>
      simp only [compactFiling] at h
      split at h
      · cases h
      · split at h
        · cases h
        · next hin hval =>
          cases h
          refine ⟨e, rfl, ?_⟩
          have hin' : ¬ (cert.order.core.inputs.length > fastpayCompactInputCap) := by
            simpa [order_inputs_eq_core_inputs] using hin
          simp only [expandCompactFiling, hin', hval, ↓reduceIte, bind, Except.bind,
            resolveCompactLock_roundtrip]
    | decision req =>
      simp only [compactFiling] at h
      split at h
      · cases h
      · split at h
        · cases h
        · split at h
          · cases h
          · next hin hval hcap =>
            cases h
            refine ⟨e, rfl, ?_⟩
            have hcap' : attestationsWithinInputCap req.cancelAttestations = true := by
              simpa using hcap
            have hin' : ¬ (req.signedOrder.order.core.inputs.length > fastpayCompactInputCap) := by
              simpa [order_inputs_eq_core_inputs] using hin
            have hval' : ¬ ((req.cancelAttestations.map (compactAttestation req.signedOrder.order)).length >
                fastpayCompactCommitteeCap) := by
              simpa using hval
            have hexp := expandAttestations_compactAttestation_roundtrip req.signedOrder.order hcap'
            simp only [expandCompactFiling, hin', hval', ↓reduceIte, bind, Except.bind,
              resolveCompactLock_roundtrip, hexp]

private theorem expandAttestations_injective
    (ord : FastPayOrderV3) :
    ∀ {e1 e2 : List CompactAttestationEntry} {a : List CancelAttestation},
      expandAttestations ord e1 = .ok a →
      expandAttestations ord e2 = .ok a →
      e1 = e2
  | [], [], _, _, _ => rfl
  | [], x :: t, _, h1, h2 => by
    simp only [expandAttestations, bind, Except.bind] at h1 h2
    cases h1
    cases hx : expandAttestation ord x with
    | error e => simp [hx] at h2
    | ok v =>
      cases ht : expandAttestations ord t with
      | error e => simp [hx, ht] at h2
      | ok vs => simp [hx, ht] at h2
  | x :: t, [], _, h1, h2 => by
    simp only [expandAttestations, bind, Except.bind] at h1 h2
    cases h2
    cases hx : expandAttestation ord x with
    | error e => simp [hx] at h1
    | ok v =>
      cases ht : expandAttestations ord t with
      | error e => simp [hx, ht] at h1
      | ok vs => simp [hx, ht] at h1
  | x1 :: t1, x2 :: t2, a, h1, h2 => by
    simp only [expandAttestations, bind, Except.bind] at h1 h2
    cases hx1 : expandAttestation ord x1 with
    | error e => simp [hx1] at h1
    | ok a1 =>
      cases ht1 : expandAttestations ord t1 with
      | error e => simp [hx1, ht1] at h1
      | ok at1 =>
        simp only [hx1, ht1] at h1
        cases hx2 : expandAttestation ord x2 with
        | error e => simp [hx2] at h2
        | ok a2 =>
          cases ht2 : expandAttestations ord t2 with
          | error e => simp [hx2, ht2] at h2
          | ok at2 =>
            simp only [hx2, ht2] at h2
            cases h1; cases h2
            have htail : t1 = t2 := expandAttestations_injective ord ht1 ht2
            have hhead : x1 = x2 := by
              cases x1 with
              | compact v1 s1 =>
                cases x2 with
                | compact v2 s2 =>
                  simp only [expandAttestation] at hx1 hx2
                  cases hx1; cases hx2; rfl
                | explicit v2 l2 ins2 s2 =>
                  simp only [expandAttestation] at hx1 hx2
                  cases hx1
                  split at hx2
                  · cases hx2
                  · split at hx2
                    · cases hx2
                    · next hneq _ =>
                      cases hx2
                      simp at hneq
              | explicit v1 l1 ins1 s1 =>
                cases x2 with
                | compact v2 s2 =>
                  simp only [expandAttestation] at hx1 hx2
                  cases hx2
                  split at hx1
                  · cases hx1
                  · split at hx1
                    · cases hx1
                    · next hneq _ =>
                      cases hx1
                      simp at hneq
                | explicit v2 l2 ins2 s2 =>
                  simp only [expandAttestation] at hx1 hx2
                  split at hx1
                  · cases hx1
                  · split at hx1
                    · cases hx1
                    · split at hx2
                      · cases hx2
                      · split at hx2
                        · cases hx2
                        · cases hx1; cases hx2; rfl
            rw [hhead, htail]

/-- Canonical uniqueness / injectivity of compact expansion:
    because non-minimal lock IDs and non-minimal explicit attestations are rejected during expansion,
    at most one valid compact wire form expands to a given `(RecoveryFiling, ownerKeyEpoch)`. -/
theorem compact_expand_injective_on_canonical
    {c1 c2 : CompactRecoveryFiling} {res : RecoveryFiling × Nat}
    (h1 : expandCompactFiling c1 = .ok res)
    (h2 : expandCompactFiling c2 = .ok res) :
    c1 = c2 := by
  cases c1 with
  | reveal ep1 core1 el1 pk1 sig1 v1 =>
    simp only [expandCompactFiling, bind, Except.bind] at h1
    split at h1
    · cases h1
    · split at h1
      · cases h1
      · cases hr1 : resolveCompactLock core1 el1 with
        | error e => simp [hr1] at h1
        | ok ord1 =>
          simp only [hr1] at h1
          cases c2 with
          | decision ep2 sub2 core2 el2 pk2 sig2 a2 =>
            simp only [expandCompactFiling, bind, Except.bind] at h2
            split at h2
            · cases h2
            · split at h2
              · cases h2
              · cases hr2 : resolveCompactLock core2 el2 with
                | error e => simp [hr2] at h2
                | ok ord2 =>
                  cases ha2 : expandAttestations ord2 a2 with
                  | error e => simp [hr2, ha2] at h2
                  | ok ea2 =>
                    simp only [hr2, ha2] at h2
                    rw [← h1] at h2
                    cases h2
          | reveal ep2 core2 el2 pk2 sig2 v2 =>
            simp only [expandCompactFiling, bind, Except.bind] at h2
            split at h2
            · cases h2
            · split at h2
              · cases h2
              · cases hr2 : resolveCompactLock core2 el2 with
                | error e => simp [hr2] at h2
                | ok ord2 =>
                  simp only [hr2] at h2
                  rw [← h1] at h2
                  cases h2
                  have ⟨hc, hel⟩ := resolveCompactLock_injective hr1 hr2
                  subst hc; subst hel; rfl
  | decision ep1 sub1 core1 el1 pk1 sig1 a1 =>
    simp only [expandCompactFiling, bind, Except.bind] at h1
    split at h1
    · cases h1
    · split at h1
      · cases h1
      · cases hr1 : resolveCompactLock core1 el1 with
        | error e => simp [hr1] at h1
        | ok ord1 =>
          cases ha1 : expandAttestations ord1 a1 with
          | error e => simp [hr1, ha1] at h1
          | ok ea1 =>
            simp only [hr1, ha1] at h1
            cases c2 with
            | reveal ep2 core2 el2 pk2 sig2 v2 =>
              simp only [expandCompactFiling, bind, Except.bind] at h2
              split at h2
              · cases h2
              · split at h2
                · cases h2
                · cases hr2 : resolveCompactLock core2 el2 with
                  | error e => simp [hr2] at h2
                  | ok ord2 =>
                    simp only [hr2] at h2
                    rw [← h1] at h2
                    cases h2
            | decision ep2 sub2 core2 el2 pk2 sig2 a2 =>
              simp only [expandCompactFiling, bind, Except.bind] at h2
              split at h2
              · cases h2
              · split at h2
                · cases h2
                · cases hr2 : resolveCompactLock core2 el2 with
                  | error e => simp [hr2] at h2
                  | ok ord2 =>
                    cases ha2 : expandAttestations ord2 a2 with
                    | error e => simp [hr2, ha2] at h2
                    | ok ea2 =>
                      simp only [hr2, ha2] at h2
                      rw [← h1] at h2
                      cases h2
                      have ⟨hc, hel⟩ := resolveCompactLock_injective hr1 hr2
                      have ha : a1 = a2 := expandAttestations_injective _ ha1 ha2
                      subst hc; subst hel; subst ha; rfl

/-- Converse round-trip (`compact (expand c) = ok c`):
    re-compacting any successfully expanded compact filing yields the exact same canonical compact wire form. -/
theorem expand_compact_roundtrip
    {c : CompactRecoveryFiling} {f : RecoveryFiling} {e : Nat}
    (h : expandCompactFiling c = .ok (f, e)) :
    compactFiling f (some e) = .ok c := by
  have hcomp_ok : ∃ c', compactFiling f (some e) = .ok c' := by
    cases c with
    | reveal ep core expLock pk sig votes =>
      simp only [expandCompactFiling, bind, Except.bind] at h
      split at h
      · cases h
      · split at h
        · cases h
        · next hin hval =>
          cases hr : resolveCompactLock core expLock with
          | error err => simp [hr] at h
          | ok ord =>
            simp only [hr] at h
            cases h
            have hcore : ord.core = core := by
              cases expLock with
              | none => simp [resolveCompactLock] at hr; cases hr; rfl
              | some l =>
                simp only [resolveCompactLock] at hr
                split at hr
                · cases hr
                · cases hr; rfl
            have hin' : ¬ (ord.inputs.length > fastpayCompactInputCap) := by
              rw [order_inputs_eq_core_inputs, hcore]; exact hin
            exact ⟨_, by simp only [compactFiling, hin', hval, ↓reduceIte]; rfl⟩
    | decision ep subH core expLock pk sig atts =>
      simp only [expandCompactFiling, bind, Except.bind] at h
      split at h
      · cases h
      · split at h
        · cases h
        · next hin hval =>
          cases hr : resolveCompactLock core expLock with
          | error err => simp [hr] at h
          | ok ord =>
            cases ha : expandAttestations ord atts with
            | error err => simp [hr, ha] at h
            | ok expanded =>
              simp only [hr, ha] at h
              cases h
              have hcore : ord.core = core := by
                cases expLock with
                | none => simp [resolveCompactLock] at hr; cases hr; rfl
                | some l =>
                  simp only [resolveCompactLock] at hr
                  split at hr
                  · cases hr
                  · cases hr; rfl
              have hlen_cap :
                  ∀ {es : List CompactAttestationEntry} {xs : List CancelAttestation},
                    expandAttestations ord es = .ok xs →
                    xs.length = es.length ∧ attestationsWithinInputCap xs = true := by
                intro es
                induction es with
                | nil =>
                  intro xs hxs
                  simp only [expandAttestations] at hxs
                  cases hxs
                  exact ⟨rfl, rfl⟩
                | cons hd tl ih =>
                  intro xs hxs
                  simp only [expandAttestations, bind, Except.bind] at hxs
                  cases hhd : expandAttestation ord hd with
                  | error err => simp [hhd] at hxs
                  | ok a =>
                    cases htl : expandAttestations ord tl with
                    | error err => simp [hhd, htl] at hxs
                    | ok rest =>
                      simp only [hhd, htl] at hxs
                      cases hxs
                      have ⟨hlen_tl, hcap_tl⟩ := ih htl
                      have hain : a.inputs.length ≤ fastpayCompactInputCap := by
                        cases hd with
                        | compact v s =>
                          simp only [expandAttestation] at hhd
                          cases hhd
                          rw [order_inputs_eq_core_inputs, hcore]
                          exact Nat.le_of_not_lt hin
                        | explicit v l ins s =>
                          simp only [expandAttestation] at hhd
                          split at hhd
                          · cases hhd
                          · split at hhd
                            · cases hhd
                            · next hnotgt =>
                              cases hhd
                              exact Nat.le_of_not_lt hnotgt
                      exact ⟨by simp [hlen_tl], by simp [attestationsWithinInputCap, hain, hcap_tl]⟩
              have ⟨hlen_exp, hcap_exp⟩ := hlen_cap ha
              have hin' : ¬ (ord.inputs.length > fastpayCompactInputCap) := by
                rw [order_inputs_eq_core_inputs, hcore]; exact hin
              have hval' : ¬ (expanded.length > fastpayCompactCommitteeCap) := by
                rw [hlen_exp]; exact hval
              exact ⟨_, by simp only [compactFiling, hin', hval', hcap_exp, Bool.not_true, Bool.false_eq_true, ↓reduceIte]; rfl⟩
  rcases hcomp_ok with ⟨c', hc'⟩
  have ⟨e', heq, hrt⟩ := compact_expand_roundtrip hc'
  cases heq
  have hceq : c' = c := compact_expand_injective_on_canonical hrt h
  rw [← hceq]
  exact hc'

/-- Compact encoding followed by expansion preserves the exact signed preimage
    (owner signing preimage, validator vote preimage, and all cancel-attestation scopes). -/
theorem compact_expand_preserves_signed_preimage
    {f f' : RecoveryFiling} {ep : Option Nat} {e' : Nat} {c : CompactRecoveryFiling}
    (hc : compactFiling f ep = .ok c)
    (he : expandCompactFiling c = .ok (f', e')) :
    filingSignedPreimage f' = filingSignedPreimage f := by
  have ⟨e, _, hrt⟩ := compact_expand_roundtrip hc
  rw [hrt] at he
  cases he
  rfl

/-- Wire-level recovery filing arriving in a primary transaction (tag 6/7 vs tag 9/10). -/
inductive WireRecoveryFiling where
  | legacy (filing : RecoveryFiling)
  | compact (compact : CompactRecoveryFiling)
  deriving Repr, DecidableEq

/-- Check a decoded filing against the active `(maxValidators, maxInputs)` caps. -/
def checkFilingCaps (caps : FastPayProfileCaps) : RecoveryFiling → Except CompactCodecError Unit
  | .reveal cert =>
    if cert.order.inputs.length > caps.maxInputs then .error .inputCapExceeded
    else if cert.votes.length > caps.maxValidators then .error .validatorCapExceeded
    else .ok ()
  | .decision req =>
    if req.signedOrder.order.inputs.length > caps.maxInputs then .error .inputCapExceeded
    else if req.cancelAttestations.length > caps.maxValidators then .error .validatorCapExceeded
    else .ok ()

/-- Decode and admit a wire recovery filing at `height` under genesis `cfg`
    (models `FastLanePrimaryTransactionV1::check_fastpay_filing_form` + `decode_compact_fastpay_filing`). -/
def decodeWireFiling (cfg : CompactRecoveryConfig) (height : Nat) :
    WireRecoveryFiling → Except CompactCodecError RecoveryFiling
  | .legacy f =>
    if compactRecoveryActive cfg height then
      .error .legacyFormRetired
    else do
      checkFilingCaps (activeProfileCaps cfg height) f
      .ok f
  | .compact c =>
    if !cfg.rootKeyProfile then
      .error .outsideRootProfile
    else if !compactRecoveryActive cfg height then
      .error .compactNotActive
    else do
      let (f, _) ← expandCompactFiling c
      .ok f

/-- Execute a decoded recovery filing against the fixed recovery v2 state machine. -/
def executeRecoveryFiling
    (s : LedgerState) (ctx : VerificationContext) (ch : Nat) :
    RecoveryFiling → Except OwnedTransferError LedgerState
  | .reveal cert => (recordRecoveryRevealFixed s cert ctx ch).map Prod.fst
  | .decision req => (executeRecoveryDecisionFixed s req ctx ch).map Prod.fst

/-- Combined codec + execution error for wire-level recovery filing execution. -/
inductive WireExecutionError where
  | codec (err : CompactCodecError)
  | execution (err : OwnedTransferError)
  deriving Repr, DecidableEq

/-- Execute a wire-level recovery filing: decode/expand first, then run the unchanged
    recovery v2 state transition. -/
def executeWireRecoveryFiling
    (s : LedgerState) (ctx : VerificationContext)
    (cfg : CompactRecoveryConfig) (ch : Nat)
    (w : WireRecoveryFiling) : Except WireExecutionError LedgerState :=
  match decodeWireFiling cfg ch w with
  | .error ce => .error (.codec ce)
  | .ok f =>
    match executeRecoveryFiling s ctx ch f with
    | .error ee => .error (.execution ee)
    | .ok s' => .ok s'

/-- Executing a compact filing (once active) produces the exact same ledger step as
    executing the legacy filing it encodes. -/
theorem compact_and_legacy_produce_identical_ledger_step
    {s : LedgerState} {ctx : VerificationContext}
    {cfg : CompactRecoveryConfig} {ch : Nat}
    {f : RecoveryFiling} {ep : Option Nat} {c : CompactRecoveryFiling}
    (hact : compactRecoveryActive cfg ch = true)
    (hc : compactFiling f ep = .ok c) :
    executeWireRecoveryFiling s ctx cfg ch (.compact c) =
      match executeRecoveryFiling s ctx ch f with
      | .error ee => .error (.execution ee)
      | .ok s' => .ok s' := by
  have hroot : cfg.rootKeyProfile = true := compactRecoveryActive_requires_root_profile hact
  have ⟨e, _, hrt⟩ := compact_expand_roundtrip hc
  simp [executeWireRecoveryFiling, decodeWireFiling, hroot, hact, hrt, bind, Except.bind]

/-- Compact filings are strictly rejected outside the root-key profile or below activation height. -/
theorem compact_rejected_below_activation_or_non_root_profile
    {cfg : CompactRecoveryConfig} {height : Nat} {c : CompactRecoveryFiling}
    (h : cfg.rootKeyProfile = false ∨
         cfg.compactActivationHeight = none ∨
         (∃ act, cfg.compactActivationHeight = some act ∧ (act = 0 ∨ height < act))) :
    ∃ err, decodeWireFiling cfg height (.compact c) = .error err := by
  rcases h with hnr | hnone | ⟨act, hsome, hcond⟩
  · refine ⟨.outsideRootProfile, ?_⟩
    simp [decodeWireFiling, hnr]
  · cases hroot : cfg.rootKeyProfile
    · exact ⟨.outsideRootProfile, by simp [decodeWireFiling, hroot]⟩
    · refine ⟨.compactNotActive, ?_⟩
      simp [decodeWireFiling, compactRecoveryActive, hroot, hnone]
  · cases hroot : cfg.rootKeyProfile
    · exact ⟨.outsideRootProfile, by simp [decodeWireFiling, hroot]⟩
    · refine ⟨.compactNotActive, ?_⟩
      have hfalse : compactRecoveryActive cfg height = false := by
        unfold compactRecoveryActive
        simp only [hroot, hsome, Bool.true_and, Bool.and_eq_false_iff, decide_eq_false_iff_not]
        rcases hcond with rfl | hlt
        · exact Or.inl (by omega)
        · exact Or.inr (by omega)
      simp [decodeWireFiling, hroot, hfalse]


/-! ## Section 3: Option D Epoch-Bound FastPay Certificates & Guard Invariants -/

/-- One interval in an account's append-only everyday key history
    (`EverydayEpoch` in `crates/types/src/root_accounts.rs`). -/
structure EverydayEpoch where
  epoch              : Nat
  pubkey             : OwnerId
  guard              : Bool
  activeFromHeight   : Nat
  supersededAtHeight : Option Nat
  deriving Repr, DecidableEq

/-- Interval membership `active_from_height ≤ height < superseded_at_height`
    (`EverydayEpoch::contains` in `crates/types/src/root_accounts.rs`). -/
def EverydayEpoch.contains (row : EverydayEpoch) (height : Nat) : Bool :=
  decide (height ≥ row.activeFromHeight) &&
    match row.supersededAtHeight with
    | none => true
    | some endH => decide (height < endH)

/-- Per-window gross native everyday spending meter
    (`SpendingMeter` in `crates/types/src/root_accounts.rs`). -/
structure SpendingMeter where
  limit  : Option Nat
  window : Nat
  used   : Nat
  deriving Repr, DecidableEq

/-- Errors from `SpendingMeter::after_debit`. -/
inductive GuardError where
  | badGuardHeight
  | guardLimitExceeded
  deriving Repr, DecidableEq

/-- Update the gross native everyday spending meter for `debit` at `height` with window `width`
    (`SpendingMeter::after_debit` in `crates/types/src/root_accounts.rs`). -/
def SpendingMeter.afterDebit (m : SpendingMeter) (height width debit : Nat) :
    Except GuardError SpendingMeter :=
  if height == 0 || width == 0 then
    .error .badGuardHeight
  else
    let w := (height - 1) / width
    if w < m.window then
      .error .badGuardHeight
    else
      let prior := if m.window == w then m.used else 0
      let nextUsed := prior + debit
      match m.limit with
      | some lim =>
        if nextUsed > lim && debit != 0 then
          .error .guardLimitExceeded
        else
          .ok { m with window := w, used := nextUsed }
      | none =>
        .ok { m with window := w, used := nextUsed }

/-- Root authority state on an Option D account (`RootAuthority` in `account_owned_asset_types.rs`). -/
structure RootAuthority where
  rootAccount : AddrId
  rootPubkey  : OwnerId
  spending    : SpendingMeter
  epochs      : List EverydayEpoch
  epoch       : Nat
  deriving Repr, DecidableEq

/-- Look up the historical `(account, key_epoch)` interval covering `startHeight`
    (`RootAuthority::epoch_at_start` in `account_owned_asset_types.rs`). -/
def RootAuthority.epochAtStart (auth : RootAuthority) (ep startHeight : Nat) :
    Option EverydayEpoch :=
  match ep with
  | 0 => none
  | k + 1 =>
    match auth.epochs[k]? with
    | some row => if row.epoch == ep && row.contains startHeight then some row else none
    | none => none

/-- Close the tail open epoch at `rotHeight` and append epoch `auth.epoch + 1`
    (`advance_epoch` in `crates/execution/src/root_accounts.rs`). -/
def closeLastEpoch (rotHeight : Nat) : List EverydayEpoch → List EverydayEpoch
  | [] => []
  | [last] => [{ last with supersededAtHeight := some rotHeight }]
  | h :: t => h :: closeLastEpoch rotHeight t

/-- Rotate an account's everyday key at `rotHeight`, superseding the previous epoch
    while retaining it in append-only history (`apply_control` / `advance_epoch`). -/
def rotateEverydayKey
    (auth : RootAuthority) (newKey : OwnerId) (newGuard : Bool) (rotHeight : Nat) :
    Option RootAuthority :=
  if auth.epoch != auth.epochs.length then none
  else
    match auth.epochs.getLast? with
    | none => none
    | some last =>
      if last.supersededAtHeight.isSome || last.activeFromHeight > rotHeight then none
      else
        let nextEpoch := auth.epoch + 1
        let newRow : EverydayEpoch :=
          { epoch := nextEpoch
            pubkey := newKey
            guard := newGuard
            activeFromHeight := rotHeight
            supersededAtHeight := none }
        some { auth with
          epochs := closeLastEpoch rotHeight auth.epochs ++ [newRow]
          epoch := nextEpoch }

/-- How a FastPay operation uses an account's everyday key
    (`FastPayAuthorityUse` in `crates/execution/src/owned_transfer_recovery.rs`). -/
inductive FastPayAuthorityUse where
  | vote
  | certificate
  | cancel
  deriving Repr, DecidableEq

/-- Resolve Option D epoch-bound FastPay authority
    (`fastpay_owner_profile` in `crates/execution/src/owned_transfer_recovery.rs`):
    - `.certificate`: accepts any historical `(account, key_epoch)` interval active at `validFromHeight`;
    - `.vote`: requires the latest open (unsuperseded) epoch equal to `orderKeyEpoch` and matching `key`;
    - `.cancel`: requires the latest open epoch matching `key` and a valid original epoch at `validFromHeight`. -/
def resolveFastPayAuthority
    (auth : RootAuthority)
    (key : OwnerId)
    (orderKeyEpoch : Nat)
    (validFromHeight : Nat)
    (usage : FastPayAuthorityUse) :
    Except OwnedTransferError EverydayEpoch :=
  match auth.epochAtStart orderKeyEpoch validFromHeight with
  | none => .error .ownerAuthFailed
  | some original =>
    let candidate : Option EverydayEpoch :=
      match usage with
      | .certificate => some original
      | .vote =>
        match auth.epochs.getLast? with
        | some last =>
          if last.epoch == auth.epoch && last.supersededAtHeight.isNone && orderKeyEpoch == last.epoch then
            some last
          else none
        | none => none
      | .cancel =>
        match auth.epochs.getLast? with
        | some last =>
          if last.epoch == auth.epoch && last.supersededAtHeight.isNone then some last
          else none
        | none => none
    match candidate with
    | some row => if row.pubkey == key then .ok row else .error .ownerAuthFailed
    | none => .error .ownerAuthFailed

private theorem closeLastEpoch_length (rotHeight : Nat) :
    ∀ l : List EverydayEpoch, (closeLastEpoch rotHeight l).length = l.length
  | [] => rfl
  | [_] => rfl
  | _ :: b :: rest => by
    simp [closeLastEpoch, closeLastEpoch_length rotHeight (b :: rest)]

private theorem closeLastEpoch_getElem_lt (rotHeight : Nat) :
    ∀ (l : List EverydayEpoch) (k : Nat),
      k + 1 < l.length →
      (closeLastEpoch rotHeight l)[k]? = l[k]?
  | [], _, h => by simp at h
  | [_], _, h => by simp at h
  | a :: b :: rest, 0, _ => by simp [closeLastEpoch]
  | a :: b :: rest, k + 1, h => by
    simp only [List.length_cons] at h
    have hlt : k + 1 < (b :: rest).length := by simp only [List.length_cons]; omega
    simpa [closeLastEpoch] using closeLastEpoch_getElem_lt rotHeight (b :: rest) k hlt

private theorem closeLastEpoch_getElem_last (rotHeight : Nat) :
    ∀ (l : List EverydayEpoch) (row : EverydayEpoch),
      l.getLast? = some row →
      (closeLastEpoch rotHeight l)[l.length - 1]? = some { row with supersededAtHeight := some rotHeight }
  | [], _, h => by simp at h
  | [x], row, h => by
    simp only [List.getLast?_singleton, Option.some.injEq] at h
    subst h
    simp [closeLastEpoch]
  | a :: b :: rest, row, h => by
    have hlast : (b :: rest).getLast? = some row := by simpa using h
    have ih := closeLastEpoch_getElem_last rotHeight (b :: rest) row hlast
    have hlen : (b :: rest).length = rest.length + 1 := rfl
    simpa [closeLastEpoch, hlen] using ih

/-- Epoch-bound certified FastPay transfer settlement combining Option D R3 authority lookup
    (`resolveFastPayAuthority` with `.certificate`) and `applyOwnedTransferCertV3`. -/
def applyEpochBoundTransferCertV3
    (auth : RootAuthority)
    (orderKeyEpoch : Nat)
    (s : LedgerState)
    (cert : FastPayCertificateV3)
    (ctx : VerificationContext)
    (vh : Nat) : Except OwnedTransferError (LedgerState × VersionFenceV1) := do
  let _ ← resolveFastPayAuthority auth cert.ownerPubkey orderKeyEpoch cert.order.recovery.validFromHeight .certificate
  applyOwnedTransferCertV3 s cert ctx vh

/-- R3 settlement preservation across everyday key rotation:
    if an epoch-bound certified FastPay transfer settles under `auth` (bound to `(account, ep)` at
    `cert.order.recovery.validFromHeight`), and the account subsequently rotates its everyday key
    at `rotHeight > cert.order.recovery.validFromHeight`, then:
    1. `resolveFastPayAuthority` for `.certificate` still succeeds in the post-rotation `auth'`, AND
    2. `applyEpochBoundTransferCertV3` settles to the exact same `(s', fence)` under `auth'`. -/
theorem certified_fastpay_settles_across_everyday_key_rotation
    {auth auth' : RootAuthority}
    {ep rotHeight : Nat}
    {newKey : OwnerId} {newGuard : Bool}
    {s s' : LedgerState} {cert : FastPayCertificateV3}
    {ctx : VerificationContext} {vh : Nat} {fence : VersionFenceV1}
    (hrot : rotateEverydayKey auth newKey newGuard rotHeight = some auth')
    (hlt : cert.order.recovery.validFromHeight < rotHeight)
    (hsettle : applyEpochBoundTransferCertV3 auth ep s cert ctx vh = .ok (s', fence)) :
    (∃ row', resolveFastPayAuthority auth' cert.ownerPubkey ep cert.order.recovery.validFromHeight .certificate = .ok row' ∧
      row'.epoch = ep ∧ row'.pubkey = cert.ownerPubkey) ∧
    applyEpochBoundTransferCertV3 auth' ep s cert ctx vh = .ok (s', fence) := by
  unfold applyEpochBoundTransferCertV3 at hsettle ⊢
  simp only [bind, Except.bind] at hsettle ⊢
  cases hres : resolveFastPayAuthority auth cert.ownerPubkey ep cert.order.recovery.validFromHeight .certificate with
  | error e => simp [hres] at hsettle
  | ok oldRow =>
    simp only [hres] at hsettle
    have hpre_and_key : auth.epochAtStart ep cert.order.recovery.validFromHeight = some oldRow ∧
        oldRow.pubkey = cert.ownerPubkey := by
      unfold resolveFastPayAuthority at hres
      cases hstart : auth.epochAtStart ep cert.order.recovery.validFromHeight with
      | none => simp [hstart] at hres
      | some orig =>
        simp only [hstart] at hres
        split at hres
        · next hpk =>
          cases hres
          exact ⟨rfl, by simpa using hpk⟩
        · cases hres
    rcases hpre_and_key with ⟨hpre, hkey⟩
    have hpost : ∃ row',
        resolveFastPayAuthority auth' cert.ownerPubkey ep cert.order.recovery.validFromHeight .certificate = .ok row' ∧
        row'.epoch = ep ∧ row'.pubkey = cert.ownerPubkey := by
      unfold rotateEverydayKey at hrot
      split at hrot
      · cases hrot
      · cases hlast : auth.epochs.getLast? with
        | none => simp [hlast] at hrot
        | some lastRow =>
          simp only [hlast] at hrot
          split at hrot
          · cases hrot
          · cases hrot
            cases ep with
            | zero => simp [RootAuthority.epochAtStart] at hpre
            | succ k =>
              simp only [RootAuthority.epochAtStart] at hpre
              cases hget : auth.epochs[k]? with
              | none => simp [hget] at hpre
              | some row =>
                simp only [hget] at hpre
                split at hpre
                · next hcond =>
                  cases hpre
                  simp only [Bool.and_eq_true, beq_iff_eq] at hcond
                  have ⟨hkl, _⟩ := List.getElem?_eq_some_iff.mp hget
                  have hclosedLen : (closeLastEpoch rotHeight auth.epochs).length = auth.epochs.length :=
                    closeLastEpoch_length rotHeight auth.epochs
                  have hlookup :
                      (closeLastEpoch rotHeight auth.epochs ++
                        [{ epoch := auth.epoch + 1, pubkey := newKey, guard := newGuard,
                           activeFromHeight := rotHeight, supersededAtHeight := none }])[k]? =
                      (closeLastEpoch rotHeight auth.epochs)[k]? := by
                    rw [List.getElem?_append_left (by omega)]
                  by_cases hlastIdx : k + 1 < auth.epochs.length
                  · have hpres := closeLastEpoch_getElem_lt rotHeight auth.epochs k hlastIdx
                    refine ⟨oldRow, ?_, hcond.1, hkey⟩
                    simp [resolveFastPayAuthority, RootAuthority.epochAtStart, hlookup, hpres, hget,
                      hcond.1, hcond.2, hkey]
                  · have hkeq : k = auth.epochs.length - 1 := by omega
                    have hrowLast : oldRow = lastRow := by
                      have hgl : auth.epochs[auth.epochs.length - 1]? = some lastRow := by
                        rw [List.getLast?_eq_getElem?] at hlast
                        exact hlast
                      rw [hkeq, hgl] at hget
                      cases hget; rfl
                    have hclosedLast := closeLastEpoch_getElem_last rotHeight auth.epochs lastRow hlast
                    rw [← hkeq] at hclosedLast
                    have hactFrom : cert.order.recovery.validFromHeight ≥ oldRow.activeFromHeight := by
                      have hc := hcond.2
                      unfold EverydayEpoch.contains at hc
                      simp only [Bool.and_eq_true, decide_eq_true_eq] at hc
                      exact hc.1
                    refine ⟨{ lastRow with supersededAtHeight := some rotHeight }, ?_, ?_, ?_⟩
                    · simp [resolveFastPayAuthority, RootAuthority.epochAtStart, hlookup, hclosedLast,
                        ← hrowLast, hcond.1, EverydayEpoch.contains, hactFrom, hlt, hkey]
                    · simpa [← hrowLast] using hcond.1
                    · simpa [← hrowLast] using hkey
                · cases hpre
    rcases hpost with ⟨row', hres', hep', hpk'⟩
    exact ⟨⟨row', hres', hep', hpk'⟩, by simp [hres', hsettle]⟩

/-- Once an everyday key epoch is superseded by `rotateEverydayKey`, any uncertified `.vote`
    request targeting the old epoch (`orderKeyEpoch ≤ auth.epoch`) is rejected with `.ownerAuthFailed`. -/
theorem uncertified_vote_rejected_after_epoch_supersede
    {auth auth' : RootAuthority} {newKey : OwnerId} {newGuard : Bool} {rotHeight : Nat}
    {key : OwnerId} {orderKeyEpoch validFromHeight : Nat}
    (hrot : rotateEverydayKey auth newKey newGuard rotHeight = some auth')
    (hold : orderKeyEpoch ≤ auth.epoch) :
    resolveFastPayAuthority auth' key orderKeyEpoch validFromHeight .vote = .error .ownerAuthFailed := by
  unfold rotateEverydayKey at hrot
  split at hrot
  · cases hrot
  · cases hlast : auth.epochs.getLast? with
    | none => simp [hlast] at hrot
    | some lastRow =>
      simp only [hlast] at hrot
      split at hrot
      · cases hrot
      · cases hrot
        unfold resolveFastPayAuthority
        cases hstart : RootAuthority.epochAtStart
            { auth with
              epochs := closeLastEpoch rotHeight auth.epochs ++
                [{ epoch := auth.epoch + 1, pubkey := newKey, guard := newGuard,
                   activeFromHeight := rotHeight, supersededAtHeight := none }],
              epoch := auth.epoch + 1 }
            orderKeyEpoch validFromHeight with
        | none => rfl
        | some orig =>
          have hne : (orderKeyEpoch == auth.epoch + 1) = false := by
            simp only [beq_eq_false_iff_ne]
            omega
          simp [List.getLast?_append, hne]

/-- Everyday spend guard (budget cap):
    when a `SpendingMeter` has `limit = some lim`, any positive debit at a valid height/width
    that exceeds the window's remaining allowance is blocked with `.guardLimitExceeded`. -/
theorem fastpay_guard_blocks_everyday_spend_above_limit
    {m : SpendingMeter} {lim height width debit : Nat}
    (hlim : m.limit = some lim)
    (hh : height > 0)
    (hw : width > 0)
    (hdeb : debit > 0)
    (hwin : (height - 1) / width ≥ m.window)
    (hover : (if m.window == (height - 1) / width then m.used else 0) + debit > lim) :
    m.afterDebit height width debit = .error .guardLimitExceeded := by
  unfold SpendingMeter.afterDebit
  have hh0 : (height == 0) = false := beq_false_of_ne (by omega)
  have hw0 : (width == 0) = false := beq_false_of_ne (by omega)
  have hnotlt : ¬ ((height - 1) / width < m.window) := Nat.not_lt.mpr hwin
  have hdeb0 : (debit != 0) = true := by
    simp only [bne_iff_ne, ne_eq]
    omega
  simp only [hh0, hw0, hnotlt, hlim, hdeb0, Bool.or_self, Bool.false_eq_true, ↓reduceIte,
    Bool.and_true, decide_eq_true_eq]
  simp only [hover, ↓reduceIte]

/-- FastPay deposit guard check when `guard = true` requires root co-signature
    (`apply_owned_deposit_v1` in `crates/execution/src/owned_transfer.rs`). -/
def checkFastPayDepositGuard
    (auth : RootAuthority)
    (height width debit : Nat)
    (rootApprovalValid : Bool) : Except OwnedTransferError SpendingMeter :=
  let guarded :=
    match auth.epochs.getLast? with
    | some row => row.guard
    | none => false
  if guarded then
    if rootApprovalValid then .ok auth.spending
    else .error .ownerAuthFailed
  else
    match auth.spending.afterDebit height width debit with
    | .ok meter => .ok meter
    | .error _ => .error .notConserved

/-- When the active epoch has `guard = true`, an everyday-only deposit (without root approval)
    is blocked with `.ownerAuthFailed`. -/
theorem fastpay_guard_enabled_requires_root_approval
    {auth : RootAuthority} {lastRow : EverydayEpoch} {height width debit : Nat}
    (hlast : auth.epochs.getLast? = some lastRow)
    (hguard : lastRow.guard = true) :
    checkFastPayDepositGuard auth height width debit false = .error .ownerAuthFailed := by
  simp [checkFastPayDepositGuard, hlast, hguard]

/-- Owned object enriched with its optional Option D root owner address
    (`OwnedObject.owner_address` in `account_owned_asset_types.rs`). -/
structure RootOwnedObject where
  base         : OwnedObject
  ownerAddress : Option AddrId
  deriving Repr, DecidableEq

/-- Common root owner across all consumed input objects
    (`common_input_owner` in `crates/execution/src/owned_transfer.rs`). -/
def commonInputOwner : List RootOwnedObject → Option AddrId
  | [] => none
  | first :: rest =>
    match first.ownerAddress with
    | none => none
    | some addr =>
      if rest.all (fun o => o.ownerAddress == some addr) then some addr
      else none

/-- Construct the unwrap change object when `inputValue > amount + fee`
    (`settle_fastpay_unwrap` in `crates/execution/src/owned_transfer.rs`). -/
def makeUnwrapChangeObject (s : LedgerState)
    (consumed : List RootOwnedObject)
    (changeId : ObjectId)
    (ownerKey : OwnerId)
    (asset : AssetId)
    (inputValue amount fee : Nat) : Option RootOwnedObject :=
  if inputValue > amount + fee then
    some
      { base :=
          { id := changeId
            version := mintVersion s changeId
            owner := ownerKey
            value := inputValue - (amount + fee)
            asset := asset }
        ownerAddress := commonInputOwner consumed }
  else none

/-- Any change object minted by an owned unwrap preserves the root owner address
    shared by its consumed input objects (`common_input_owner` invariant). -/
theorem change_object_preserves_root_owner (s : LedgerState)
    {consumed : List RootOwnedObject} {rootOwner : AddrId}
    {changeId : ObjectId} {ownerKey : OwnerId} {asset : AssetId}
    {inputValue amount fee : Nat}
    (hne : consumed ≠ [])
    (hall : ∀ o ∈ consumed, o.ownerAddress = some rootOwner)
    (hchg : inputValue > amount + fee) :
    ∃ chg,
      makeUnwrapChangeObject s consumed changeId ownerKey asset inputValue amount fee = some chg ∧
      chg.ownerAddress = some rootOwner ∧
      chg.base.value = inputValue - (amount + fee) ∧
      chg.base.version = mintVersion s changeId := by
  cases consumed with
  | nil => exact absurd rfl hne
  | cons first rest =>
    have hfirst : first.ownerAddress = some rootOwner := hall first List.mem_cons_self
    have hrest : rest.all (fun o => o.ownerAddress == some rootOwner) = true := by
      rw [List.all_eq_true]
      intro o ho
      have := hall o (List.mem_cons_of_mem first ho)
      simp [this]
    have hcommon : commonInputOwner (first :: rest) = some rootOwner := by
      simp [commonInputOwner, hfirst, hrest]
    refine ⟨{ base := { id := changeId, version := mintVersion s changeId, owner := ownerKey,
                        value := inputValue - (amount + fee), asset := asset },
              ownerAddress := some rootOwner }, ?_, rfl, rfl, rfl⟩
    simp [makeUnwrapChangeObject, hchg, hcommon]


/-! ## Section 4: Sui-Inspired Minimum FastPay Fee Floor (`fastpay_minimum_fee_atoms`) -/

/-- Base fee constant (`FASTPAY_MIN_BASE_FEE_ATOMS = 25`, `crates/types/src/core_chain.rs`). -/
def fastpayMinBaseFeeAtoms : Nat := 25

/-- Byte quantum (`FASTPAY_FEE_BYTE_QUANTUM = 512`). -/
def fastpayFeeByteQuantum : Nat := 512

/-- Fee per byte quantum (`FASTPAY_FEE_PER_BYTE_QUANTUM_ATOMS = 1`). -/
def fastpayFeePerByteQuantumAtoms : Nat := 1

/-- Net new-object creation fee (`FASTPAY_FEE_PER_NEW_OBJECT_ATOMS = 1_000`). -/
def fastpayFeePerNewObjectAtoms : Nat := 1000

/-- Per-input consumption fee (`FASTPAY_FEE_PER_INPUT_ATOMS = 1`). -/
def fastpayFeePerInputAtoms : Nat := 1

/-- Ceiling division matching Rust `usize::div_ceil` for positive `d`. -/
def divCeil (n d : Nat) : Nat :=
  (n + d - 1) / d

/-- Sui-inspired minimum FastPay fee formula (`fastpay_minimum_fee_atoms` in `owned_transfer.rs`):
    `25 + ceil(bytes / 512) * 1 + max(0, outputs - inputs) * 1000 + inputs * 1`. -/
def fastpayMinimumFeeAtoms (weightBytes inputsConsumed outputsCreated : Nat) : Nat :=
  fastpayMinBaseFeeAtoms +
  divCeil weightBytes fastpayFeeByteQuantum * fastpayFeePerByteQuantumAtoms +
  (outputsCreated - inputsConsumed) * fastpayFeePerNewObjectAtoms +
  inputsConsumed * fastpayFeePerInputAtoms

/-- The minimum FastPay fee is always at least `25` atoms (strictly positive). -/
theorem fastpayMinimumFeeAtoms_pos (weightBytes inputsConsumed outputsCreated : Nat) :
    fastpayMinimumFeeAtoms weightBytes inputsConsumed outputsCreated ≥ 25 ∧
    0 < fastpayMinimumFeeAtoms weightBytes inputsConsumed outputsCreated := by
  unfold fastpayMinimumFeeAtoms fastpayMinBaseFeeAtoms
  omega

/-- The minimum FastPay fee is monotone in serialized `weightBytes`. -/
theorem fastpayMinimumFeeAtoms_mono_bytes
    {b1 b2 : Nat} (inputsConsumed outputsCreated : Nat)
    (hle : b1 ≤ b2) :
    fastpayMinimumFeeAtoms b1 inputsConsumed outputsCreated ≤
      fastpayMinimumFeeAtoms b2 inputsConsumed outputsCreated := by
  unfold fastpayMinimumFeeAtoms divCeil fastpayFeeByteQuantum fastpayFeePerByteQuantumAtoms
  have hdiv : (b1 + 512 - 1) / 512 ≤ (b2 + 512 - 1) / 512 :=
    Nat.div_le_div_right (by omega)
  omega

/-- The minimum FastPay fee is monotone in `outputsCreated`. -/
theorem fastpayMinimumFeeAtoms_mono_outputs
    (weightBytes inputsConsumed : Nat) {o1 o2 : Nat}
    (hle : o1 ≤ o2) :
    fastpayMinimumFeeAtoms weightBytes inputsConsumed o1 ≤
      fastpayMinimumFeeAtoms weightBytes inputsConsumed o2 := by
  unfold fastpayMinimumFeeAtoms fastpayFeePerNewObjectAtoms
  have hsub : o1 - inputsConsumed ≤ o2 - inputsConsumed := Nat.sub_le_sub_right hle inputsConsumed
  have hmul : (o1 - inputsConsumed) * 1000 ≤ (o2 - inputsConsumed) * 1000 :=
    Nat.mul_le_mul_right 1000 hsub
  omega

/-- Joint monotonicity in both `weightBytes` and `outputsCreated`. -/
theorem fastpayMinimumFeeAtoms_mono_bytes_outputs
    {b1 b2 o1 o2 : Nat} (inputsConsumed : Nat)
    (hb : b1 ≤ b2) (ho : o1 ≤ o2) :
    fastpayMinimumFeeAtoms b1 inputsConsumed o1 ≤
      fastpayMinimumFeeAtoms b2 inputsConsumed o2 :=
  Nat.le_trans
    (fastpayMinimumFeeAtoms_mono_bytes inputsConsumed o1 hb)
    (fastpayMinimumFeeAtoms_mono_outputs b2 inputsConsumed ho)

/-- Any order that grows the owned-object set (`outputs > inputs`) pays at least the `1,000`-atom
    net new-object surcharge on top of the `25`-atom base floor. -/
theorem fastpayMinimumFeeAtoms_net_new_object_surcharge
    {weightBytes inputsConsumed outputsCreated : Nat}
    (hgrow : outputsCreated > inputsConsumed) :
    fastpayMinimumFeeAtoms weightBytes inputsConsumed outputsCreated ≥ 1025 := by
  unfold fastpayMinimumFeeAtoms fastpayMinBaseFeeAtoms fastpayFeePerNewObjectAtoms
  have hsub : outputsCreated - inputsConsumed ≥ 1 := by omega
  have hmul : (outputsCreated - inputsConsumed) * 1000 ≥ 1000 := by omega
  omega

/-- Exact match with all five Rust regression test vectors in `train_a_regression_tests.rs`. -/
theorem fastpayMinimumFeeAtoms_regression_vectors :
    fastpayMinimumFeeAtoms (4 * 256) 2048 0 = 2075 ∧
    fastpayMinimumFeeAtoms 500 1 1 = 27 ∧
    fastpayMinimumFeeAtoms 700 1 2 = 1028 ∧
    fastpayMinimumFeeAtoms 1200 5 1 = 33 ∧
    fastpayMinimumFeeAtoms 400 1 0 = 27 := by
  decide

end FastPayV3
