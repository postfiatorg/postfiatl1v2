import AccountGovV1.StateMachine

/-! The debit sequence in docs/specs/formal-proofs-v1.md tests the remaining
allowance after a refusal. At height four the rejected 41 must leave all 40
available at height five, before the next window begins at height six. -/
namespace AccountGovV1.Conformance

-- The execution fixture begins with one ML-DSA-87 appointment, width five,
-- and a retirement at height ten. Keys name the Rust-verified identities.
def address : RootAddress := ⟨"pf" ++ String.mk (List.replicate 64 'a')⟩

def root (epoch : Nat) : SignedEnvelope :=
  ⟨.slhDsaSha2_256s, "root", true, epoch, epoch + 1⟩

inductive Action where
  | guard (height epoch : Nat)
  | debit (height amount : Nat)
  | deposit (height sequence : Nat) (dual tampered : Bool)

def actions : List Action :=
  [.guard 1 1, .guard 2 2, .debit 3 60, .debit 4 41, .debit 5 40, .debit 6 100,
   .deposit 8 3 false false, .deposit 8 3 true true, .deposit 9 3 true false,
   .deposit 9 3 true false, .deposit 10 4 true false, .deposit 10 4 false false,
   .deposit 11 4 false false]

def actionText : Action → String
  | .guard h e => s!"guard {h} {e} 100"
  | .debit h n => s!"debit {h} {n}"
  | .deposit h seq dual bad => s!"deposit {h} {seq} {dual} {bad}"

def operation (s : AccountState) : Action → AccountGovernanceAction
  | .guard h e => .editFastPayGuard (root e) ⟨address, e, true, some 100⟩ h
  | .debit h n =>
    .checkEverydaySpend ⟨.mlDsa87, "day", true, 2, s.authority.everydaySequence + 1⟩ n h
  | .deposit h seq dual bad =>
    .verifyDirectDeposit ⟨address, if dual then .dual else .rootOnly, 2, "root",
      !bad, if dual then some "day" else none, dual && !bad, seq⟩ h

-- Compare the guard, meter, root sequence and complete epoch intervals.
-- The metering helper runs before the outer everyday sequence commit.
def stateText (s : AccountState) : String :=
  let a := s.authority
  let field := fun (x : Option Nat) => (x.map toString).getD "-"
  let history := String.intercalate "+" (a.epochs.map fun e =>
    s!"{e.activeFromHeight}-{field e.supersededAtHeight}")
  String.intercalate "," [toString a.epoch, toString a.rootSequence, toString a.guard.enabled,
    field a.spending.limit, toString a.spending.window, toString a.spending.used, history]

def rows (s : AccountState) (freeEdit : Bool) : List Action → List String
  | [] => []
  | a :: tail =>
    let (result, next) := match step s (operation s a) with
      | .ok next => ("ok", next)
      | .error err =>
        -- VerifiedDeposit::verify returns Option, without error codes.
        match a with
        | .deposit .. => ("rejected", s)
        | _ => (err, s)
    let (suffix, remaining) := match a with
      | .guard .. =>
        let prepaid := freeEdit && !s.authority.guard.enabled
        let available := freeEdit && !(prepaid && result == "ok")
        (s!"|edit {if prepaid then 0 else 1} {available}", available)
      | _ => ("", freeEdit)
    s!"{stateText s}|{actionText a}|{result}|{stateText next}{suffix}" :: rows next remaining tail

def expected : List String :=
  match initAccount address "root" 5 (some 10) with
  | .error _ => []
  | .ok s =>
    match step s (.appointEverydayKey (root 0) ⟨address, 0, .mlDsa87, "day", none, true⟩ 0) with
    | .error _ => []
    | .ok appointed => rows appointed true actions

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

end AccountGovV1.Conformance
