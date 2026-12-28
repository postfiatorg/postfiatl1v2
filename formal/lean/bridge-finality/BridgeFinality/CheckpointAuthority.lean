/-!
Current PFTLReceiptFinalityVerifierV2.sol storage transitions at db159c4e1.
VerifierV2.lean retains the pre-hardening model and its counterexamples.
We start after proof, domain and packet checks, and model only committed calls
(successful controller callback and matching digest for mint or cancellation).
A checkpoint maps to its height and authority together. Zero denotes absence
in both Solidity mappings. The constructor installs a nonzero anchor pair.
-/
namespace BridgeFinality.CheckpointAuthority

structure State where
  tip : Nat
  tipHeight : Nat
  height : Nat → Nat
  authority : Nat → Nat
  usedProof : Nat → Bool
  usedReceipt : Nat → Bool

def initial (anchor height authority : Nat) : State where
  tip := anchor
  tipHeight := height
  height := fun k => if k = anchor then height else 0
  authority := fun k => if k = anchor then authority else 0
  usedProof := fun _ => false
  usedReceipt := fun _ => false

structure Claim where
  prior : Nat
  priorHeight : Nat
  starting : Nat
  result : Nat
  finalized : Nat
  resulting : Nat
  segment : Nat
  nullifier : Nat

/-- Mint and cancellation share the same receipt and proof replay keys. -/
inductive Call where
  | advance
  | mint (id : Nat)
  | cancel (id : Nat)
  deriving DecidableEq

def Call.receipt : Call → Option Nat
  | .advance => none
  | .mint id | .cancel id => some id

def ancestry (s : State) (c : Claim) : Bool :=
  c.segment != 0 && s.authority c.prior != 0 &&
  s.height c.prior == c.priorHeight && c.priorHeight < c.finalized &&
  c.starting == s.authority c.prior && c.resulting != 0

/-- _advanceTipIfStrictlyGreater permits a receipt on an existing checkpoint.
    _recordCheckpoint permits a fresh child of the tip only. -/
def record (s : State) (c : Claim) (call : Call) : Option State :=
  if s.height c.result ≠ 0 then
    if call.receipt.isSome ∧ s.height c.result = c.finalized ∧
        s.authority c.result = c.resulting then some s else none
  else if c.prior = s.tip ∧ s.tipHeight < c.finalized then
    some { s with
      tip := c.result
      tipHeight := c.finalized
      height := fun k => if k = c.result then c.finalized else s.height k
      authority := fun k => if k = c.result then c.resulting else s.authority k }
  else none

def commit (s : State) (c : Claim) (call : Call) : Option State :=
  if !ancestry s c || c.result == 0 || c.nullifier == 0 || s.usedProof c.nullifier ||
      call.receipt.any (fun id => id == 0 || s.usedReceipt id) then none
  else (record s c call).map fun next => { next with
    usedProof := fun k => k == c.nullifier || s.usedProof k
    usedReceipt := fun k => call.receipt == some k || s.usedReceipt k }

theorem commit_spec {s t : State} {c : Claim} {call : Call}
    (h : commit s c call = some t) :
    s.authority c.prior ≠ 0 ∧ c.starting = s.authority c.prior ∧
    s.height c.prior = c.priorHeight ∧ c.priorHeight < c.finalized ∧
    s.tipHeight ≤ t.tipHeight ∧
    (s.height c.result = 0 → c.prior = s.tip ∧ s.tipHeight < t.tipHeight) ∧
    (call = .advance → s.tipHeight < t.tipHeight) ∧
    t.height c.result = c.finalized ∧ t.authority c.result = c.resulting ∧
    (∀ k, s.height k ≠ 0 → t.height k = s.height k ∧ t.authority k = s.authority k) ∧
    t.usedProof c.nullifier ∧ (∀ id, call.receipt = some id → t.usedReceipt id) := by
  unfold commit at h
  split at h
  · cases h
  next valid =>
    simp [ancestry, and_assoc] at valid
    rcases valid with ⟨_, trusted, prior, later, starts, _⟩
    refine ⟨trusted, starts, prior, later, ?_⟩
    unfold record at h
    split at h
    · next known =>
      split at h
      · next same =>
        simp only [Option.map_some, Option.some.injEq] at h
        subst t
        rcases same with ⟨receipt, height, auth⟩
        have notAdvance : call ≠ .advance := by
          intro eq
          subst call
          cases receipt
        simp [known, notAdvance, height, auth, Nat.ne_of_gt (Nat.zero_lt_of_lt later)]
        exact fun _ eq => Or.inl eq
      · cases h
    · next fresh =>
      split at h
      · next grows =>
        simp only [Option.map_some, Option.some.injEq] at h
        subst t
        simp at fresh
        simp
        refine ⟨Nat.le_of_lt grows.2, fun _ => grows, fun _ => grows.2, ?_, fun _ eq => Or.inl eq⟩
        intro k hk
        have ne : k ≠ c.result := by intro eq; subst k; exact hk fresh
        simp [ne]
      · cases h

theorem consumed_receipt_rejected {s : State} {id : Nat} (used : s.usedReceipt id)
    (c : Claim) : commit s c (.mint id) = none ∧ commit s c (.cancel id) = none := by
  simp [commit, Call.receipt, used]

theorem consumed_proof_rejected {s : State} {c : Claim} (used : s.usedProof c.nullifier)
    (call : Call) : commit s c call = none := by
  simp [commit, used]

end BridgeFinality.CheckpointAuthority
