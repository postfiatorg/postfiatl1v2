/-!
# AccountGovV1.Types

Core domain types for the Option D Dual-Scheme Root / Everyday Account
Governance model (`SLH-DSA-SHA2-256s` offline root authority + `ML-DSA-87` /
`SLH-DSA-SHAKE-256s` everyday key appointments, `KeyEpoch`, `SpendingMeter`,
`FastPayGuardConfig` / `FastPayGuardEdit`, `DepositWitness`, and governance
actions).

Models the Rust definitions in:
- `crates/types/src/root_accounts.rs`
- `crates/types/src/root_accounts/address.rs`
- `crates/types/src/root_accounts/deposit.rs`
- `crates/types/src/account_owned_asset_types.rs`
- `crates/types/src/transactions_mempool_receipts.rs`
-/

namespace AccountGovV1

/-- Post-quantum signature schemes in the Option D dual-scheme account profile. -/
inductive SignatureScheme where
  /-- Offline root authority (`ROOT = SLH-DSA-SHA2-256s`). -/
  | slhDsaSha2_256s
  /-- Primary everyday signing scheme (`EVERYDAY = ML-DSA-87`). -/
  | mlDsa87
  /-- Post-retirement everyday successor (`SUCCESSOR = SLH-DSA-SHAKE-256s`). -/
  | slhDsaShake256s
  deriving DecidableEq, Repr

/-- True iff the scheme is the offline root signature scheme (`SLH-DSA-SHA2-256s`). -/
def SignatureScheme.isRoot : SignatureScheme → Bool
  | .slhDsaSha2_256s => true
  | _ => false

/-- True iff the scheme is an everyday signing scheme (`ML-DSA-87` or `SLH-DSA-SHAKE-256s`). -/
def SignatureScheme.isEveryday : SignatureScheme → Bool
  | .mlDsa87 => true
  | .slhDsaShake256s => true
  | .slhDsaSha2_256s => false

/-- Hash algorithm family binding root addresses and intents (`ChainHash`). -/
inductive ChainHash where
  | sha3_384
  | sha384
  deriving DecidableEq, Repr

/-- Lowercase ASCII hex digit predicate matching `RootAddress::is_canonical`. -/
def isLowerHexChar (c : Char) : Bool :=
  ('0' ≤ c && c ≤ '9') || ('a' ≤ c && c ≤ 'f')

/-- Canonical `pf<64-hex>` root account address (`RootAddress`). -/
structure RootAddress where
  raw : String
  deriving DecidableEq, Repr

/-- Exact mirror of `RootAddress::is_canonical`: prefix `"pf"` followed by 64 lowercase hex digits. -/
def RootAddress.isCanonical (addr : RootAddress) : Bool :=
  match addr.raw.toList with
  | 'p' :: 'f' :: rest => rest.length == 64 && rest.all isLowerHexChar
  | _ => false

/-- One append-only record in an account's everyday key epoch history
    (`EverydayEpoch` in `crates/types/src/root_accounts.rs`).
    Active on the half-open height interval `[activeFromHeight, supersededAtHeight)`. -/
structure KeyEpoch where
  epoch : Nat
  scheme : SignatureScheme
  publicKeyHex : String
  guard : Bool
  activeFromHeight : Nat
  supersededAtHeight : Option Nat
  deriving DecidableEq, Repr

/-- Exact mirror of `EverydayEpoch::contains`. -/
def KeyEpoch.contains (e : KeyEpoch) (height : Nat) : Bool :=
  decide (e.activeFromHeight ≤ height) &&
    match e.supersededAtHeight with
    | none => true
    | some endH => decide (height < endH)

/-- Gross native debits authorized by the everyday key during one block window
    (`SpendingMeter` in `crates/types/src/root_accounts.rs`). -/
structure SpendingMeter where
  limit : Option Nat
  window : Nat
  used : Nat
  deriving DecidableEq, Repr

def SpendingMeter.default : SpendingMeter :=
  { limit := none, window := 0, used := 0 }

/-- Exact transition semantics of `SpendingMeter::after_debit`
    (`crates/types/src/root_accounts.rs`).
    Computes `window = (height - 1) / width`, fails closed on zero height, zero
    width, or window rollback, resets `used` on a new window, and rejects any
    positive debit that would push cumulative window spend above `limit`. -/
def SpendingMeter.afterDebit (m : SpendingMeter) (height width debit : Nat) :
    Except String SpendingMeter :=
  if height == 0 || width == 0 then
    Except.error "bad_guard_height"
  else
    let win := (height - 1) / width
    if win < m.window then
      Except.error "bad_guard_height"
    else
      let prior := if m.window == win then m.used else 0
      let nextUsed := prior + debit
      let exceeded :=
        match m.limit with
        | none => false
        | some cap => decide (cap < nextUsed) && decide (debit ≠ 0)
      if exceeded then
        Except.error "guard_limit_exceeded"
      else
        Except.ok { limit := m.limit, window := win, used := nextUsed }

