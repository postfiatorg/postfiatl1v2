/-
  Hand-written Lean 4 model of `crates/pft-token-contracts/src/PFTLockV1.sol`
  (Base ERC-20 PFT lock and Phase 3 proof-verified release).

  Models the core state-machine invariants and bounds from `PFTLockV1.sol`:
  1. Solvency (`PFTLockV1.sol:78-85`): `totalReleased ≤ totalLocked` and
     `tokenBalance ≥ totalLocked - totalReleased` across every `lock`, direct
     unsolicited token transfer (`plainTransferIn`), and proof-verified `release`.
  2. Constructor bounds (`PFTLockV1.sol:73-76`, `165-169`):
     `minimumLockAmount ≥ PFTL_ACCOUNT_RESERVE (10)` and `minimumLockAmount ≤ maxLockAmount`.
  3. Sequential unique nonces (`0 .. nextNonce - 1`) with `records.length = nextNonce`
     and `Nodup` across recorded nonces.
  4. Single-step dual withdrawal/burn commitment replay rejection and
     `ReleaseAboveLocked` guard (`PFTLockV1.sol:90-92`).

  Does NOT model Invariant 4 of `PFTLockV1.sol:86-88` (fixed-supply bound),
  constructor `ZeroAddress`/`NoCode` checks, or multi-step replay persistence.
  This is a model, not verification of the Solidity code or SP1 verifier. See `README.md`.
-/

namespace PftLock

/-- PFTL account reserve floor (`PFTL_ACCOUNT_RESERVE = 10`). -/
def pftlAccountReserve : Nat := 10

/-- Maximum PFTL recipient byte length (`MAX_PFTL_RECIPIENT_BYTES = 256`). -/
def maxPftlRecipientBytes : Nat := 256

/-- Lock record stored at each sequential `nonce`. -/
structure LockRecord where
  nonce : Nat
  holder : Nat
  amount : Nat
  recipientHash : Nat
  deriving DecidableEq, Repr

/-- State of `PFTLockV1`. -/
structure LockState where
  minLockAmount : Nat
  maxLockAmount : Nat
  totalLocked : Nat
  totalReleased : Nat
  nextNonce : Nat
  tokenBalance : Nat
  records : List LockRecord
  consumedWithdrawals : List Nat
  consumedBurns : List Nat
  deriving DecidableEq, Repr

/-- Initialize `PFTLockV1` enforcing constructor bounds (`PFTLockV1.sol:165-169`). -/
def initLock (minLock maxLock initialBalance : Nat) : Option LockState :=
  if maxLock == 0 || minLock < pftlAccountReserve || minLock > maxLock then
    none
  else
    some {
      minLockAmount := minLock
      maxLockAmount := maxLock
      totalLocked := 0
      totalReleased := 0
      nextNonce := 0
      tokenBalance := initialBalance
      records := []
      consumedWithdrawals := []
      consumedBurns := []
    }

/-- Sum of locked amounts recorded across `records`. -/
def sumLockedRecords : List LockRecord → Nat
  | [] => 0
  | r :: rest => r.amount + sumLockedRecords rest

/-- Core invariants of `PFTLockV1`. -/
def LockState.Valid (st : LockState) : Prop :=
  st.minLockAmount ≥ pftlAccountReserve ∧
  st.minLockAmount ≤ st.maxLockAmount ∧
  st.totalReleased ≤ st.totalLocked ∧
  st.tokenBalance ≥ st.totalLocked - st.totalReleased ∧
  st.totalLocked = sumLockedRecords st.records ∧
  st.records.length = st.nextNonce ∧
  (st.records.map (·.nonce)).Nodup ∧
  (∀ r ∈ st.records, r.nonce < st.nextNonce ∧ r.amount ≥ st.minLockAmount ∧ r.amount ≤ st.maxLockAmount)

/-- Unsolicited ERC-20 transfer sent directly to the contract (not recorded as a Lock). -/
def plainTransferIn (st : LockState) (extra : Nat) : LockState :=
  { st with tokenBalance := st.tokenBalance + extra }

/-- Models `lock` / `lockWithPermit` (`_checkLock` + `_pullAndRecord`). -/
def lockTokens (st : LockState) (holder amount recipientLen recipientHash received : Nat) :
    Option (Nat × LockState) :=
  if amount == 0 || amount < st.minLockAmount || amount > st.maxLockAmount then
    none
  else if recipientLen == 0 || recipientLen > maxPftlRecipientBytes then
    none
  else if received != amount then
    none
  else
    let nonce := st.nextNonce
    let recEntry : LockRecord := {
      nonce := nonce
      holder := holder
      amount := amount
      recipientHash := recipientHash
    }
    some (nonce, {
      st with
      totalLocked := st.totalLocked + amount
      nextNonce := nonce + 1
      tokenBalance := st.tokenBalance + received
      records := recEntry :: st.records
    })

/-- Models dormant Phase 3 `release(publicValues, proofBytes)`. -/
def releaseTokens (st : LockState)
    (proofOk : Bool)
    (recipient amount withdrawalCommitment burnCommitment sent received : Nat) :
    Option LockState :=
  if !proofOk || amount == 0 || recipient == 0 then
    none
  else if st.consumedWithdrawals.contains withdrawalCommitment then
    none
  else if st.consumedBurns.contains burnCommitment then
    none
  else if amount > st.totalLocked - st.totalReleased then
    none
  else if sent != amount || received != amount || st.tokenBalance < amount then
    none
  else
    some {
      st with
      totalReleased := st.totalReleased + amount
      tokenBalance := st.tokenBalance - sent
      consumedWithdrawals := withdrawalCommitment :: st.consumedWithdrawals
      consumedBurns := burnCommitment :: st.consumedBurns
    }

