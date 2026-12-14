import AccountGovV1
import AccountGovV1.Conformance

open AccountGovV1

private def assertCheck (label : String) (cond : Bool) : IO Unit := do
  if cond then
    IO.println s!"[PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

private def expectOk (label : String) (res : Except String AccountState) : IO AccountState :=
  match res with
  | Except.ok s => do
    assertCheck s!"{label}: invariant valid" s.checkValidBool
    pure s
  | Except.error err =>
    throw (IO.userError s!"[FAIL] {label}: unexpected error '{err}'")

private def expectErr (label : String) (expected : String) (res : Except String AccountState) :
    IO Unit :=
  match res with
  | Except.error err =>
    assertCheck s!"{label} (rejected: {err})" (err == expected)
  | Except.ok _ =>
    throw (IO.userError s!"[FAIL] {label}: expected error '{expected}' but succeeded")

def main (args : List String) : IO Unit := do
  if let ["--trace", path] := args then return ← Conformance.checkFile path
  unless args.isEmpty do throw (IO.userError "usage: account_gov_v1_check [--trace FILE]")
  IO.println "=== Post Fiat Option D Account Governance (AccountGovV1) Verification Suite ==="

  -- 1. Canonical RootAddress validation (`pf` + 64 lowercase hex digits)
  let validAddr : RootAddress :=
    { raw := "pf0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" }
  let badPrefix : RootAddress :=
    { raw := "0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" }
  let badUpper : RootAddress :=
    { raw := "pf0123456789ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef" }
  assertCheck "Canonical pf<64-hex> address accepted" validAddr.isCanonical
  assertCheck "Non-pf prefix rejected" (!badPrefix.isCanonical)
  assertCheck "Uppercase hex rejected as non-canonical" (!badUpper.isCanonical)

  let rootPk := "root_slh_dsa_256s_pk_01"
  let evPk1 := "everyday_ml_dsa_87_pk_01"
  let evPk2 := "everyday_ml_dsa_87_pk_02"
  let evPk3 := "everyday_slh_shake_pk_03"

  -- 2. Initialize account at epoch 0 (with retirement scheduled at height 50)
  let s0 ← expectOk "initAccount" (initAccount validAddr rootPk 10 (some 50))
  assertCheck "Initial state at epoch 0, no open epochs"
    (s0.authority.epoch == 0 && (openEpochs s0.authority.epochs).isEmpty)

  -- 3. Everyday key CANNOT self-appoint
  let selfAppointEnv : SignedEnvelope := {
    signerScheme := .mlDsa87
    signerKeyHex := evPk1
    signatureValid := true
    claimedEpoch := 0
    claimedSequence := 1
  }
  let appointOp1 : EverydayKeyAppointment := {
    account := validAddr
    epoch := 0
    everydayScheme := .mlDsa87
    everydayPublicKeyHex := evPk1
    initialLimit := some 100
    consentValid := true
  }
  expectErr "Everyday key cannot self-appoint" "bad_root_scheme"
    (step s0 (.appointEverydayKey selfAppointEnv appointOp1 1))

  -- 4. Root appointment without everyday consent fails closed
  let rootEnv1 : SignedEnvelope := {
    signerScheme := .slhDsaSha2_256s
    signerKeyHex := rootPk
    signatureValid := true
    claimedEpoch := 0
    claimedSequence := 1
  }
  expectErr "Appointment without everyday consent fails" "invalid_appointment_consent"
    (step s0 (.appointEverydayKey rootEnv1 { appointOp1 with consentValid := false } 1))

  -- 5. Valid initial appointment (epoch 0 -> 1, guarded with limit = 100)
  let s1 ← expectOk "Initial appointment (epoch 0 -> 1)"
    (step s0 (.appointEverydayKey rootEnv1 appointOp1 1))
  assertCheck "Epoch advanced 0 -> 1, guard enabled, limit = 100"
    (s1.authority.epoch == 1 && s1.authority.guard.enabled && s1.authority.spending.limit == some 100)

  -- 6. Replay of initial appointment fails closed
  expectErr "Replay of appointment fails closed" "invalid_root_sequence"
    (step s1 (.appointEverydayKey rootEnv1 appointOp1 2))

  -- 7. SpendingMeter window accounting & cap enforcement
  let spendEnv (seq ep : Nat) (pk : String) : SignedEnvelope := {
    signerScheme := .mlDsa87
    signerKeyHex := pk
    signatureValid := true
    claimedEpoch := ep
    claimedSequence := seq
  }
  let s2 ← expectOk "Everyday spend 60 at height 1 (window 0)"
    (step s1 (.checkEverydaySpend (spendEnv 1 1 evPk1) 60 1))
  let s3 ← expectOk "Everyday spend 40 at height 10 (window 0 reaches cap 100)"
    (step s2 (.checkEverydaySpend (spendEnv 2 1 evPk1) 40 10))
  assertCheck "Window 0 cumulative spend equals 100"
    (s3.authority.spending.window == 0 && s3.authority.spending.used == 100)
  expectErr "Everyday spend 1 over cap in window 0 rejected" "guard_limit_exceeded"
    (step s3 (.checkEverydaySpend (spendEnv 3 1 evPk1) 1 10))
  -- Replay of spent everyday sequence fails closed
  expectErr "Replay of everyday spend rejected" "everyday_auth_failed"
    (step s3 (.checkEverydaySpend (spendEnv 2 1 evPk1) 0 10))
  -- New window at height 11 resets prior spend to 0
  let s4 ← expectOk "Everyday spend 100 at height 11 (window 1 reset)"
    (step s3 (.checkEverydaySpend (spendEnv 3 1 evPk1) 100 11))
  assertCheck "Window 1 reset cumulative spend to 100"
    (s4.authority.spending.window == 1 && s4.authority.spending.used == 100)

  -- 8. R1 wrap-boundary guard: guarded OwnedDeposit requires SLH-DSA root tail
  let guardedDepNoRoot : DepositWitness := {
    account := validAddr
    epoch := 1
    everydayScheme := .mlDsa87
    everydayKeyHex := evPk1
    everydaySigValid := true
    rootTailPresent := false
    rootKeyHex := rootPk
    rootSigValid := false
    sequence := 4
  }
  expectErr "Guarded OwnedDeposit without root tail fails closed" "guard_requires_root_witness"
    (step s4 (.verifyDepositWitness guardedDepNoRoot 500 12))

  let guardedDepWithRoot : DepositWitness := {
    guardedDepNoRoot with
    rootTailPresent := true
    rootSigValid := true
  }
  let s5 ← expectOk "Guarded OwnedDeposit with valid root tail succeeds"
    (step s4 (.verifyDepositWitness guardedDepWithRoot 500 12))

  -- 9. Everyday key CANNOT weaken or disable its own FastPayGuard
  let editDisable : FastPayGuardEdit := {
    account := validAddr
    epoch := 1
    enabled := false
    limit := none
  }
  expectErr "Everyday key cannot disable FastPayGuard" "bad_root_scheme"
    (step s5 (.editFastPayGuard (spendEnv 5 1 evPk1) editDisable 13))

  -- 10. Root disables FastPayGuard (epoch 1 -> 2), then unguarded deposit works without root tail
  let rootEnv2 : SignedEnvelope := { rootEnv1 with claimedSequence := 2 }
  let s6 ← expectOk "Root disables FastPayGuard (epoch 1 -> 2)"
    (step s5 (.editFastPayGuard rootEnv2 editDisable 13))
  assertCheck "Guard disabled, epoch advanced to 2, single active epoch at height 13"
    (!s6.authority.guard.enabled && s6.authority.epoch == 2 &&
     (activeEpochsAt s6.authority.epochs 13).length == 1 &&
     (openEpochs s6.authority.epochs).length == 1)

  -- Old epoch 1 tx is now permanently rejected
  expectErr "Superseded epoch 1 cannot authorize spend" "everyday_auth_failed"
    (step s6 (.checkEverydaySpend (spendEnv 5 1 evPk1) 10 14))

  -- Unguarded deposit rejects spurious root tail, accepts clean everyday deposit
  let unguardedWithSpuriousTail : DepositWitness := {
    account := validAddr
    epoch := 2
    everydayScheme := .mlDsa87
    everydayKeyHex := evPk1
    everydaySigValid := true
    rootTailPresent := true
    rootKeyHex := rootPk
    rootSigValid := true
    sequence := 5
  }
  expectErr "Unguarded deposit rejects spurious root tail" "unexpected_root_tail"
    (step s6 (.verifyDepositWitness unguardedWithSpuriousTail 50 14))
  let s7 ← expectOk "Unguarded deposit without root tail succeeds"
    (step s6 (.verifyDepositWitness { unguardedWithSpuriousTail with rootTailPresent := false } 50 14))

  -- 11. Root rotates everyday key (epoch 2 -> 3)
  let rootEnv3 : SignedEnvelope := { rootEnv1 with claimedSequence := 3 }
  let rotateOp : EverydayKeyAppointment := {
    account := validAddr
    epoch := 2
    everydayScheme := .mlDsa87
    everydayPublicKeyHex := evPk2
    initialLimit := none
    consentValid := true
  }
  let s8 ← expectOk "Root rotates everyday key (epoch 2 -> 3)"
    (step s7 (.appointEverydayKey rootEnv3 rotateOp 20))
  expectErr "Rotated-out everyday key rejected" "everyday_auth_failed"
    (step s8 (.checkEverydaySpend (spendEnv 6 2 evPk1) 1 20))

  -- 12. Root revokes everyday key; no everyday tx can succeed while revoked
  let rootEnv4 : SignedEnvelope := { rootEnv1 with claimedSequence := 4 }
  let s9 ← expectOk "Root revokes everyday key at height 25"
    (step s8 (.revokeEverydayKey rootEnv4 validAddr 3 25))
  assertCheck "Revoked state has zero open epochs"
    (s9.authority.revoked && (openEpochs s9.authority.epochs).isEmpty)
  expectErr "Revoked everyday key cannot authorize spend" "everyday_auth_failed"
    (step s9 (.checkEverydaySpend (spendEnv 6 3 evPk2) 1 25))

  -- 13. Direct deposit exclusivity at retirement height 50: dual rejected, rootOnly accepted
  let dualDeposit : DirectDepositWitness := {
    account := validAddr
    mode := .dual
    epoch := 3
    rootKeyHex := rootPk
    rootSigValid := true
    everydayKeyHex := some evPk2
    everydaySigValid := true
    sequence := 5
  }
  let rootOnlyDeposit : DirectDepositWitness := {
    account := validAddr
    mode := .rootOnly
    epoch := 3
    rootKeyHex := rootPk
    rootSigValid := true
    everydayKeyHex := none
    everydaySigValid := false
    sequence := 5
  }
  expectErr "Direct deposit rejects dual mode at retirement height 50" "recovery_mode_required"
    (step s9 (.verifyDirectDeposit dualDeposit 50))
  let s10 ← expectOk "Direct deposit accepts root-only recovery at retirement height 50"
    (step s9 (.verifyDirectDeposit rootOnlyDeposit 50))

  -- 14. Post-retirement successor appointment (SLH-DSA-SHAKE-256s, epoch 3 -> 4)
  let rootEnv6 : SignedEnvelope := { rootEnv1 with claimedSequence := 6 }
  let successorOp : EverydayKeyAppointment := {
    account := validAddr
    epoch := 3
    everydayScheme := .slhDsaShake256s
    everydayPublicKeyHex := evPk3
    initialLimit := none
    consentValid := true
  }
  let s11 ← expectOk "Post-retirement successor appointment (epoch 3 -> 4)"
    (step s10 (.appointEverydayKey rootEnv6 successorOp 55))
  assertCheck "Root address & root key remained immutable across entire lifecycle"
    (s11.address == validAddr && s11.authority.rootPublicKeyHex == rootPk && s11.authority.epoch == 4)

  IO.println "=== ALL CHECKS PASSED ==="
