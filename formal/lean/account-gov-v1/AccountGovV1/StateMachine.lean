import AccountGovV1.Types

/-!
# AccountGovV1.StateMachine

Deterministic transition semantics and structural invariants for Option D
dual-scheme root/everyday account governance (`SLH-DSA-SHA2-256s` root +
`ML-DSA-87` / `SLH-DSA-SHAKE-256s` everyday keys).

Models:
- `crates/execution/src/root_accounts.rs` (`apply_control`, `advance_epoch`,
  `apply_fastpay_guard`)
- `crates/execution/src/entrypoints.rs` (`verify_account_signature`,
  `verify_appointed_key`, `meter_native_debit`)
- `crates/execution/src/owned_transfer.rs` (`apply_owned_deposit_for_profile`
  R1 wrap-boundary guard)
- `crates/execution/src/deposit_authority.rs` (`VerifiedDeposit::verify`)
-/

namespace AccountGovV1

/-- Close the tail epoch at `height` if it is currently open; leave already-closed
    epochs untouched. Preserves list length and all prior epochs. -/
def closeTail : List KeyEpoch → Nat → List KeyEpoch
  | [], _ => []
  | [e], height =>
      match e.supersededAtHeight with
      | none => [{ e with supersededAtHeight := some height }]
      | some _ => [e]
  | e :: rest, height => e :: closeTail rest height

/-- Currently open (un-superseded) epochs in the account history. -/
def openEpochs (es : List KeyEpoch) : List KeyEpoch :=
  es.filter (fun e => e.supersededAtHeight.isNone)

/-- Epochs active at a given block `height`. -/
def activeEpochsAt (es : List KeyEpoch) (height : Nat) : List KeyEpoch :=
  es.filter (fun e => e.contains height)

/-- True iff the primary everyday scheme (`ML-DSA-87`) has reached its retirement height. -/
def everydayRetired (s : AccountState) (height : Nat) : Bool :=
  match s.everydayRetirementHeight with
  | none => false
  | some r => decide (r ≤ height)

/-- True iff `scheme` is permitted for appointment or everyday signing at `height`. -/
def allowsAppointment (s : AccountState) (scheme : SignatureScheme) (height : Nat) : Bool :=
  match scheme with
  | .mlDsa87 => !everydayRetired s height
  | .slhDsaShake256s => true
  | .slhDsaSha2_256s => false

/-- True iff the account must use root-only recovery mode at `height`
    (`LedgerState::requires_account_recovery`). -/
def requiresAccountRecovery (s : AccountState) (height : Nat) : Bool :=
  everydayRetired s height &&
    match s.authority.everydayScheme with
    | none => true
    | some .mlDsa87 => true
    | some .slhDsaShake256s => false
    | some .slhDsaSha2_256s => true

/-- Initialize a fresh canonical Option D root account at epoch 0 (before first appointment). -/
def initAccount (addr : RootAddress) (rootPublicKeyHex : String) (windowWidth : Nat)
    (retirementHeight : Option Nat := none) : Except String AccountState :=
  if !addr.isCanonical then
    Except.error "non_canonical_root_address"
  else if rootPublicKeyHex == "" then
    Except.error "empty_root_public_key"
  else if windowWidth == 0 then
    Except.error "zero_window_width"
  else
    Except.ok {
      address := addr
      authority := {
        rootPublicKeyHex := rootPublicKeyHex
        everydayScheme := none
        activeEverydayKey := none
        epoch := 0
        rootSequence := 0
        everydaySequence := 0
        guard := FastPayGuardConfig.default
        spending := SpendingMeter.default
        epochs := []
        revoked := false
      }
      windowWidth := windowWidth
      lastHeight := 0
      everydayRetirementHeight := retirementHeight
    }

/-- Verify that an outer envelope carries a valid root `SLH-DSA-SHA2-256s` signature
    matching the account's immutable root public key and next root sequence. -/
