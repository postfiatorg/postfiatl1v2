/-!
Arc deposit liveness with an enabled era floor, and the standalone Ethereum
registry for contiguous single-block updates. Inputs are route-bound. Hashes
are opaque names. Successful proof checks stand for external cryptography.
-/
namespace BridgeFinality.Arc

structure Header where
  height : Nat
  hash : Nat
  signer : Nat
  successor : Nat
  deriving DecidableEq

structure Table where
  floor : Nat
  tip : Header
  rotations : List Header
  -- Ordinary headers observed while their signing set was active.
  pinned : List (Nat × Nat)

def retain (t : Table) (floor height : Nat) : List (Nat × Nat) :=
  t.pinned.filter fun p => floor < p.1 && height - p.1 ≤ 256

-- The oldest retained interval is open at floor and closed at its rotation.
def advance (t : Table) (h : Header) : Option Table :=
  if h.height ≤ t.tip.height ∨ h.signer ≠ t.tip.successor then none
  else if h.signer = h.successor then
    some { t with tip := h, pinned := retain t t.floor h.height ++ [(h.height, h.hash)] }
  else if t.rotations.length < 64 then some ⟨t.floor, h, t.rotations ++ [h], retain t t.floor h.height⟩
  else some ⟨(t.rotations.headD t.tip).height, h, t.rotations.tail ++ [h],
    retain t (t.rotations.headD t.tip).height h.height⟩

def verifyAndAdmit (t : Table) (h : Header) : Option Table :=
  if h.height ≤ t.floor then none
  else if t.tip.height - h.height > 256 then none
  else if h.height > t.tip.height then advance t h
  else if h.height = t.tip.height then if h = t.tip then some t else none
  else
    let stop := t.rotations.find? (·.height ≥ h.height)
    let signer := (stop.map Header.signer).getD t.tip.successor
    if stop.any (·.height == h.height) then
      if stop = some h then some t else none
    else if (h.height, h.hash) ∈ t.pinned ∧ h.signer = signer ∧ h.successor = signer then some t else none

theorem rotation_bound {t u h} (bound : t.rotations.length ≤ 64)
    (ok : advance t h = some u) :
    u.rotations.length ≤ 64 ∧ u.tip.height > t.tip.height ∧ h.signer = t.tip.successor := by
  unfold advance at ok
  split at ok <;> try contradiction
  split at ok <;> try split at ok
  all_goals cases ok <;> simp_all <;> omega

theorem evicted_interval_rejected {t : Table} {h : Header} (stale : h.height ≤ t.floor) :
    verifyAndAdmit t h = none := by simp [verifyAndAdmit, stale]

theorem stale_header_rejected {t : Table} {h : Header} (stale : 256 < t.tip.height - h.height) :
    verifyAndAdmit t h = none := by simp [verifyAndAdmit, stale]

theorem historical_hash_pinned {t u : Table} {h : Header}
    (old : h.height < t.tip.height)
    (ordinary : (t.rotations.find? (·.height ≥ h.height)).any (·.height == h.height) = false)
    (ok : verifyAndAdmit t h = some u) :
    (h.height, h.hash) ∈ t.pinned := by
  simp [verifyAndAdmit, Nat.not_lt.mpr (Nat.le_of_lt old), Nat.ne_of_lt old, ordinary] at ok
  exact ok.2.2.1.1

theorem eviction_moves_floor {t : Table} {h oldest : Header} {rest : List Header}
    (full : t.rotations = oldest :: rest) (size : rest.length = 63)
    (newer : t.tip.height < h.height) (linked : h.signer = t.tip.successor)
    (rotates : h.signer ≠ h.successor) :
    advance t h = some ⟨oldest.height, h, rest ++ [h], retain t oldest.height h.height⟩ := by
  simp [advance, Nat.not_le.mpr newer, linked, show t.tip.successor ≠ h.successor by omega, full, size]

theorem historical_signer_bound {t u : Table} {h stop : Header}
    (old : h.height < t.tip.height)
    (first : t.rotations.find? (·.height ≥ h.height) = some stop)
    (inside : h.height < stop.height) (ok : verifyAndAdmit t h = some u) :
    h.signer = stop.signer ∧ h.successor = stop.signer := by
  simp [verifyAndAdmit, Nat.not_lt.mpr (Nat.le_of_lt old), Nat.ne_of_lt old, first, Ne.symm (Nat.ne_of_lt inside)] at ok
  repeat' split at ok
  all_goals simp_all

theorem historical_finality_unchanged {t u : Table} {h : Header}
    (old : h.height ≤ t.tip.height) (ok : verifyAndAdmit t h = some u) : u = t := by
  simp only [verifyAndAdmit, Nat.not_lt.mpr old, if_false] at ok
  repeat' split at ok
  all_goals simp_all

-- The finality table admits multiple receipts of the same block. Single use
-- belongs to the separate deposit ledger and survives eviction of an era.
structure Ledger where
  table : Table
  credits : List (Nat × Nat)
  issued : Nat

def settle (s : Ledger) (h : Header) (id amount : Nat) : Option Ledger :=
  if id ∈ s.credits.map Prod.fst then none
  else (verifyAndAdmit s.table h).map fun t => ⟨t, (id, amount) :: s.credits, s.issued + amount⟩

