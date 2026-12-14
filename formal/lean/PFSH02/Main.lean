import PFSH02.Conformance

open PFSH02.Params

def main (args : List String) : IO Unit := do
  let some bytes := args.mapM String.toNat? | throw (IO.userError "expected decimal bytes")
  unless bytes.length == 192 && bytes.all (· < 256) do
    throw (IO.userError "expected three 64-byte digest blocks")
  let bits := bytes.foldr (fun b acc => b + 256 * acc) 0
  let params := [n, D, t_open, k_pow, 2 ^ 27, l_batch - 1, n - D + 1]
  IO.println (String.intercalate " " ((params ++ PFSH02.Conformance.sample bits).map toString))
