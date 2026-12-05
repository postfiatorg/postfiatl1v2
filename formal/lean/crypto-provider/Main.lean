import CryptoProvider

open CryptoProvider

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

private def demoOracle : MlDsaOracle Nat Nat := {
  parseKey := fun k => if k > 0 then some (k * 2) else none
  verifyPrepared := fun pk msg sig ctx => pk == msg.length + sig.length + ctx.length
}

def main : IO Unit := do
  IO.println "=== Post Fiat Crypto Provider Formal Model Executable Checks ==="

  -- 1. Signature contexts
  assertTrue "4 distinct signing contexts" (allSignatureContexts.length == 4)

  -- 2. Prepared-key cache equivalence against reference verification
  let c0 : PreparedCache Nat Nat := PreparedCache.empty
  let (c1, r1) := preparedVerify demoOracle c0 10 [1, 2] [3, 4] "0123456789abcdef"
  assertTrue "cache miss matches referenceVerify"
    (r1 == referenceVerify demoOracle 10 [1, 2] [3, 4] "0123456789abcdef")
  let (_, r2) := preparedVerify demoOracle c1 10 [1, 2] [3, 4] "0123456789abcdef"
  assertTrue "cache hit matches referenceVerify"
    (r2 == referenceVerify demoOracle 10 [1, 2] [3, 4] "0123456789abcdef")
  let (_, rBad) := preparedVerify demoOracle c1 0 [1] [2] "ctx"
  assertTrue "invalid key returns false" (!rBad && !referenceVerify demoOracle 0 [1] [2] "ctx")

  -- 3. Address checksum roundtrip and canonical enforcement
  let lower40 : List Char := "0123456789abcdef0123456789abcdef01234567".toList
  let mask : List Char → Nat → Bool := fun _ i => i % 2 == 0
  let checksummed := 'p' :: 'f' :: applyChecksumMask mask lower40
  assertTrue "checksummed address parses to canonical lowercase"
    (match parseAddress mask checksummed with | .ok res => res == ('p' :: 'f' :: lower40) | .error _ => false)
  assertTrue "parseCanonicalAddress rejects checksummed mixed-case form"
    (match parseCanonicalAddress mask checksummed with | .error .notCanonical => true | _ => false)
  assertTrue "parseCanonicalAddress accepts lowercase form"
    (match parseCanonicalAddress mask ('p' :: 'f' :: lower40) with | .ok res => res == ('p' :: 'f' :: lower40) | .error _ => false)
  assertTrue "uppercase PF prefix rejected"
    (match parseAddress mask ('P' :: 'F' :: lower40) with | .error .uppercasePrefix => true | _ => false)

  IO.println "=== ALL CRYPTO PROVIDER MODEL CHECKS PASSED ==="
