import PFSH02.Round34

/-!
Decode the three SHA-512 outputs supplied by the Rust test as a single
little-endian integer. This exercises the bit layout independently of the
verifier's sliding four-byte window. Hash computation stays outside Lean.
-/
open PFSH02.Params
namespace PFSH02.Conformance

def draw (bits i : Nat) : Nat := (bits / (2 ^ 24 * n ^ i)) % n

theorem draw_in_domain (bits i : Nat) : draw bits i < n :=
  Nat.mod_lt _ (by decide)

/-- Keep repeated indices. A failed prefix produces the verifier's zero array. -/
def sample (bits : Nat) : List Nat :=
  if bits % 2 ^ k_pow == 0 then 1 :: (List.range t_open).map (draw bits)
  else 0 :: List.replicate t_open 0

theorem sample_length (bits : Nat) : (sample bits).length = t_open + 1 := by
  unfold sample
  split <;> simp

end PFSH02.Conformance
