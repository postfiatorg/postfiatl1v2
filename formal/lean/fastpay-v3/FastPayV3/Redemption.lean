import FastPayV3.Attestation
import FastPayV3.Conservation

namespace FastPayV3

/-! Fast lanes §§2.3 and 5.2. The gate uses the executing height, even for
orders issued before activation. Context includes the applicable authority,
committee and admission policy. As elsewhere, amounts are non-overflowing. -/

def redemptionActive (activation : Option Nat) (h : Nat) : Bool :=
  activation.any fun a => a > 0 && h ≥ a

def conflictingReveal (s : LedgerState) (c : FastPayCertificateV3) : Bool :=
  s.reveals.any fun r => r.lockId == c.order.lockId && r.orderDigest != orderDigest c.order

def redeemCertificate (s : LedgerState) (c : FastPayCertificateV3)
    (ctx : VerificationContext) (h : Nat) :
    Except OwnedTransferError (LedgerState × VersionFenceV1) :=
  if h < c.order.recovery.recoveryClosesAtHeight then .error .notYetValid
  else if !currentInputs s c then .error .versionMismatch
  else if conflictingReveal s c then .error .invalidRecovery
  else
    let expiry := c.order.recovery.expiresAtHeight
    match c.order.core.payload with
    | .transfer .. => applyOwnedTransferCertV3At s c ctx expiry h .orderedRecovery
    | .unwrap .. => applyOwnedUnwrapCertV3At s c ctx expiry h .orderedRecovery

/-- Recovery v2 reveal dispatch. A successful late filing returns the new fence
directly, without reserving or writing a reveal. -/
def fileCertificate (activation : Option Nat) (pricing : Bool) (s : LedgerState)
    (c : FastPayCertificateV3) (ctx : VerificationContext) (h : Nat) :
    Except OwnedTransferError (LedgerState × Option VersionFenceV1) :=
  if redemptionActive activation h && h ≥ c.order.recovery.recoveryClosesAtHeight then
    (redeemCertificate s c ctx h).map fun (t, f) => (t, some f)
  else
    (recordRecoveryRevealWithRules pricing s c ctx h).map fun (t, _) => (t, none)

variable {s t : LedgerState} {c d : FastPayCertificateV3} {ctx : VerificationContext}
  {h : Nat} {f : VersionFenceV1} {activation : Option Nat} {pricing : Bool}

theorem before_activation_late_filing_rejected
    (off : redemptionActive activation h = false)
    (late : h ≥ c.order.recovery.recoveryClosesAtHeight) :
    (fileCertificate activation pricing s c ctx h).isOk = false := by
  simp only [fileCertificate, off, Bool.false_and, Bool.false_eq_true, ↓reduceIte,
    recordRecoveryRevealWithRules, recordRecoveryRevealFixed]
  split <;> try rfl
  split <;> try rfl
  split <;> simp [late, Except.map, Except.isOk, Except.toBool]

theorem redemption_effects (ok : redeemCertificate s c ctx h = .ok (t, f)) :
    f = makeConfirmedFence c h .orderedRecovery ∧ t.fences = s.fences ++ [f] ∧
    ensureInputsUnfenced s c.order.inputs = .ok () ∧
    liveValue t + c.order.fee = liveValue s ∧ totalValue t = totalValue s ∧
    t.burnedFees = s.burnedFees + c.order.fee := by
  unfold redeemCertificate at ok
  split at ok <;> try contradiction
  split at ok <;> try contradiction
  split at ok <;> try contradiction
  dsimp only at ok
  split at ok
  · obtain ⟨hf, _, hu, _⟩ := applyOwnedTransferCertV3At_safety ok
    exact ⟨applyOwnedTransferCertV3At_fence ok, hf, hu, applyOwnedTransferCertV3At_conserves ok⟩
  · obtain ⟨hf, _, hu, _⟩ := applyOwnedUnwrapCertV3At_safety ok
    exact ⟨applyOwnedUnwrapCertV3At_fence ok, hf, hu, applyOwnedUnwrapCertV3At_conserves ok⟩

/-- Even a different certificate cannot redeem a single shared version twice. -/
theorem redemption_no_double_spend (ok : redeemCertificate s c ctx h = .ok (t, f))
    (overlap : inputsOverlap c.order.inputs d.order.inputs = true)
    (later : Nat) (other : VerificationContext) :
    (redeemCertificate t d other later).isOk = false := by
  obtain ⟨r, hr, hd⟩ := (inputsOverlap_iff _ _).mp overlap
  obtain ⟨hf, ht, _⟩ := redemption_effects ok
  have fenced : isRefFenced t r = true := (isRefFenced_iff _ _).mpr
    ⟨f, by simp [ht], by simpa [hf, makeConfirmedFence] using hr⟩
  cases replay : redeemCertificate t d other later with
  | error => rfl
  | ok pair =>
    rcases pair with ⟨u, g⟩
    have free := (ensureInputsUnfenced_ok_iff _ _).mp (redemption_effects replay).2.2.1 r hd
    simp [fenced] at free