theorem initLock_valid (minL maxL bal : Nat) (st : LockState)
    (h : initLock minL maxL bal = some st) :
    st.Valid := by
  unfold initLock at h
  split at h
  · contradiction
  · rename_i hok
    injection h with hst
    subst hst
    simp only [Bool.or_eq_true, beq_iff_eq, decide_eq_true_eq, not_or] at hok
    dsimp only [LockState.Valid]
    refine ⟨by omega, by omega, by omega, by omega, rfl, rfl, by simp, ?_⟩
    intro r hr; simp at hr

theorem plainTransferIn_preserves_valid (st : LockState) (extra : Nat)
    (hv : st.Valid) :
    (plainTransferIn st extra).Valid := by
  rcases hv with ⟨h1, h2, h3, h4, h5, h6, hnd, h7⟩
  exact ⟨h1, h2, h3, by dsimp only [plainTransferIn]; omega, h5, h6, hnd, h7⟩

/-- Every accepted `lockTokens` preserves all `PFTLockV1` invariants, assigns sequential
    unique `nonce = st.nextNonce`, and increments `totalLocked` and `tokenBalance` by `amount`. -/
theorem lockTokens_preserves_valid (st st' : LockState)
    (holder amt rlen rhash rx nonce : Nat)
    (hv : st.Valid)
    (h : lockTokens st holder amt rlen rhash rx = some (nonce, st')) :
    st'.Valid ∧ nonce = st.nextNonce ∧ st'.nextNonce = st.nextNonce + 1 ∧
    st'.totalLocked = st.totalLocked + amt ∧
    st'.tokenBalance = st.tokenBalance + amt := by
  rcases hv with ⟨h1, h2, h3, h4, h5, h6, hnd, h7⟩
  unfold lockTokens at h
  split at h
  · contradiction
  · rename_i hamt
    split at h
    · contradiction
    · split at h
      · contradiction
      · rename_i hrx
        injection h with hpair
        injection hpair with hnonce hst'
        subst hnonce hst'
        simp only [Bool.or_eq_true, beq_iff_eq, decide_eq_true_eq, bne_iff_ne, not_or] at hamt hrx
        refine ⟨⟨h1, h2, by dsimp only; omega, by dsimp only; omega, ?_, ?_, ?_, ?_⟩, rfl, rfl, rfl, by dsimp only; omega⟩
        · simp only [sumLockedRecords]; omega
        · simp only [List.length_cons]; omega
        · simp only [List.map_cons, List.nodup_cons]
          refine ⟨?_, hnd⟩
          intro hmem
          rw [List.mem_map] at hmem
          rcases hmem with ⟨r, hr, hreq⟩
          have := (h7 r hr).1
          omega
        · intro r hr
          simp only [List.mem_cons] at hr
          rcases hr with rfl | hold
          · dsimp only; omega
          · have := h7 r hold; dsimp only; omega

/-- Every accepted `releaseTokens` preserves `totalReleased ≤ totalLocked` and
    `tokenBalance ≥ totalLocked - totalReleased`, and records both
    `withdrawalCommitment` and `burnCommitment` as consumed. -/
theorem releaseTokens_preserves_valid_and_marks_consumed
    (st st' : LockState) (proofOk : Bool) (rec amt wc bc sent rx : Nat)
    (hv : st.Valid)
    (h : releaseTokens st proofOk rec amt wc bc sent rx = some st') :
    st'.Valid ∧
    st'.consumedWithdrawals.contains wc = true ∧
    st'.consumedBurns.contains bc = true := by
  rcases hv with ⟨h1, h2, h3, h4, h5, h6, hnd, h7⟩
  unfold releaseTokens at h
  split at h
  · contradiction
  · split at h
    · contradiction
    · split at h
      · contradiction
      · split at h
        · contradiction
        · rename_i havail
          split at h
          · contradiction
          · rename_i hdelta
            injection h with hst'
            subst hst'
            simp only [Bool.or_eq_true, bne_iff_ne, decide_eq_true_eq, not_or] at hdelta
            refine ⟨⟨h1, h2, by dsimp only; omega, by dsimp only; omega, h5, h6, hnd, h7⟩, by simp, by simp⟩

/-- Replaying either a consumed `withdrawalCommitment` or `burnCommitment` is rejected. -/
theorem releaseTokens_rejects_replay
    (st st' : LockState) (p1 p2 : Bool)
    (rec1 amt1 wc1 bc1 s1 r1 rec2 amt2 wc2 bc2 s2 r2 : Nat)
    (hv : st.Valid)
    (h : releaseTokens st p1 rec1 amt1 wc1 bc1 s1 r1 = some st')
    (hrep : wc2 = wc1 ∨ bc2 = bc1) :
    releaseTokens st' p2 rec2 amt2 wc2 bc2 s2 r2 = none := by
  have hmarks := releaseTokens_preserves_valid_and_marks_consumed st st' p1 rec1 amt1 wc1 bc1 s1 r1 hv h
  unfold releaseTokens
  split
  · rfl
  · rcases hrep with rfl | rfl
    · simp only [hmarks.2.1, ↓reduceIte]
    · split
      · rfl
      · simp only [hmarks.2.2, ↓reduceIte]

end PftLock
