import BridgeFinality.ExportRefund
import BridgeFinality.GovernedIngress
import BridgeFinality.ExternalFinality

/-! Fixed independent fixtures. Rust supplies only the trace to compare. The
state for each next action comes exclusively from the previous Lean step.

The bridge trace in docs/specs/formal-proofs-v1.md checks both ingress
admission and ledger consumption. A correct cap decision cannot compensate
for consuming the wrong amount later in the trace. -/
namespace BridgeFinality.Conformance

def rows {S A : Type} (snapshot : S → String) (step : S → A → String × String × S)
    (s : S) : List A → List String
  | [] => []
  | a :: rest =>
    let (action, result, t) := step s a
    s!"{snapshot s}|{action}|{result}|{snapshot t}" :: rows snapshot step t rest

open GovernedIngress

-- Keys 1,2 are the two ordered py_ecc vectors. Proof i opens key i.
def anchorRow (fault : String) : String :=
  let first : Validator := ⟨1, 70, 1⟩
  let second : Validator := ⟨if fault == "duplicate" then 1 else 2, 30,
    if fault == "pop" then 1 else 2⟩
  let vs := if fault == "rank" then [second, first] else [first, second]
  let ok := anchor (· == ·) (fault != "set") (fault != "table") 100 vs
  s!"-|anchor {fault}|{ok}|-"

def mainnetRow (fault : String) : String :=
  let vs : List Validator := [⟨1, 70, 0⟩, ⟨if fault == "identity" then 0 else 2, 30, 0⟩]
  let ok := registeredAnchor (fault != "genesis") (fault == "both") (· != 0)
    (fault != "set") (fault != "table") (if fault == "total" then 101 else 100) vs
  s!"-|mainnet {fault}|{ok}|-"

def tieRow (order : String) : String :=
  let vs : List Validator := [⟨1, 50, 1⟩, ⟨2, 50, 2⟩]
  let ranked := if order == "ascending" then vs else vs.reverse
  s!"-|tie {order}|{anchor (· == ·) true true 100 ranked}|-"

def solState (s : State) : String :=
  let credits := s.receipts.map fun (h, d) => s!"{d.id}.{h}.{d.atoms}"
  let leaves := s.excluded.map fun l => s!"{l.id}.{l.expiry}.{l.height}"
  -- Zero initial NAV cap, one recipient, no holds or burns in this trace.
  s!"{gross s}:{gross s}:{String.intercalate "," credits}:{String.intercalate "," leaves}"

def solStep (s : State) (a : String × Nat × Nat) : String × String × State :=
  let (op, height, id) := a
  let expiry := if id ≤ 2 then 11 else 20
  let d : Deposit := ⟨id, 5000000, some expiry⟩
  let result : Except String State := match op with
    | "retire" => exclude s ⟨id, expiry, height⟩
    | "refund" | "root" =>
      let pins : Pins := ⟨1, 2, 3⟩
      let leaf : Leaf := ⟨id, expiry, 11⟩
      if refund s pins pins true (op != "root") height leaf leaf then .ok s
      else .error "refund_rejected"
    | _ =>
      let batch := match op with
        | "duplicate" => [d, d]
        | "pair" => [d, { d with id := 2 }]
        | _ => [d]
      credit ⟨10000000, 5000000, 3⟩ s height batch
  (s!"sol {op} {height} {id}", match result with
    | .ok t => ("ok", t)
    | .error reason => (reason, s))

def solRows := rows solState solStep {} [
  ("pair",10,1), ("duplicate",10,1), ("mint",10,1), ("mint",10,1),
  ("retire",10,2), ("retire",11,1), ("mint",11,2), ("retire",11,2),
  ("refund",11,2), ("root",11,2), ("refund",12,2), ("retire",12,2),
  ("mint",12,2), ("mint",12,3), ("mint",13,3), ("mint",16,4)]

def beaconState (s : Beacon.Registry) : String :=
  let hs := s.retained.map fun h => s!"{h.slot}.{h.block}.{h.receiptsRoot}"
  s!"{s.slot}:{s.block}:{String.intercalate "," hs}"

def beaconStep (s : Beacon.Registry) (a : String × Nat) : String × String × Beacon.Registry :=
  let (op, b) := a
  let action := s!"beacon {op} {b}"
  if op == "commit" || op == "invalid" then
    let h : Beacon.Header := ⟨b-10, b, b-10, if b == 21 then 2 else 3, if b == 21 then 1 else 4, 5⟩
    let next := Beacon.update (fun _ _ => op == "commit") 2 s h
    (action, toString next.isSome, next.getD s)
  else if op == "storage" || op == "slot" || op == "address" then
    let account := fun root address : Nat => if root == 2 && address == 1 then some 7 else none
    let storage := fun root slot : Nat => if root == 7 && slot == 0 then some 1000000 else none
    let value := Beacon.readStorage s b (if op == "address" then 0 else 1)
      (if op == "slot" then 1 else 0) account storage
    (action, toString (value == some 1000000), s)
  else
    -- Only trie 1 contains the fixture log, at transaction 0, index 0.
    let mpt := fun root tx index : Nat =>
      if root == 1 && tx == 0 && index == 0 && op != "node" then some 42 else none
    let ok := Beacon.readEvent s b (if op == "key" then 1 else 0) 0
      (if op == "amount" then 43 else 42) mpt
    (action, toString ok, s)