/-- FastPay wrap-boundary guard & spending cap configuration for an account. -/
structure FastPayGuardConfig where
  enabled : Bool
  spendingLimit : Option Nat
  deriving DecidableEq, Repr

def FastPayGuardConfig.default : FastPayGuardConfig :=
  { enabled := false, spendingLimit := none }

/-- Root-authorized guard policy edit (`FastPayGuardEdit` in
    `crates/types/src/transactions_mempool_receipts.rs`). -/
structure FastPayGuardEdit where
  account : RootAddress
  epoch : Nat
  enabled : Bool
  limit : Option Nat
  deriving DecidableEq, Repr

/-- Exact mirror of `FastPayGuardEdit::spending_limit`:
    enabling without an explicit limit defaults to a zero everyday allowance (`some 0`). -/
def FastPayGuardEdit.effectiveLimit (edit : FastPayGuardEdit) : Option Nat :=
  if edit.enabled then some (edit.limit.getD 0) else none

/-- Everyday key initial appointment or rotation request (`EverydayKeyAppointment` in
    `crates/types/src/transactions_mempool_receipts.rs`). -/
structure EverydayKeyAppointment where
  account : RootAddress
  epoch : Nat
  everydayScheme : SignatureScheme
  everydayPublicKeyHex : String
  initialLimit : Option Nat
  consentValid : Bool
  deriving DecidableEq, Repr

/-- Authenticated outer transaction envelope at the execution boundary. -/
structure SignedEnvelope where
  signerScheme : SignatureScheme
  signerKeyHex : String
  signatureValid : Bool
  claimedEpoch : Nat
  claimedSequence : Nat
  deriving DecidableEq, Repr

/-- R1 wrap-boundary deposit witness for `OwnedDeposit`
    (`apply_owned_deposit_for_profile` in `crates/execution/src/owned_transfer.rs`). -/
structure DepositWitness where
  account : RootAddress
  epoch : Nat
  everydayScheme : SignatureScheme
  everydayKeyHex : String
  everydaySigValid : Bool
  rootTailPresent : Bool
  rootKeyHex : String
  rootSigValid : Bool
  sequence : Nat
  deriving DecidableEq, Repr

/-- Direct ordered deposit witness mode (`crates/types/src/root_accounts/deposit.rs`,
    `crates/execution/src/deposit_authority.rs`). -/
inductive DirectDepositMode where
  /-- Mode 2: everyday + root cosignature (active everyday scheme). -/
  | dual
  /-- Mode 3: root-only recovery witness (after everyday scheme retirement). -/
  | rootOnly
  deriving DecidableEq, Repr

/-- Direct deposit witness for account-to-object deposits (`VerifiedDeposit::verify`). -/
structure DirectDepositWitness where
  account : RootAddress
  mode : DirectDepositMode
  epoch : Nat
  rootKeyHex : String
  rootSigValid : Bool
  everydayKeyHex : Option String
  everydaySigValid : Bool
  sequence : Nat
  deriving DecidableEq, Repr

/-- Per-account Option D root/everyday authority state (`RootAuthority` in
    `crates/types/src/account_owned_asset_types.rs`). -/
structure RootAuthority where
  rootPublicKeyHex : String
  everydayScheme : Option SignatureScheme
  activeEverydayKey : Option String
  epoch : Nat
  rootSequence : Nat
  everydaySequence : Nat
  guard : FastPayGuardConfig
  spending : SpendingMeter
  epochs : List KeyEpoch
  revoked : Bool
  deriving DecidableEq, Repr

/-- Account governance state tracked across block heights. -/
structure AccountState where
  address : RootAddress
  authority : RootAuthority
  windowWidth : Nat
  lastHeight : Nat
  everydayRetirementHeight : Option Nat
  deriving DecidableEq, Repr

/-- Deterministic account governance and authorization actions. -/
inductive AccountGovernanceAction where
  | appointEverydayKey (env : SignedEnvelope) (op : EverydayKeyAppointment) (height : Nat)
  | revokeEverydayKey (env : SignedEnvelope) (account : RootAddress) (expectedEpoch : Nat) (height : Nat)
  | editFastPayGuard (env : SignedEnvelope) (edit : FastPayGuardEdit) (height : Nat)
  | checkEverydaySpend (env : SignedEnvelope) (debit : Nat) (height : Nat)
  | verifyDepositWitness (witness : DepositWitness) (debit : Nat) (height : Nat)
  | verifyDirectDeposit (witness : DirectDepositWitness) (height : Nat)
  deriving DecidableEq, Repr

end AccountGovV1
