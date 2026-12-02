/-
  Hand-written Lean 4 model of the proof-native pfUSDC vault state machine in
  `crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol`.

  Models `constructor`, `transferOwnership`, `setPaused`, `depositV2`,
  `withdrawWithProof`, `MAX_PFTL_RECIPIENT_BYTES = 256`, exact ERC-20
  balance-delta checks (`UnexpectedTokenBalanceDelta`), owner-only access
  checks, pause gating, trace-level duplicate deposit rejection (`depositSeen`),
  trace-level dual withdrawal/burn replay protection
  (`consumedWithdrawalIdCommitment`, `consumedBurnTxIdCommitment`), and a
  model-only ghost-ledger balance identity
  (`vaultBalance + totalWithdrawn = initialBalance + totalDeposited`).

  NOTE: No pfUSDC supply or liability is modelled, and withdrawal `amount` is a
  free parameter behind `proofOk : Bool` (withdrawals are NOT tied to L1 burns
  in this model). `totalDeposited`, `totalWithdrawn`, and `initialBalance` are
  model-only ghost fields not present in `ERC20BridgeVaultV2.sol`.

  This is a model, not verification of the Solidity code or SP1 verifier. See `README.md`.
-/

namespace PfUsdcVault

/-- Maximum UTF-8 byte length of `pftlRecipient` (`MAX_PFTL_RECIPIENT_BYTES`). -/
def maxPftlRecipientBytes : Nat := 256

/-- Vault state modelling `ERC20BridgeVaultV2`.
    `initialBalance`, `totalDeposited`, and `totalWithdrawn` are model-only ghost
    accounting fields that do not exist in `ERC20BridgeVaultV2.sol`. -/
structure VaultState where
  owner : Nat
  paused : Bool
  vaultBalance : Nat
  initialBalance : Nat
  totalDeposited : Nat
  totalWithdrawn : Nat
  depositSeen : List Nat
  consumedWithdrawals : List Nat
  consumedBurns : List Nat
  deriving DecidableEq, Repr

/-- Initialize an unpaused vault with non-zero owner (`constructor`). -/
def initVault (initialOwner initialBalance : Nat) : Option VaultState :=
  if initialOwner == 0 then
    none
  else
    some {
      owner := initialOwner
      paused := false
      vaultBalance := initialBalance
      initialBalance := initialBalance
      totalDeposited := 0
      totalWithdrawn := 0
      depositSeen := []
      consumedWithdrawals := []
      consumedBurns := []
    }

/-- Model-only ghost-ledger balance identity and non-zero owner invariant. -/
def VaultState.Valid (st : VaultState) : Prop :=
  st.owner ≠ 0 ∧
  st.vaultBalance + st.totalWithdrawn = st.initialBalance + st.totalDeposited

/-- Models `transferOwnership(newOwner)` (`onlyOwner`, non-zero owner). -/
def transferOwnership (st : VaultState) (caller newOwner : Nat) : Option VaultState :=
  if caller != st.owner || newOwner == 0 then
    none
  else
    some { st with owner := newOwner }

/-- Models `setPaused(paused_)` (`onlyOwner`). -/
def setPaused (st : VaultState) (caller : Nat) (p : Bool) : Option VaultState :=
  if caller != st.owner then
    none
  else
    some { st with paused := p }

/-- Models `depositV2(amount, pftlRecipient, nonce, routeBinding)` after depositId hashing. -/
def depositV2 (st : VaultState) (depositId amount recipientLen routeBinding actualReceived : Nat) :
    Option VaultState :=
  if st.paused then
    none
  else if amount == 0 || recipientLen == 0 || recipientLen > maxPftlRecipientBytes || routeBinding == 0 then
    none
  else if st.depositSeen.contains depositId then
    none
  else if actualReceived != amount then
    none
  else
    some {
      st with
      vaultBalance := st.vaultBalance + amount
      totalDeposited := st.totalDeposited + amount
      depositSeen := depositId :: st.depositSeen
    }

/-- Models `withdrawWithProof(publicValues, proofBytes)` given verified proof output
    and observed ERC-20 transfer deltas. `amount` is not tied to any L1 burn in this model. -/
def withdrawWithProof (st : VaultState)
    (proofOk : Bool)
    (recipient amount withdrawalCommitment burnCommitment vaultDelta recipientDelta : Nat) :
    Option VaultState :=
  if st.paused || !proofOk then
    none
  else if amount == 0 || recipient == 0 then
    none
  else if st.consumedWithdrawals.contains withdrawalCommitment then
    none
  else if st.consumedBurns.contains burnCommitment then
    none
  else if st.vaultBalance < amount || vaultDelta != amount || recipientDelta != amount then
    none
  else
    some {
      st with
      vaultBalance := st.vaultBalance - amount
      totalWithdrawn := st.totalWithdrawn + amount
      consumedWithdrawals := withdrawalCommitment :: st.consumedWithdrawals
      consumedBurns := burnCommitment :: st.consumedBurns
    }

