import FastPayV3.Redemption

namespace FastPayV3

/-! Active collection in prune_finalized_fastpay_records. As in a valid ledger,
object IDs and fence lock IDs are unique. Direct effects are projected to
their lock IDs. An input at u64::MAX prevents retirement of the entire fence. -/

def terminalFence (s : LedgerState) (h : Nat) (keep : List LockId)
    (f : VersionFenceV1) : Bool :=
  !keep.contains f.lockId &&
  !(f.origin == .orderedRecovery && f.decidedAtHeight ≥ h) &&
  !f.inputs.isEmpty &&
  f.inputs.all fun i =>
    i.version < 18446744073709551615 &&
    s.ownedObjects.all fun o => o.id != i.id || i.version < o.version

def retiredInputs (s : LedgerState) (h : Nat) (keep : List LockId) :=
  (s.fences.filter (terminalFence s h keep)).flatMap (·.inputs)

def prune (s : LedgerState) (h : Nat) (keep : List LockId) : LedgerState :=
  let spent := retiredInputs s h keep
  { s with
    mintFloor := some (aboveInputs (s.mintFloor.getD 1) spent)
    fences := s.fences.filter fun f => !terminalFence s h keep f
    reveals := s.reveals.filter fun r =>
      !s.fences.any (fun f => f.lockId == r.lockId) &&
      !inputsOverlap r.certificate.order.inputs spent }

/-- Pre-pass after reconciliation. Redemption independently enables the floor
and collection. Historical pruning alone defers busy blocks to the post-pass. -/
def beginBlock (s : LedgerState) (activation redemption : Option Nat)
    (h : Nat) (keep : List LockId) : LedgerState :=
  if redemptionActive redemption h then prune s h keep
  else if activation.any (· ≤ h) then
    if keep.isEmpty then prune s h keep
    else { s with mintFloor := some (s.mintFloor.getD 1) }
  else s

variable {s : LedgerState} {c : FastPayCertificateV3} {ctx : VerificationContext}
  {h : Nat} {f : VersionFenceV1} {keep : List LockId} {i : OwnedObjectRef}

theorem busy_block_collects (activation : Option Nat) {a : Nat}
    (pos : 0 < a) (active : a ≤ h) :
    beginBlock s activation (some a) h keep = prune s h keep := by
  simp [beginBlock, redemptionActive, pos, active]

theorem busy_block_protects_direct (mem : f ∈ s.fences) (protectedLock : f.lockId ∈ keep) :
    f ∈ (prune s h keep).fences := by
  simp [prune, terminalFence, protectedLock, mem]

theorem prune_keeps_current_decision (mem : f ∈ s.fences)
    (ordered : f.origin = .orderedRecovery) (recent : h ≤ f.decidedAtHeight) :
    f ∈ (prune s h keep).fences := by
  simp [prune, terminalFence, ordered, recent, mem]

theorem prune_retirement (mem : f ∈ s.fences) (gone : f ∉ (prune s h keep).fences)
    (input : i ∈ f.inputs) : i ∈ retiredInputs s h keep := by
  have term : terminalFence s h keep f = true := by
    simpa [prune, mem] using gone
  exact List.mem_flatMap.mpr ⟨f, List.mem_filter.mpr ⟨mem, term⟩, input⟩

theorem retired_not_current (spent : i ∈ retiredInputs s h keep)
    (input : i ∈ c.order.inputs) : currentInputs s c = false := by
  obtain ⟨g, hg, hi⟩ := List.mem_flatMap.mp spent
  have term := (List.mem_filter.mp hg).2
  simp only [terminalFence, Bool.and_eq_true, List.all_eq_true] at term
  apply Bool.eq_false_iff.mpr
  intro live
  obtain ⟨o, ho, same⟩ := List.any_eq_true.mp (List.all_eq_true.mp live i input)
  simp only [Bool.and_eq_true, beq_iff_eq] at same
  have newer := (term.2 i hi).2 o ho
  simp [same.1, same.2] at newer

/-- A retired input cannot authorize settlement now, or match the version
assigned by a later mint that uses the raised floor. -/
theorem prune_blocks_replay (spent : i ∈ retiredInputs s h keep)
    (input : i ∈ c.order.inputs) (later : Nat) (id : ObjectId) :
    (redeemCertificate (prune s h keep) c ctx later).isOk = false ∧
    i.version < mintVersion (prune s h keep) id := by
  have stale : currentInputs (prune s h keep) c = false := retired_not_current (s := s) (c := c) spent input
  refine ⟨?_, mintVersion_above_retired (floor := s.mintFloor.getD 1) rfl spent id⟩
  unfold redeemCertificate
  split
  · rfl
  · rw [stale]; rfl

theorem prune_preserves_live_reveal {r : RecoveryRevealV1}
    (mem : r ∈ s.reveals) (undecided : ∀ g ∈ s.fences, g.lockId ≠ r.lockId)
    (live : currentInputs s r.certificate = true) :
    r ∈ (prune s h keep).reveals := by
  have disjoint : inputsOverlap r.certificate.order.inputs (retiredInputs s h keep) = false := by
    apply Bool.eq_false_iff.mpr
    intro overlap
    obtain ⟨_, input, spent⟩ := (inputsOverlap_iff _ _).mp overlap
    simp [retired_not_current spent input] at live
  simp [prune, mem, disjoint]
  exact undecided

/-- Pruning cannot strand an unfiled claim either. The claim remains eligible
for permanent_redemption, including on busy blocks. -/
theorem prune_preserves_live_claim (claim : LiveClaim s c ctx) :
    LiveClaim (prune s h keep) c ctx := by
  refine ⟨claim.current, ?_, ?_, Nat.lt_of_le_of_lt (List.length_filter_le _ _) claim.room,
    claim.valid, claim.funded⟩
  · apply Bool.eq_false_iff.mpr
    intro bad
    obtain ⟨r, hr, conflict⟩ := List.any_eq_true.mp bad
    have old : conflictingReveal s c = true :=
      List.any_eq_true.mpr ⟨r, (List.mem_filter.mp hr).1, conflict⟩
    simp [claim.consistent] at old
  · apply (ensureInputsUnfenced_ok_iff _ _).mpr
    intro ref input
    apply Bool.eq_false_iff.mpr
    intro blocked
    obtain ⟨g, hg, hr⟩ := (isRefFenced_iff _ _).mp blocked
    have old := (isRefFenced_iff s ref).mpr ⟨g, (List.mem_filter.mp hg).1, hr⟩
    simp [(ensureInputsUnfenced_ok_iff _ _).mp claim.free ref input] at old

/-- Every previously fenced reference remains unusable for redemption,
whether the collector retains its fence or replaces it with the floor. -/
theorem prune_no_double_spend (blocked : isRefFenced s i = true)
    (input : i ∈ c.order.inputs) (later : Nat) :
    (redeemCertificate (prune s h keep) c ctx later).isOk = false := by
  obtain ⟨g, hg, hi⟩ := (isRefFenced_iff _ _).mp blocked
  by_cases mem : g ∈ (prune s h keep).fences
  · cases replay : redeemCertificate (prune s h keep) c ctx later with
    | error => rfl
    | ok pair =>
      rcases pair with ⟨u, fence⟩
      have free := (ensureInputsUnfenced_ok_iff _ _).mp (redemption_effects replay).2.2.1 i input
      have fenced := (isRefFenced_iff (prune s h keep) i).mpr ⟨g, mem, hi⟩
      simp [fenced] at free
  · exact (prune_blocks_replay (ctx := ctx) (prune_retirement hg mem hi) input later i.id).1

end FastPayV3
