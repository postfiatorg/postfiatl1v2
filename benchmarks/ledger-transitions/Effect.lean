/- Illustrative frame rule for the NFT postcondition.
   Key denotes a slot, including the storage namespace. Shape captures
   identity, serial, policy flags, tombstones and other fields that global
   checks consume. The payload can carry the owner and outstanding offers.
   This models post-validation only. It makes no claim about authorization,
   fees, transaction ordering or correspondence to the Rust implementation. -/
namespace Effects
variable {Key Shape Payload : Type}
def valid (globalOK : (Key → Shape) → Prop) (rowOK : Shape → Payload → Prop)
    (shape : Key → Shape) (data : Key → Payload) : Prop :=
  globalOK shape ∧ ∀ k, rowOK (shape k) (data k)

-- A compile-time effect restriction keeps shape unchanged by construction.
theorem recheck [DecidableEq Key]
    (globalOK : (Key → Shape) → Prop) (rowOK : Shape → Payload → Prop)
    (shape : Key → Shape) (data : Key → Payload)
    (before : valid globalOK rowOK shape data) (target : Key) (value : Payload) :
    valid globalOK rowOK shape (fun k => if k = target then value else data k)
      ↔ rowOK (shape target) value := by
  constructor
  · intro after
    simpa using after.2 target
  · intro checked
    refine ⟨before.1, ?_⟩
    intro k
    by_cases h : k = target
    · subst k
      simpa using checked
    · simpa [h] using before.2 k
#print axioms recheck
end Effects

namespace Effects
variable {Key Shape Payload : Type}
-- A two-row write can change both rows at once. Global predicates here
-- depend only on the unchanged shape. Balance conservation or any other
-- payload-dependent global predicate would need its own update proof.
theorem recheckPair
    (globalOK : (Key → Shape) → Prop) (rowOK : Shape → Payload → Prop)
    (shape : Key → Shape) (data next : Key → Payload)
    (before : valid globalOK rowOK shape data) (a b : Key)
    (writes : ∀ k, k ≠ a → k ≠ b → next k = data k) :
    valid globalOK rowOK shape next ↔
      rowOK (shape a) (next a) ∧ rowOK (shape b) (next b) := by
  constructor
  · intro after
    exact ⟨after.2 a, after.2 b⟩
  · intro checked
    refine ⟨before.1, ?_⟩
    intro k
    by_cases ha : k = a
    · subst k
      exact checked.1
    by_cases hb : k = b
    · subst k
      exact checked.2
    rw [writes k ha hb]
    exact before.2 k
#print axioms recheckPair
end Effects
