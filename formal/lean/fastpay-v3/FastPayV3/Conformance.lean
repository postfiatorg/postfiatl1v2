import FastPayV3.Pruning

/-! Independent replay for crates/execution/tests/lean_fastpay_v3_conformance.rs.
IDs name the signed fixture bodies checked by Rust. Only the final comparison
reads Rust rows. The model runs the same history under three activation heights.

See the FastPay trace in docs/specs/formal-proofs-v1.md. A reveal refusal
is observable even when subsequent recovery leads to the same balance. -/
namespace FastPayV3.Conformance

def ctx : VerificationContext :=
  { committee := [0, 1, 2, 3], expectedDomain := 1, committeeEpoch := 7
    policy := ⟨90, 20, 20⟩, quorum := 3
    verifyOwnerSig := fun owner order sig => owner == 1 && sig == order.nonce
    verifyValidatorSig := fun v order sig => sig == v * 10 + order.nonce
    deriveOutputId := fun _ nonce _ _ => 10 + nonce }

def version (n : Nat) := if n == 1 then 7 else 1

def initial : LedgerState :=
  { LedgerState.empty with
    accounts := [⟨1, 100⟩]
    ownedObjects := [1, 2, 3, 4, 5].map fun n => ⟨n, version n, 1, 100, nativeAssetId⟩ }

def cert (n : Nat) : FastPayCertificateV3 :=
  let window : RecoveryMeta := match n with
    | 2 => ⟨7, 100, 110, 130⟩
    | 3 => ⟨7, 110, 130, 140⟩
    | _ => ⟨7, 100, 110, 120⟩
  let core : OrderCore :=
    ⟨1, window, .transfer [⟨n, version n⟩] [⟨2, 99, nativeAssetId⟩] 1 n⟩
  ⟨⟨core, core⟩, 1, n, [0, 1, 2].map fun v => ⟨v, v * 10 + n⟩⟩

inductive Action where
  | file (n : Nat)
  | decide (n : Nat)
  | direct (n : Nat)
  | beginBlock (direct : List Nat)
  | finish (direct : List Nat)
  | wrap (n : Nat)

def actions : List (Nat × Action) :=
  [(119, .file 1), (119, .file 2), (120, .beginBlock []), (120, .decide 1),
   (120, .decide 1), (120, .file 4),
   (121, .direct 3), (121, .beginBlock [3]), (121, .file 4), (121, .file 4),
   (121, .decide 4), (121, .finish [3]), (122, .beginBlock []), (122, .file 4),
   (130, .decide 2), (130, .finish []), (131, .beginBlock []),
   (131, .wrap 4), (131, .file 4), (1000000, .file 5)]

def locks (ns : List Nat) := ns.map fun n => (cert n).order.lockId

-- The fixture uses native orders. An idempotent decision burns nothing.
def confirmed (s t : LedgerState) :=
  let fee := t.burnedFees - s.burnedFees
  s!"fastpay_recovery_confirmed:{fee}:{fee}"

def step (a h : Nat) (s : LedgerState) : Action → String × String × LedgerState
  | .direct n =>
    let label := s!"direct {n}"
    match applyOwnedTransferCertV3 s (cert n) ctx h with
    | .ok (t, _) => (label, "applied", t)
    | .error _ => (label, "rejected", s)
  | .file n =>
    let label := s!"file {n}"
    match fileCertificate (some a) false s (cert n) ctx h with
    | .ok (t, none) => (label, "fastpay_recovery_certificate_revealed:0:0", t)
    | .ok (t, some _) => (label, confirmed s t, t)
    | .error _ => (label, "fastpay_recovery_reveal_rejected:0:0", s)
  | .decide n =>
    let c := cert n
    let label := s!"decide {n}"
    match confirmRevealed (some a) s ⟨c.order, c.ownerPubkey, c.ownerSig⟩ ctx h with
    | .ok (t, _) => (label, confirmed s t, t)
    | .error _ => (label, "fastpay_recovery_decision_rejected:0:0", s)
  | .beginBlock ns =>
    (s!"begin {ns}", "ok", FastPayV3.beginBlock s (some 121) (some a) h (locks ns))
  | .finish ns => (s!"finish {ns}", "ok", prune s h (locks ns))
  | .wrap n =>
    let label := s!"wrap {n}"
    match wrapToOwned s 1 1 100 nativeAssetId n ctx with
    | .ok (t, _) => (label, "minted", t)
    | .error _ => (label, "rejected", s)

-- Compress immutable records only after checking every modeled field.
def fenceText (f : VersionFenceV1) : String :=
  let n := (f.certificate.map (·.order.nonce)).getD 0
  if f != makeConfirmedFence (cert n) f.decidedAtHeight f.origin then "invalid-fence"
  else
    let origin := if f.origin == .consensusless then "D" else "R"
    s!"{n}{origin}@{f.decidedAtHeight}"

def revealText (r : RecoveryRevealV1) : String :=
  let n := r.certificate.order.nonce
  let c := cert n
  if r != ⟨c.order.lockId, c.order, certificateDigest c, r.revealedAtHeight, c⟩ then "invalid-reveal"
  else s!"{n}@{r.revealedAtHeight}"

def stateText (s : LedgerState) : String :=
  let accounts := s.accounts.map fun a => s!"{a.addr}:{a.balance}"
  let objects := (s.ownedObjects.mergeSort (fun x y => x.id ≤ y.id)).map fun o =>
    s!"{o.id}.{o.version}:{o.owner}:{o.value}:{o.asset}"
  let floor := (s.mintFloor.map toString).getD "-"
  String.intercalate "/" [String.intercalate "," accounts, String.intercalate "," objects,
    String.intercalate "," (s.reveals.map revealText), String.intercalate "," (s.fences.map fenceText),
    floor, toString s.burnedFees]

def rows (activation : Nat) (s : LedgerState) : List (Nat × Action) → List String
  | [] => []
  | (h, action) :: tail =>
    let (label, result, t) := step activation h s action
    s!"{stateText s}|{activation} {h} {label}|{result}|{stateText t}" :: rows activation t tail

def expected := [120, 121, 122].flatMap fun a => rows a initial actions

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

end FastPayV3.Conformance