/-- The underlying payment must be funded and executable independently of
recovery metadata (including the version assigned to fresh outputs). -/
def Funded (objects : List OwnedObject) (c : FastPayCertificateV3)
    (ctx : VerificationContext) : Prop :=
  ∀ u : LedgerState, u.ownedObjects = objects →
    match c.order.core.payload with
    | .transfer ins outs fee nonce =>
      ∃ result, applyOwnedTransfer u ins outs fee nonce c.ownerPubkey ctx = .ok result
    | .unwrap ins addr amount asset fee nonce =>
      ∃ result, applyOwnedUnwrap u ins addr amount asset fee nonce c.ownerPubkey ctx = .ok result

structure LiveClaim (s : LedgerState) (c : FastPayCertificateV3)
    (ctx : VerificationContext) : Prop where
  current : currentInputs s c = true
  consistent : conflictingReveal s c = false
  free : ensureInputsUnfenced s c.order.inputs = .ok ()
  room : s.fences.length < ctx.maxVersionFences
  valid : ∃ n, verifyCertificateV3 c ctx c.order.recovery.expiresAtHeight = .ok n
  funded : Funded s.ownedObjects c ctx

/-- No upper deadline or prior reveal is needed. At every included height
from activation and close onward the payment posts and burns exactly one fee. -/
theorem permanent_redemption (claim : LiveClaim s c ctx)
    {a : Nat} (positive : 0 < a) (active : a ≤ h)
    (late : c.order.recovery.recoveryClosesAtHeight ≤ h) (price : Bool) :
    ∃ u, fileCertificate (some a) price s c ctx h =
        .ok (u, some (makeConfirmedFence c h .orderedRecovery)) ∧
      liveValue u + c.order.fee = liveValue s ∧ totalValue u = totalValue s := by
  obtain ⟨n, hv⟩ := claim.valid
  have pay := claim.funded s rfl
  have free := claim.free
  have room : ensureFenceCapacity s ctx = .ok () := by
    simp [ensureFenceCapacity, Nat.not_le.mpr claim.room]
  have settle : ∃ u f, redeemCertificate s c ctx h = .ok (u, f) := by
    simp only [redeemCertificate, Nat.not_lt.mpr late, claim.current, claim.consistent,
      Bool.not_true, Bool.false_eq_true, ↓reduceIte]
    cases hp : c.order.core.payload <;>
      simp only [hp, FastPayOrderV3.inputs] at pay free <;>
      obtain ⟨⟨u, out⟩, hu⟩ := pay <;>
      simp [applyOwnedTransferCertV3At, applyOwnedUnwrapCertV3At, hp, hv,
        free, room, hu, bind, Except.bind]
  obtain ⟨u, g, hg⟩ := settle
  obtain ⟨eq, _, _, value, total, _⟩ := redemption_effects hg
  refine ⟨u, ?_, value, total⟩
  simp [fileCertificate, redemptionActive, positive, active, late, hg, eq, Except.map]

/-- Confirmation requests with no cancel evidence. Under redemption v1 the
formerly idempotent success for an existing fence becomes a refusal. Signature
and shape errors take precedence in Rust, here we compare acceptance. -/
def confirmRevealed (activation : Option Nat) (s : LedgerState) (order : SignedOrderV3)
    (ctx : VerificationContext) (h : Nat) : Except OwnedTransferError (LedgerState × VersionFenceV1) :=
  if redemptionActive activation h && s.fences.any (fun g =>
      g.lockId == order.order.lockId && g.inputs == order.order.inputs) then
    .error .versionFenced
  else executeRecoveryDecisionFixed s ⟨h, order, []⟩ ctx h

theorem redeemed_decision_replay_rejected (ok : redeemCertificate s c ctx h = .ok (t, f))
    {later : Nat} (active : redemptionActive activation later = true) :
    confirmRevealed activation t ⟨c.order, c.ownerPubkey, c.ownerSig⟩ ctx later =
      .error .versionFenced := by
  obtain ⟨eq, fences, _⟩ := redemption_effects ok
  simp [confirmRevealed, active, fences, eq, makeConfirmedFence]

end FastPayV3