def verifyRootEnvelope (s : AccountState) (env : SignedEnvelope) : Except String Unit :=
  if env.signerScheme != .slhDsaSha2_256s then
    Except.error "bad_root_scheme"
  else if env.signerKeyHex != s.authority.rootPublicKeyHex then
    Except.error "sender_mismatch"
  else if !env.signatureValid then
    Except.error "bad_signature"
  else if env.claimedSequence != s.authority.rootSequence + 1 then
    Except.error "invalid_root_sequence"
  else
    Except.ok ()

/-- Boolean authorization predicate for an everyday-signed consensus transaction. -/
def canAuthorizeEverydayTx (s : AccountState) (env : SignedEnvelope) (height : Nat) : Bool :=
  !s.authority.revoked &&
  s.authority.epoch != 0 &&
  env.claimedEpoch == s.authority.epoch &&
  env.signerScheme.isEveryday &&
  allowsAppointment s env.signerScheme height &&
  s.authority.everydayScheme == some env.signerScheme &&
  s.authority.activeEverydayKey == some env.signerKeyHex &&
  env.signatureValid &&
  env.claimedSequence == s.authority.everydaySequence + 1

/-- Transition 1: `AppointEverydayKey` (initial `epoch = 0 -> 1` and rotations
    `epoch -> epoch + 1`, matching `apply_control` in `crates/execution/src/root_accounts.rs`). -/
def applyAppointEverydayKey (s : AccountState) (env : SignedEnvelope)
    (op : EverydayKeyAppointment) (height : Nat) : Except String AccountState :=
  match verifyRootEnvelope s env with
  | Except.error err => Except.error err
  | Except.ok () =>
    if height < s.lastHeight then
      Except.error "height_regression"
    else if op.account != s.address then
      Except.error "account_mismatch"
    else if op.epoch != s.authority.epoch then
      Except.error "bad_key_epoch"
    else if !op.everydayScheme.isEveryday then
      Except.error "bad_everyday_scheme"
    else if !allowsAppointment s op.everydayScheme height then
      Except.error "everyday_scheme_retired"
    else if s.authority.epoch == 0 && op.everydayScheme != .mlDsa87 then
      Except.error "first_appointment_requires_mldsa87"
    else if s.authority.epoch != 0 && op.initialLimit.isSome then
      Except.error "initial_limit_only_on_first_appointment"
    else if op.everydayPublicKeyHex == "" || op.everydayPublicKeyHex == s.authority.rootPublicKeyHex then
      Except.error "bad_everyday_key"
    else if !op.consentValid then
      Except.error "invalid_appointment_consent"
    else
      let nextEpoch := s.authority.epoch + 1
      let nextSpending :=
        if s.authority.epoch == 0 then
          { s.authority.spending with limit := op.initialLimit }
        else
          s.authority.spending
      let nextGuard :=
        if s.authority.epoch == 0 then
          { enabled := op.initialLimit.isSome, spendingLimit := op.initialLimit }
        else
          s.authority.guard
      let closed := closeTail s.authority.epochs height
      let newRow : KeyEpoch := {
        epoch := nextEpoch
        scheme := op.everydayScheme
        publicKeyHex := op.everydayPublicKeyHex
        guard := nextGuard.enabled
        activeFromHeight := height
        supersededAtHeight := none
      }
      Except.ok {
        s with
        authority := {
          s.authority with
          everydayScheme := some op.everydayScheme
          activeEverydayKey := some op.everydayPublicKeyHex
          epoch := nextEpoch
          rootSequence := s.authority.rootSequence + 1
          guard := nextGuard
          spending := nextSpending
          epochs := closed ++ [newRow]
          revoked := false
        }
        lastHeight := height
      }

/-- Transition 2: `RevokeEverydayKey` (root-signed emergency revocation closing the
    currently active everyday epoch without appointing a replacement key). -/
