/-
  Hand-written Lean 4 model of `crates/ethereum-contracts/src/WETHBridgeVaultL1.sol`
  (nine-decimal pfETH atom-to-WETH-wei bridge vault for shielded perp-venue funding).

  Proves exact `1 pfETH atom = 10^9 WETH wei` scaling solvency
  (`wethBalance ≥ totalObligations * WETH_WEI_PER_PFETH_ATOM`),
  `totalObligations ≤ u64::MAX`, pause gating, duplicate deposit rejection,
  and dual withdrawal/burn replay prevention.

  This is a model, not verification of the Solidity code or SP1 verifier. See `README.md`.
-/

namespace WethVault

/-- Exact scaling factor: `1 pfETH atom = 1e9 WETH wei` (`WETH_WEI_PER_PFETH_ATOM`). -/
def wethWeiPerPfethAtom : Nat := 1000000000

/-- Maximum deposit & obligation bound in pfETH atoms (`type(uint64).max`). -/
def maxU64 : Nat := 18446744073709551615

/-- Maximum UTF-8 byte length of `pftlRecipient` (`MAX_PFTL_RECIPIENT_BYTES`). -/
def maxPftlRecipientBytes : Nat := 256

/-- State of `WETHBridgeVaultL1`. -/
structure WethVaultState where
  owner : Nat
  paused : Bool
  /-- Outstanding obligations in 9-decimal pfETH atoms (`totalObligations`). -/
  totalObligations : Nat
  /-- Vault WETH token balance in wei (`token.balanceOf(address(this))`). -/
  wethBalance : Nat
  depositSeen : List Nat
  consumedWithdrawals : List Nat
  consumedBurns : List Nat
  deriving DecidableEq, Repr

/-- Initialize an unpaused WETH vault with non-zero owner. -/
def initWethVault (initialOwner initialWethBalance : Nat) : Option WethVaultState :=
  if initialOwner == 0 then
    none
  else
    some {
      owner := initialOwner
      paused := false
      totalObligations := 0
      wethBalance := initialWethBalance
      depositSeen := []
      consumedWithdrawals := []
      consumedBurns := []
    }

/-- Core solvency and u64-obligation invariant of `WETHBridgeVaultL1`. -/
def WethVaultState.Valid (st : WethVaultState) : Prop :=
  st.owner ≠ 0 ∧
  st.totalObligations ≤ maxU64 ∧
  st.wethBalance ≥ st.totalObligations * wethWeiPerPfethAtom

/-- Models `depositV2(amountAtoms, pftlRecipient, nonce, routeBinding)`. -/
def depositAtoms (st : WethVaultState)
    (depositId amountAtoms recipientLen routeBinding receivedWei : Nat) :
    Option WethVaultState :=
  if st.paused then
    none
  else if amountAtoms == 0 || amountAtoms > maxU64 || amountAtoms > maxU64 - st.totalObligations then
    none
  else if recipientLen == 0 || recipientLen > maxPftlRecipientBytes || routeBinding == 0 then
    none
  else if st.depositSeen.contains depositId then
    none
  else if receivedWei != amountAtoms * wethWeiPerPfethAtom then
    none
  else
    some {
      st with
      totalObligations := st.totalObligations + amountAtoms
      wethBalance := st.wethBalance + receivedWei
      depositSeen := depositId :: st.depositSeen
    }

/-- Models `withdrawWithProof(publicValues, proofBytes)` releasing `amountAtoms * 1e9` WETH wei. -/
def withdrawAtoms (st : WethVaultState)
    (proofOk : Bool)
    (recipient amountAtoms withdrawalCommitment burnCommitment vaultDeltaWei recipientDeltaWei : Nat) :
    Option WethVaultState :=
  if st.paused || !proofOk then
    none
  else if amountAtoms == 0 || amountAtoms > maxU64 || recipient == 0 || amountAtoms > st.totalObligations then
    none
  else if st.consumedWithdrawals.contains withdrawalCommitment then
    none
  else if st.consumedBurns.contains burnCommitment then
    none
  else
    let scaledWei := amountAtoms * wethWeiPerPfethAtom
    if vaultDeltaWei != scaledWei || recipientDeltaWei != scaledWei || st.wethBalance < scaledWei then
      none
    else
      some {
        st with
        totalObligations := st.totalObligations - amountAtoms
        wethBalance := st.wethBalance - scaledWei
        consumedWithdrawals := withdrawalCommitment :: st.consumedWithdrawals
        consumedBurns := burnCommitment :: st.consumedBurns
      }

theorem initWethVault_valid (owner bal : Nat) (st : WethVaultState)
    (h : initWethVault owner bal = some st) :
    st.Valid := by
  unfold initWethVault at h
  split at h
  · contradiction
  · rename_i hne
    injection h with hst
    subst hst
    refine ⟨fun h0 => hne (beq_iff_eq.mpr h0), by simp [maxU64], by simp⟩