/-- Single vault transition over all modelled entry points. -/
inductive Step : VaultState → VaultState → Prop where
  | transfer {st st' : VaultState} {caller newOwner : Nat}
      (h : transferOwnership st caller newOwner = some st') : Step st st'
  | pause {st st' : VaultState} {caller : Nat} {p : Bool}
      (h : setPaused st caller p = some st') : Step st st'
  | deposit {st st' : VaultState} {depId amt rlen rb rx : Nat}
      (h : depositV2 st depId amt rlen rb rx = some st') : Step st st'
  | withdraw {st st' : VaultState} {p : Bool} {rec amt wc bc vd rd : Nat}
      (h : withdrawWithProof st p rec amt wc bc vd rd = some st') : Step st st'

/-- Reflexive-transitive reachability over modelled vault transitions. -/
inductive Reachable : VaultState → VaultState → Prop where
  | refl (st : VaultState) : Reachable st st
  | step {st₁ st₂ st₃ : VaultState}
      (hr : Reachable st₁ st₂) (hs : Step st₂ st₃) : Reachable st₁ st₃

theorem initVault_valid (owner bal : Nat) (st : VaultState)
    (h : initVault owner bal = some st) :
    st.Valid := by
  unfold initVault at h
  split at h
  · contradiction
  · rename_i hne
    injection h with hst
    subst hst
    refine ⟨?_, by simp⟩
    intro h0
    exact hne (beq_iff_eq.mpr h0)

theorem paused_blocks_deposit (st : VaultState) (depId amt rlen rb rx : Nat)
    (hp : st.paused = true) :
    depositV2 st depId amt rlen rb rx = none := by
  simp [depositV2, hp]

theorem paused_blocks_withdrawal (st : VaultState)
    (proofOk : Bool) (rec amt wc bc vd rd : Nat)
    (hp : st.paused = true) :
    withdrawWithProof st proofOk rec amt wc bc vd rd = none := by
  simp [withdrawWithProof, hp]

theorem transferOwnership_rejects_non_owner (st : VaultState) (caller newOwner : Nat)
    (hne : caller ≠ st.owner) :
    transferOwnership st caller newOwner = none := by
  have hb : (caller != st.owner) = true := bne_iff_ne.mpr hne
  simp [transferOwnership, hb]

theorem setPaused_rejects_non_owner (st : VaultState) (caller : Nat) (p : Bool)
    (hne : caller ≠ st.owner) :
    setPaused st caller p = none := by
  have hb : (caller != st.owner) = true := bne_iff_ne.mpr hne
  simp [setPaused, hb]

theorem transferOwnership_preserves_valid (st st' : VaultState) (caller newOwner : Nat)
    (hv : st.Valid) (h : transferOwnership st caller newOwner = some st') :
    st'.Valid := by
  unfold transferOwnership at h
  split at h
  · contradiction
  · rename_i hok
    injection h with hst'
    subst hst'
    simp only [Bool.or_eq_true, bne_iff_ne, beq_iff_eq, not_or] at hok
    exact ⟨hok.2, hv.2⟩

theorem setPaused_preserves_valid (st st' : VaultState) (caller : Nat) (p : Bool)
    (hv : st.Valid) (h : setPaused st caller p = some st') :
    st'.Valid := by
  unfold setPaused at h
  split at h
  · contradiction
  · injection h with hst'
    subst hst'
    exact hv

/-- Every accepted deposit preserves the ghost-ledger balance identity and records
    `depositId` in `depositSeen`. -/
theorem depositV2_preserves_valid_and_marks_seen
    (st st' : VaultState) (depId amt rlen rb rx : Nat)
    (hv : st.Valid)
    (h : depositV2 st depId amt rlen rb rx = some st') :
    st'.Valid ∧ st'.depositSeen.contains depId = true := by
  unfold depositV2 at h
  split at h
  · contradiction
  · split at h
    · contradiction
    · split at h
      · contradiction
      · split at h
        · contradiction
        · injection h with hst'
          subst hst'
          refine ⟨⟨hv.1, ?_⟩, by simp⟩
          dsimp only
          have hbal := hv.2
          omega

/-- Every accepted withdrawal preserves the ghost-ledger balance identity and records
    both `withdrawalCommitment` and `burnCommitment` as consumed. -/
theorem withdrawWithProof_preserves_valid_and_marks_consumed
    (st st' : VaultState) (proofOk : Bool) (rec amt wc bc vd rd : Nat)
    (hv : st.Valid)
    (h : withdrawWithProof st proofOk rec amt wc bc vd rd = some st') :
    st'.Valid ∧
    st'.consumedWithdrawals.contains wc = true ∧
    st'.consumedBurns.contains bc = true := by
  unfold withdrawWithProof at h
  split at h
  · contradiction
  · split at h
    · contradiction
    · split at h
      · contradiction
      · split at h
        · contradiction
        · split at h
          · contradiction
          · rename_i hbal
            injection h with hst'
            subst hst'
            simp only [Bool.or_eq_true, decide_eq_true_eq, bne_iff_ne, not_or] at hbal
            refine ⟨⟨hv.1, ?_⟩, by simp, by simp⟩
            dsimp only
            have hinv := hv.2
            omega

/-- Monotonicity across every single `Step`: `depositSeen`, `consumedWithdrawals`,
    and `consumedBurns` only grow. -/
theorem step_sets_mono {st st' : VaultState} (hs : Step st st') :
    (∀ d, st.depositSeen.contains d = true → st'.depositSeen.contains d = true) ∧
    (∀ wc, st.consumedWithdrawals.contains wc = true → st'.consumedWithdrawals.contains wc = true) ∧
    (∀ bc, st.consumedBurns.contains bc = true → st'.consumedBurns.contains bc = true) := by
  cases hs with
  | transfer h =>
    unfold transferOwnership at h; split at h
    · contradiction
    · injection h with hst'; subst hst'; exact ⟨fun _ h => h, fun _ h => h, fun _ h => h⟩
  | pause h =>
    unfold setPaused at h; split at h
    · contradiction
    · injection h with hst'; subst hst'; exact ⟨fun _ h => h, fun _ h => h, fun _ h => h⟩
  | deposit h =>
    unfold depositV2 at h
    split at h; · contradiction
    split at h; · contradiction
    split at h; · contradiction
    split at h; · contradiction
    injection h with hst'; subst hst'
    refine ⟨fun d hd => ?_, fun _ h => h, fun _ h => h⟩
    simp only [List.contains_cons, hd, Bool.or_true]
  | withdraw h =>
    unfold withdrawWithProof at h
    split at h; · contradiction
    split at h; · contradiction
    split at h; · contradiction
    split at h; · contradiction
    split at h; · contradiction
    injection h with hst'; subst hst'
    refine ⟨fun _ h => h, fun wc hwc => ?_, fun bc hbc => ?_⟩
    · simp only [List.contains_cons, hwc, Bool.or_true]
    · simp only [List.contains_cons, hbc, Bool.or_true]

/-- Monotonicity across arbitrary reachable traces. -/
theorem reachable_sets_mono {st st' : VaultState} (hr : Reachable st st') :
    (∀ d, st.depositSeen.contains d = true → st'.depositSeen.contains d = true) ∧
    (∀ wc, st.consumedWithdrawals.contains wc = true → st'.consumedWithdrawals.contains wc = true) ∧
    (∀ bc, st.consumedBurns.contains bc = true → st'.consumedBurns.contains bc = true) := by
  induction hr with
  | refl => exact ⟨fun _ h => h, fun _ h => h, fun _ h => h⟩
  | step _ hs ih =>
    rcases ih with ⟨hd, hwc, hbc⟩
    rcases step_sets_mono hs with ⟨hd', hwc', hbc'⟩
    exact ⟨fun d h => hd' d (hd d h), fun wc h => hwc' wc (hwc wc h), fun bc h => hbc' bc (hbc bc h)⟩

/-- Trace-level duplicate deposit rejection: once `depositV2` accepts `depId`, every
    reachable state `st₂` rejects any replay of `depId`. -/
theorem depositV2_rejects_replay_reachable
    (st st₁ st₂ : VaultState) (depId amt1 rlen1 rb1 rx1 amt2 rlen2 rb2 rx2 : Nat)
    (hv : st.Valid)
    (h : depositV2 st depId amt1 rlen1 rb1 rx1 = some st₁)
    (hr : Reachable st₁ st₂) :
    depositV2 st₂ depId amt2 rlen2 rb2 rx2 = none := by
  have hseen1 := (depositV2_preserves_valid_and_marks_seen st st₁ depId amt1 rlen1 rb1 rx1 hv h).2
  have hseen2 := (reachable_sets_mono hr).1 depId hseen1
  unfold depositV2
  split
  · rfl
  · split
    · rfl
    · simp [hseen2]

/-- Trace-level withdrawal/burn replay rejection: once `withdrawWithProof` accepts
    `(wc1, bc1)`, every reachable state `st₂` rejects replaying either `wc1` or `bc1`. -/
theorem withdrawWithProof_rejects_replay_reachable
    (st st₁ st₂ : VaultState) (p1 p2 : Bool)
    (rec1 amt1 wc1 bc1 vd1 rd1 rec2 amt2 wc2 bc2 vd2 rd2 : Nat)
    (hv : st.Valid)
    (h : withdrawWithProof st p1 rec1 amt1 wc1 bc1 vd1 rd1 = some st₁)
    (hr : Reachable st₁ st₂)
    (hrep : wc2 = wc1 ∨ bc2 = bc1) :
    withdrawWithProof st₂ p2 rec2 amt2 wc2 bc2 vd2 rd2 = none := by
  have hmarks1 := withdrawWithProof_preserves_valid_and_marks_consumed st st₁ p1 rec1 amt1 wc1 bc1 vd1 rd1 hv h
  have hmono := reachable_sets_mono hr
  unfold withdrawWithProof
  split
  · rfl
  · split
    · rfl
    · rcases hrep with rfl | rfl
      · have hwc2 := hmono.2.1 wc2 hmarks1.2.1
        simp only [hwc2, ↓reduceIte]
      · split
        · rfl
        · have hbc2 := hmono.2.2 bc2 hmarks1.2.2
          simp only [hbc2, ↓reduceIte]

end PfUsdcVault