def applyRevokeEverydayKey (s : AccountState) (env : SignedEnvelope)
    (account : RootAddress) (expectedEpoch : Nat) (height : Nat) : Except String AccountState :=
  match verifyRootEnvelope s env with
  | Except.error err => Except.error err
  | Except.ok () =>
    if height < s.lastHeight then
      Except.error "height_regression"
    else if account != s.address then
      Except.error "account_mismatch"
    else if s.authority.epoch == 0 || s.authority.revoked then
      Except.error "no_active_everyday_key"
    else if expectedEpoch != s.authority.epoch then
      Except.error "bad_key_epoch"
    else
      Except.ok {
        s with
        authority := {
          s.authority with
          everydayScheme := none
          activeEverydayKey := none
          rootSequence := s.authority.rootSequence + 1
          epochs := closeTail s.authority.epochs height
          revoked := true
        }
        lastHeight := height
      }

/-- Transition 3: `EditFastPayGuard` (root-signed guard/cap policy edit, advancing
    the epoch to invalidate stale everyday intents, matching `apply_fastpay_guard`). -/
def applyEditFastPayGuard (s : AccountState) (env : SignedEnvelope)
    (edit : FastPayGuardEdit) (height : Nat) : Except String AccountState :=
  match verifyRootEnvelope s env with
  | Except.error err => Except.error err
  | Except.ok () =>
    if height < s.lastHeight then
      Except.error "height_regression"
    else if edit.account != s.address then
      Except.error "account_mismatch"
    else if s.authority.epoch == 0 || s.authority.revoked then
      Except.error "no_active_everyday_key"
    else if edit.epoch != s.authority.epoch then
      Except.error "bad_key_epoch"
    else
      match s.authority.activeEverydayKey, s.authority.everydayScheme with
      | some keyHex, some scheme =>
        let newLimit := edit.effectiveLimit
        if s.authority.guard.enabled == edit.enabled && s.authority.spending.limit == newLimit then
          Except.error "bad_guard_edit"
        else
          let nextEpoch := s.authority.epoch + 1
          let closed := closeTail s.authority.epochs height
          let newRow : KeyEpoch := {
            epoch := nextEpoch
            scheme := scheme
            publicKeyHex := keyHex
            guard := edit.enabled
            activeFromHeight := height
            supersededAtHeight := none
          }
          Except.ok {
            s with
            authority := {
              s.authority with
              epoch := nextEpoch
              rootSequence := s.authority.rootSequence + 1
              guard := { enabled := edit.enabled, spendingLimit := newLimit }
              spending := { s.authority.spending with limit := newLimit }
              epochs := closed ++ [newRow]
            }
            lastHeight := height
          }
      | _, _ => Except.error "no_active_everyday_key"

/-- Transition 4: `CheckEverydaySpend` (everyday-key signed transaction authorization
    with `SpendingMeter` window accounting). -/
def applyCheckEverydaySpend (s : AccountState) (env : SignedEnvelope)
    (debit : Nat) (height : Nat) : Except String AccountState :=
  if height < s.lastHeight then
    Except.error "height_regression"
  else if !canAuthorizeEverydayTx s env height then
    Except.error "everyday_auth_failed"
  else
    match s.authority.spending.afterDebit height s.windowWidth debit with
    | Except.error err => Except.error err
    | Except.ok nextMeter =>
      Except.ok {
        s with
        authority := {
          s.authority with
          everydaySequence := s.authority.everydaySequence + 1
          spending := nextMeter
        }
        lastHeight := height
      }

/-- Transition 5: `VerifyDepositWitness` (R1 wrap-boundary guard for `OwnedDeposit`,
    matching `apply_owned_deposit_for_profile` in `crates/execution/src/owned_transfer.rs`).
    Guarded accounts fail closed without a valid SLH-DSA-256s root cosignature tail;
    unguarded accounts must omit the root tail and meter the debit. -/