theorem paused_blocks_weth_deposit (st : WethVaultState) (d a r rb w : Nat)
    (hp : st.paused = true) :
    depositAtoms st d a r rb w = none := by
  simp [depositAtoms, hp]

theorem paused_blocks_weth_withdrawal (st : WethVaultState) (p : Bool) (rec a wc bc vd rd : Nat)
    (hp : st.paused = true) :
    withdrawAtoms st p rec a wc bc vd rd = none := by
  simp [withdrawAtoms, hp]

/-- Every accepted deposit preserves `totalObligations ≤ u64::MAX` and exact
    `10^9` wei-per-atom backing, and permanently marks `depositId` seen. -/
theorem depositAtoms_preserves_valid_and_marks_seen
    (st st' : WethVaultState) (depId amt rlen rb rxWei : Nat)
    (hv : st.Valid)
    (h : depositAtoms st depId amt rlen rb rxWei = some st') :
    st'.Valid ∧ st'.depositSeen.contains depId = true := by
  rcases hv with ⟨hown, hcap, hsolv⟩
  unfold depositAtoms at h
  split at h
  · contradiction
  · rename_i _
    split at h
    · contradiction
    · rename_i hamt
      split at h
      · contradiction
      · split at h
        · contradiction
        · split at h
          · contradiction
          · rename_i hrx
            injection h with hst'
            subst hst'
            simp only [Bool.or_eq_true, beq_iff_eq, decide_eq_true_eq, bne_iff_ne, not_or] at hamt hrx
            refine ⟨⟨hown, by dsimp only; omega, ?_⟩, by simp⟩
            dsimp only
            have hdist : (st.totalObligations + amt) * wethWeiPerPfethAtom =
                         st.totalObligations * wethWeiPerPfethAtom + amt * wethWeiPerPfethAtom :=
              Nat.add_mul st.totalObligations amt wethWeiPerPfethAtom
            omega

theorem depositAtoms_rejects_replay
    (st st' : WethVaultState) (depId a1 r1 rb1 w1 a2 r2 rb2 w2 : Nat)
    (hv : st.Valid)
    (h : depositAtoms st depId a1 r1 rb1 w1 = some st') :
    depositAtoms st' depId a2 r2 rb2 w2 = none := by
  have hseen := (depositAtoms_preserves_valid_and_marks_seen st st' depId a1 r1 rb1 w1 hv h).2
  unfold depositAtoms
  split
  · rfl
  · split
    · rfl
    · split
      · rfl
      · simp [hseen]

/-- Every accepted withdrawal preserves `totalObligations ≤ u64::MAX` and exact
    `10^9` wei-per-atom backing, and permanently marks both withdrawal and burn
    commitments consumed. -/
theorem withdrawAtoms_preserves_valid_and_marks_consumed
    (st st' : WethVaultState) (p : Bool) (rec amt wc bc vd rd : Nat)
    (hv : st.Valid)
    (h : withdrawAtoms st p rec amt wc bc vd rd = some st') :
    st'.Valid ∧
    st'.consumedWithdrawals.contains wc = true ∧
    st'.consumedBurns.contains bc = true := by
  rcases hv with ⟨hown, hcap, hsolv⟩
  unfold withdrawAtoms at h
  split at h
  · contradiction
  · split at h
    · contradiction
    · rename_i hamt
      split at h
      · contradiction
      · split at h
        · contradiction
        · dsimp only at h
          split at h
          · contradiction
          · rename_i hdelta
            injection h with hst'
            subst hst'
            simp only [Bool.or_eq_true, beq_iff_eq, decide_eq_true_eq, bne_iff_ne, not_or] at hamt hdelta
            refine ⟨⟨hown, by dsimp only; omega, ?_⟩, by simp, by simp⟩
            dsimp only
            have hsub : (st.totalObligations - amt) * wethWeiPerPfethAtom + amt * wethWeiPerPfethAtom =
                        st.totalObligations * wethWeiPerPfethAtom := by
              rw [← Nat.add_mul, Nat.sub_add_cancel (by omega)]
            omega

theorem withdrawAtoms_rejects_replay
    (st st' : WethVaultState) (p1 p2 : Bool)
    (rec1 a1 wc1 bc1 vd1 rd1 rec2 a2 wc2 bc2 vd2 rd2 : Nat)
    (hv : st.Valid)
    (h : withdrawAtoms st p1 rec1 a1 wc1 bc1 vd1 rd1 = some st')
    (hrep : wc2 = wc1 ∨ bc2 = bc1) :
    withdrawAtoms st' p2 rec2 a2 wc2 bc2 vd2 rd2 = none := by
  have hmarks := withdrawAtoms_preserves_valid_and_marks_consumed st st' p1 rec1 a1 wc1 bc1 vd1 rd1 hv h
  unfold withdrawAtoms
  split
  · rfl
  · split
    · rfl
    · rcases hrep with rfl | rfl
      · simp only [hmarks.2.1, ↓reduceIte]
      · split
        · rfl
        · simp only [hmarks.2.2, ↓reduceIte]

end WethVault