def beaconRows := rows beaconState beaconStep ⟨10, 20, 10, []⟩ [
  ("read",20), ("invalid",21), ("commit",21), ("commit",21),
  ("read",21), ("key",21), ("node",21), ("amount",21),
  ("storage",21), ("slot",21), ("address",21),
  ("commit",22), ("read",22), ("storage",22), ("read",21), ("commit",23),
  ("read",21), ("commit",21)]

def arcState (s : Arc.Table) : String :=
  let showHeader := fun h : Arc.Header => s!"{h.height}.{h.hash}.{h.signer}.{h.successor}"
  let pins := s.pinned.map fun (height, hash) => s!"{height}.{hash}"
  s!"{s.floor}:{showHeader s.tip}:{String.intercalate "," (s.rotations.map showHeader)}:{String.intercalate "," pins}"

def arcStep (s : Arc.Table) (a : String × Arc.Header) : String × String × Arc.Table :=
  let (op, h) := a
  let t := if op == "sync" then Arc.advance s h else Arc.verifyAndAdmit s h
  (s!"arc {op} {h.height} {h.hash} {h.signer} {h.successor}", toString t.isSome, t.getD s)

def arcRows : List String :=
  let rotations := (List.range 65).map fun i =>
    ("sync", Arc.Header.mk (2*(i+1)) (i+1) i ((i+1)%65))
  rows arcState arcStep ⟨0, ⟨0,0,0,0⟩, [], []⟩ (rotations ++ [
    ("sync",⟨130,65,64,0⟩), ("sync",⟨132,66,64,1⟩),
    ("proof",⟨1,1,0,0⟩), ("proof",⟨2,1,0,1⟩),
    ("proof",⟨3,3,1,1⟩), ("proof",⟨3,3,0,0⟩),
    ("proof",⟨4,2,1,2⟩), ("proof",⟨4,9,1,2⟩),
    ("proof",⟨130,65,64,0⟩), ("proof",⟨130,65,0,0⟩),
    ("proof",⟨131,66,0,0⟩), ("proof",⟨131,67,0,0⟩),
    ("sync",⟨132,67,0,1⟩),
    ("proof",⟨131,66,0,0⟩),
    ("proof",⟨131,67,0,0⟩),
    ("proof",⟨131,66,1,1⟩),
    ("sync",⟨387,68,1,1⟩),
    ("proof",⟨131,66,0,0⟩),
    ("sync",⟨388,69,1,1⟩),
    ("proof",⟨131,66,0,0⟩),
    ("proof",⟨132,67,0,1⟩),
    ("sync",⟨389,70,1,1⟩),
    ("proof",⟨132,67,0,1⟩)])

open ExportRefund

def ledgerState (s : JointBridgeState) : String :=
  let status := fun id => match (s.exportPackets id).map (·.status) with
    | none => "-"
    | some .sourceDebited => "D"
    | some .sourceRefunded => "R"
    | some .destinationConsumed => "C"
  let nonces := ([1, 2].filter s.exportNonces).length
  s!"{s.pftlSpendableSupply}:{s.outstandingBridgeClaims}:{s.ethereumSpendableSupply}:{status 1}{status 2}:{nonces}"

def ledgerStep (s : JointBridgeState) (a : String × Nat × Nat) : String × String × JointBridgeState :=
  let (op, id, n) := a
  let result := match op with
    | "export" => l1ExportDebit s id n 40 10 1924992000 10
    | "refund" => l1RefundSource s id (expectedNonConsumptionProofHash 1 id 20) n
    | _ => l1DestinationConsume s id 100 164
  (s!"ledger {op} {id} {n}", toString result.isOk, result.toOption.getD s)

def ledgerRows := rows ledgerState ledgerStep
  (JointBridgeState.init 1 .controlled false 100 10000000 1000000 64) [
    ("export",1,1), ("export",1,2), ("export",2,1), ("refund",1,19),
    ("refund",1,20), ("consume",1,0), ("export",2,2), ("consume",2,0),
    ("consume",2,0), ("refund",2,20)]

def expected : List String :=
  ["valid", "pop", "duplicate", "rank", "table", "set"].map anchorRow ++
    ["valid", "genesis", "identity", "total", "set", "table", "both"].map mainnetRow ++
    ["ascending", "descending"].map tieRow ++ solRows ++ beaconRows ++ arcRows ++ ledgerRows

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
        throw (IO.userError s!"trace mismatch at row {i+1}: expected {expected[i]!}, got {input[i]!}")
    throw (IO.userError s!"trace length mismatch: expected {expected.length}, got {input.size}")
  IO.println s!"matched {input.size} transitions"

end BridgeFinality.Conformance