def applyVerifyDepositWitness (s : AccountState) (w : DepositWitness)
    (debit : Nat) (height : Nat) : Except String AccountState :=
  if height < s.lastHeight then
    Except.error "height_regression"
  else if w.account != s.address then
    Except.error "account_mismatch"
  else if s.authority.revoked || s.authority.epoch == 0 then
    Except.error "no_active_everyday_key"
  else if w.epoch != s.authority.epoch then
    Except.error "bad_key_epoch"
  else if w.everydayScheme != .mlDsa87 || s.authority.everydayScheme != some .mlDsa87 then
    Except.error "bad_everyday_scheme"
  else if everydayRetired s (height + 1) then
    Except.error "everyday_scheme_retired"
  else if s.authority.activeEverydayKey != some w.everydayKeyHex then
    Except.error "sender_mismatch"
  else if !w.everydaySigValid then
    Except.error "bad_everyday_signature"
  else if w.sequence != s.authority.everydaySequence + 1 then
    Except.error "invalid_sequence"
  else if s.authority.guard.enabled then
    if !w.rootTailPresent || w.rootKeyHex != s.authority.rootPublicKeyHex || !w.rootSigValid then
      Except.error "guard_requires_root_witness"
    else
      Except.ok {
        s with
        authority := {
          s.authority with
          everydaySequence := s.authority.everydaySequence + 1
        }
        lastHeight := height
      }
  else
    if w.rootTailPresent then
      Except.error "unexpected_root_tail"
    else
      match s.authority.spending.afterDebit height s.windowWidth debit with
      | Except.error err => Except.error err
      | Except.ok nextMeter =>
        Except.ok {
          s with
          authority := {
            s.authority with
            everydaySequence := s.authority.everydaySequence + 1
            spending := nextMeter
          }
          lastHeight := height
        }

/-- Transition 6: `VerifyDirectDeposit` (`VerifiedDeposit::verify` in
    `crates/execution/src/deposit_authority.rs`). Enforces mutual exclusivity between
    dual everyday+root mode (pre-retirement) and root-only recovery mode (at/after retirement). -/
def applyVerifyDirectDeposit (s : AccountState) (w : DirectDepositWitness)
    (height : Nat) : Except String AccountState :=
  if height < s.lastHeight then
    Except.error "height_regression"
  else if w.account != s.address then
    Except.error "account_mismatch"
  else if w.rootKeyHex != s.authority.rootPublicKeyHex then
    Except.error "root_key_mismatch"
  else if w.epoch != s.authority.epoch then
    Except.error "bad_key_epoch"
  else if w.sequence != s.authority.rootSequence + 1 then
    Except.error "invalid_root_sequence"
  else if !w.rootSigValid then
    Except.error "bad_root_signature"
  else
    let needsRecovery := requiresAccountRecovery s height
    match w.mode with
    | .dual =>
      if needsRecovery then
        Except.error "recovery_mode_required"
      else if s.authority.revoked || s.authority.epoch == 0 then
        Except.error "no_active_everyday_key"
      else
        match s.authority.everydayScheme, s.authority.activeEverydayKey with
        | some scheme, some activeKey =>
          if !allowsAppointment s scheme height then
            Except.error "everyday_scheme_retired"
          else if w.everydayKeyHex != some activeKey || !w.everydaySigValid then
            Except.error "bad_everyday_signature"
          else
            Except.ok {
              s with
              authority := {
                s.authority with
                rootSequence := s.authority.rootSequence + 1
              }
              lastHeight := height
            }
        | _, _ => Except.error "no_active_everyday_key"
    | .rootOnly =>
      if !needsRecovery then
        Except.error "dual_mode_required"
      else if w.everydayKeyHex.isSome then
        Except.error "unexpected_everyday_key"
      else
        Except.ok {
          s with
          authority := {
            s.authority with
            rootSequence := s.authority.rootSequence + 1
          }
          lastHeight := height
        }

/-- Single-step dispatch over all account governance actions. -/
def step (s : AccountState) : AccountGovernanceAction → Except String AccountState
  | .appointEverydayKey env op height => applyAppointEverydayKey s env op height
  | .revokeEverydayKey env acct expectedEpoch height =>
      applyRevokeEverydayKey s env acct expectedEpoch height
  | .editFastPayGuard env edit height => applyEditFastPayGuard s env edit height
  | .checkEverydaySpend env debit height => applyCheckEverydaySpend s env debit height
  | .verifyDepositWitness w debit height => applyVerifyDepositWitness s w debit height
  | .verifyDirectDeposit w height => applyVerifyDirectDeposit s w height

