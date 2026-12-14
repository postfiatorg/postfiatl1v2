/-! Shared by the Mathlib bounds and the executable PFSH03 sampling check. -/
namespace PFSH02.Params

/-- Reed–Solomon degree bound `D = 565`. -/
def D : Nat := 565

/-- Evaluation domain size `n = |L| = 2^21 = 2,097,152`. -/
def n : Nat := 2 ^ 21

/-- Number of Round-34 opened columns `t = 52`. -/
def t_open : Nat := 52

/-- Proof-of-work zero-bit difficulty `k_pow = 20`. -/
def k_pow : Nat := 20

/-- Number of packed witness + mask polynomials batched in `F_lp`: `l = 164` (`165` polynomials). -/
def l_batch : Nat := 164

end PFSH02.Params
