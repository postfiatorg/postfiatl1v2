import NavcoinVault.Provenance

/-! The NAVCoin trace in docs/specs/formal-proofs-v1.md checks two distinct
uniqueness rules. Registration excludes an account pledged across routes.
Source binding checks the evidence for the existing route. -/
namespace NavcoinVault.Conformance
open Provenance

def policy (account : Nat) : Policy :=
  ⟨account, [.ed25519 1, .mlDsa65 5], [.ed25519 2, .ed25519 3, .ed25519 4], 2⟩

def route : Route := ⟨"NAV", "issuer", [policy 1, policy 2]⟩

def registration (account : Nat) : String :=
  let candidate := [route, ⟨"other-NAV", "other", [policy account]⟩]
  let result := if uniqueAccounts candidate then s!"ok|{candidate.length}"
                else "nav_reserve_double_pledge|1"
  s!"1|register other {account}|{result}"

-- Two authenticated sources in the frozen parent, each worth half of R.
-- The overlay is fixed independently of the external source signatures.
def half : Nat := 50_000_000_000

def evidence (account : Nat) (test : String) : Evidence :=
  let value := if test == "wrong-net" then half + 1 else half
  let sign := fun (key : Key) (t : Option Nat) =>
    Signature.mk key t ⟨"issuer", 7, account, account, value, t⟩ true
  let a := sign (.ed25519 2) (some 1)
  let b := sign (.ed25519 3) (some 2)
  let pq := sign (.mlDsa65 5) none
  let sigs := match test with
    | "unsigned" => []
    | "ml-dsa-65" => [pq]
    | "bad-pq" => [{ pq with valid := false }]
    | "tls" => [a,b]
    | "unlisted" => [sign (.ed25519 7) none]
    | "insufficient" => [a]
    | "duplicate" => [a,a]
    | "mixed" => [a, sign (.ed25519 3) none]
    | "transcript" => [{ a with transcript := some 99 }, b]
    | _ => [sign (.ed25519 1) none]
  ⟨account, value, sigs⟩

def binding (test : String) : String :=
  let asset : NavAssetGovernance :=
    ⟨"NAV", "issuer", "operator", ⟨"issuer", "root", "day", 1, []⟩, 6, 1_000_000, "prev", 890, false, false⟩
  let tls := ["tls", "insufficient", "duplicate", "mixed", "transcript"].contains test
  let first := evidence 1 (if test == "unsigned" then "ed25519" else test)
  let second := evidence 2 (if tls then "tls" else if test == "unsigned" then test else "ed25519")
  let sources := if test == "missing" then [first] else [first, second]
  let x : Submission := ⟨asset, "issuer", 8, 1_000_000, "packet", 7, 2 * half, sources⟩
  let overlay := 1_000_000_000
  let result := match submit [route] route x with
    | .error _ => "rejected|-"
    | .ok pkt => s!"ok|{pkt.epoch},{x.net},{overlay},{x.net + overlay}"
  s!"-|bind {test}|{result}"

def expected : List String :=
  [registration 1, registration 3] ++
    ["ed25519", "ml-dsa-65", "tls", "unsigned", "missing", "unlisted",
     "insufficient", "duplicate", "mixed", "transcript", "bad-pq", "wrong-net"].map binding

def accepts (input : List String) : Bool := !input.isEmpty && input == expected

theorem accepted_trace_exact (input : List String) (h : accepts input = true) :
    input = expected := by
  simp [accepts] at h
  exact h.2

def checkFile (path : String) : IO Unit := do
  let input ← IO.FS.lines path
  unless accepts input.toList do
    for i in [:min input.size expected.length] do
      if input[i]! != expected[i]! then
        throw (IO.userError s!"trace mismatch at row {i+1}: expected {(expected[i]!).take 240}, got {input[i]!.take 240}")
    throw (IO.userError s!"trace length mismatch: expected {expected.length}, got {input.size}")
  IO.println s!"matched {input.size} transitions"

end NavcoinVault.Conformance