/-- Multi-step deterministic trace execution. -/
def steps (s : AccountState) : List AccountGovernanceAction → Except String AccountState
  | [] => Except.ok s
  | act :: rest =>
    match step s act with
    | Except.error err => Except.error err
    | Except.ok s' => steps s' rest

/-! ## Structural History Predicates & State Invariant -/

/-- Every epoch in `es` is closed with `activeFromHeight ≤ endH ≤ bound`. -/
def AllClosedBefore (es : List KeyEpoch) (bound : Nat) : Prop :=
  ∀ e ∈ es, ∃ endH, e.supersededAtHeight = some endH ∧
    e.activeFromHeight ≤ endH ∧ endH ≤ bound

/-- Every epoch in `es` starts at or before `maxH`, and any closed end height
    satisfies `activeFromHeight ≤ endH ≤ maxH`. -/
def AllBoundsBefore (es : List KeyEpoch) (maxH : Nat) : Prop :=
  ∀ e ∈ es, e.activeFromHeight ≤ maxH ∧
    ∀ endH, e.supersededAtHeight = some endH → e.activeFromHeight ≤ endH ∧ endH ≤ maxH

/-- Pairwise disjointness of active height intervals across the epoch history. -/
def DisjointHeights : List KeyEpoch → Prop
  | [] => True
  | e :: rest =>
    (∀ e' ∈ rest, ∀ h, e.contains h = true → e'.contains h = false) ∧
    DisjointHeights rest

/-- Epoch numbers in `es` are strictly consecutive starting at `base` (`1, 2, ..., k`). -/
def EpochNumbersSequential : List KeyEpoch → Nat → Prop
  | [], _ => True
  | e :: rest, base => e.epoch = base ∧ EpochNumbersSequential rest (base + 1)

/-- Well-formedness invariant for an Option D account governance state. -/
structure AccountState.Valid (s : AccountState) : Prop where
  canonicalAddr : s.address.isCanonical = true
  nonEmptyRootKey : s.authority.rootPublicKeyHex ≠ ""
  posWindowWidth : 0 < s.windowWidth
  epochsLen : s.authority.epochs.length = s.authority.epoch
  epochNumbers : EpochNumbersSequential s.authority.epochs 1
  disjoint : DisjointHeights s.authority.epochs
  bounds : AllBoundsBefore s.authority.epochs s.lastHeight
  rootSeqGeEpoch : s.authority.epoch ≤ s.authority.rootSequence
  limitSynced : s.authority.guard.spendingLimit = s.authority.spending.limit
  historyShape :
    if s.authority.revoked then
      AllClosedBefore s.authority.epochs s.lastHeight ∧
      s.authority.activeEverydayKey = none ∧
      s.authority.everydayScheme = none
    else if s.authority.epoch = 0 then
      s.authority.epochs = [] ∧
      s.authority.activeEverydayKey = none ∧
      s.authority.everydayScheme = none
    else
      ∃ init last,
        s.authority.epochs = init ++ [last] ∧
        AllClosedBefore init last.activeFromHeight ∧
        last.supersededAtHeight = none ∧
        s.authority.activeEverydayKey = some last.publicKeyHex ∧
        s.authority.everydayScheme = some last.scheme ∧
        s.authority.guard.enabled = last.guard ∧
        last.scheme.isEveryday = true

/-- Decidable runtime mirror of key structural invariants for `Main.lean` trace checks. -/
def AccountState.checkValidBool (s : AccountState) : Bool :=
  let openCount := (openEpochs s.authority.epochs).length
  let expectedOpen := if s.authority.revoked || s.authority.epoch == 0 then 0 else 1
  let epochNumsOk :=
    (s.authority.epochs.zip (List.range s.authority.epochs.length)).all
      (fun (e, idx) => e.epoch == idx + 1)
  s.address.isCanonical &&
  s.authority.rootPublicKeyHex != "" &&
  s.windowWidth > 0 &&
  s.authority.epochs.length == s.authority.epoch &&
  epochNumsOk &&
  openCount == expectedOpen &&
  s.authority.epoch ≤ s.authority.rootSequence &&
  s.authority.guard.spendingLimit == s.authority.spending.limit

end AccountGovV1
