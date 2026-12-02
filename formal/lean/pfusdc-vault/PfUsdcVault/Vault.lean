/-
  Hand-written Lean 4 model of the proof-native pfUSDC vault state machine in
  `crates/ethereum-contracts/src/ERC20BridgeVaultV2.sol`.

  Models `depositV2`, `withdrawWithProof`, `setPaused`, `transferOwnership`,
  `MAX_PFTL_RECIPIENT_BYTES = 256`, exact ERC-20 balance-delta checks
  (`UnexpectedTokenBalanceDelta`), pause gating, duplicate deposit rejection
  (`depositSeen`), dual withdrawal/burn replay protection
  (`consumedWithdrawalIdCommitment`, `consumedBurnTxIdCommitment`), and vault
  solvency/balance conservation (`vaultBalance + totalWithdrawn = initialBalance + totalDeposited`).

  This is a model, not verification of the Solidity code or SP1 verifier. See `README.md`.
-/

namespace PfUsdcVault

/-- Maximum UTF-8 byte length of `pftlRecipient` (`MAX_PFTL_RECIPIENT_BYTES`). -/
def maxPftlRecipientBytes : Nat := 256

/-- Vault state modelling `ERC20BridgeVaultV2`. -/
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

/-- Vault accounting and governance invariant. -/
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
    and observed ERC-20 transfer deltas. -/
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

/-- Every accepted deposit preserves the vault balance-conservation invariant and
    permanently marks `depositId` seen. -/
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

/-- Duplicate deposits (`depositId` already seen) are always rejected. -/
theorem depositV2_rejects_replay
    (st st' : VaultState) (depId amt1 rlen1 rb1 rx1 amt2 rlen2 rb2 rx2 : Nat)
    (hv : st.Valid)
    (h : depositV2 st depId amt1 rlen1 rb1 rx1 = some st') :
    depositV2 st' depId amt2 rlen2 rb2 rx2 = none := by
  have hseen := (depositV2_preserves_valid_and_marks_seen st st' depId amt1 rlen1 rb1 rx1 hv h).2
  unfold depositV2
  split
  · rfl
  · split
    · rfl
    · simp [hseen]

/-- Every accepted withdrawal preserves the vault balance-conservation invariant
    and permanently marks both `withdrawalCommitment` and `burnCommitment` consumed. -/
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

/-- Replaying either the same `withdrawalCommitment` OR the same `burnCommitment`
    after an accepted withdrawal is unconditionally rejected. -/
theorem withdrawWithProof_rejects_withdrawal_or_burn_replay
    (st st' : VaultState) (p1 p2 : Bool)
    (rec1 amt1 wc1 bc1 vd1 rd1 rec2 amt2 wc2 bc2 vd2 rd2 : Nat)
    (hv : st.Valid)
    (h : withdrawWithProof st p1 rec1 amt1 wc1 bc1 vd1 rd1 = some st')
    (hrep : wc2 = wc1 ∨ bc2 = bc1) :
    withdrawWithProof st' p2 rec2 amt2 wc2 bc2 vd2 rd2 = none := by
  have hmarks := withdrawWithProof_preserves_valid_and_marks_consumed st st' p1 rec1 amt1 wc1 bc1 vd1 rd1 hv h
  unfold withdrawWithProof
  split
  · rfl
  · split
    · rfl
    · rcases hrep with rfl | rfl
      · simp only [hmarks.2.1, ↓reduceIte]
      · split
        · rfl
        · simp only [hmarks.2.2, ↓reduceIte]

end PfUsdcVault