inductive Reachable : Ledger → Prop where
  | initial (h : Header) : Reachable ⟨⟨h.height, h, [], []⟩, [], 0⟩
  | sync {s h t} : Reachable s → advance s.table h = some t → Reachable { s with table := t }
  | deposit {s h id amount u} : Reachable s → settle s h id amount = some u → Reachable u

theorem era_conservation {s} (r : Reachable s) :
    s.table.rotations.length ≤ 64 ∧ (s.credits.map Prod.fst).Nodup ∧
    s.issued = (s.credits.map Prod.snd).sum := by
  induction r with
  | initial => simp
  | sync _ ok ih => exact ⟨(rotation_bound ih.1 ok).1, ih.2⟩
  | @deposit s h id amount u _ ok ih =>
    unfold settle at ok
    split at ok <;> try contradiction
    cases ha : verifyAndAdmit s.table h with
    | none => simp [ha] at ok
    | some t =>
      have bound : t.rotations.length ≤ 64 := by
        by_cases old : h.height ≤ s.table.tip.height
        · rw [historical_finality_unchanged old ha]
          exact ih.1
        · have recent : ¬ s.table.tip.height - h.height > 256 := by omega
          simp only [verifyAndAdmit, Nat.lt_of_not_ge old, recent, if_true, if_false] at ha
          split at ha <;> try contradiction
          exact (rotation_bound ih.1 ha).1
      simp only [ha, Option.map_some, Option.some.injEq] at ok
      subst u
      simp [bound, List.nodup_cons, ih.2, Nat.add_comm, *]

theorem no_era_replay {s : Ledger} {id : Nat} (used : id ∈ s.credits.map Prod.fst)
    (h : Header) (amount : Nat) : settle s h id amount = none := by
  simp [settle, used]

end BridgeFinality.Arc

namespace BridgeFinality.Beacon

structure Header where
  slot : Nat
  block : Nat
  beacon : Nat
  stateRoot : Nat
  receiptsRoot : Nat
  parent : Nat
  deriving DecidableEq

structure Registry where
  slot : Nat
  block : Nat
  beacon : Nat
  retained : List Header

-- The verification predicate binds the old anchor, pinned key and full journal.
def update (verify : Registry → Header → Bool) (capacity : Nat)
    (s : Registry) (h : Header) : Option Registry :=
  if s.slot < h.slot ∧ h.block = s.block + 1 ∧ 0 < capacity ∧
      h.beacon ≠ s.beacon ∧ h.beacon ≠ 0 ∧ h.stateRoot ≠ 0 ∧
      h.receiptsRoot ≠ 0 ∧ h.parent ≠ 0 ∧ verify s h = true then
    some ⟨h.slot, h.block, h.beacon, (h :: s.retained).take capacity⟩
  else none

theorem verified_advance {v n s t h} (ok : update v n s h = some t) :
    v s h = true ∧ s.slot < t.slot ∧ s.block < t.block ∧ t.retained.length ≤ n := by
  unfold update at ok
  split at ok <;> try contradiction
  cases ok
  simp_all
  omega

theorem header_replay_rejected {v n s t h} (ok : update v n s h = some t) :
    update v n t h = none := by
  unfold update at ok
  split at ok <;> try contradiction
  cases ok
  simp [update]

-- The MPT verifier returns the decoded log under a specific receipts root,
-- transaction key and log index. Event IDs denote the entire expected event.
def readEvent (s : Registry) (block tx index expected : Nat)
    (mpt : Nat → Nat → Nat → Option Nat) : Bool :=
  (s.retained.find? (·.block == block)).any fun h =>
    mpt h.receiptsRoot tx index == some expected

theorem retained_mpt_binding {s b k i event mpt}
    (ok : readEvent s b k i event mpt = true) :
    ∃ h ∈ s.retained, h.block = b ∧ mpt h.receiptsRoot k i = some event := by
  unfold readEvent at ok
  cases found : s.retained.find? (·.block == b) with
  | none => simp [found] at ok
  | some h =>
    refine ⟨h, List.mem_of_find?_eq_some found, ?_, ?_⟩
    · have test := List.find?_some found
      simpa using test
    · simpa [found] using ok

-- Account inclusion supplies the only storage root allowed for this slot.
def readStorage (s : Registry) (block address slot : Nat)
    (account storage : Nat → Nat → Option Nat) : Option Nat := do
  let h ← s.retained.find? (·.block == block)
  let root ← account h.stateRoot address
  let word ← storage root slot
  if word = 0 then none else some word

theorem retained_storage_binding {s b address slot account storage value}
    (ok : readStorage s b address slot account storage = some value) :
    ∃ h ∈ s.retained, h.block = b ∧ ∃ root, account h.stateRoot address = some root ∧
      storage root slot = some value ∧ value ≠ 0 := by
  simp only [readStorage, bind, Option.bind_eq_some_iff] at ok
  obtain ⟨h, found, root, ha, word, hs, result⟩ := ok
  have test := List.find?_some found
  refine ⟨h, List.mem_of_find?_eq_some found, by simpa using test, root, ha, ?_⟩
  split at result <;> simp_all

end BridgeFinality.Beacon
