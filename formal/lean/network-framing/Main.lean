import NetworkFraming

open NetworkFraming

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

private def sampleGenesis : String :=
  "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"

private def sampleDomain : NetworkDomain := {
  chainId := "postfiat-local"
  genesisHash := sampleGenesis
  protocolVersion := 1
}

private def demoHashModel : HashModel := {
  payloadHash := fun d p =>
    s!"{d.chainId}|{d.genesisHash}|{d.protocolVersion}|{p.length}|{p.map (·.toNat)}"
  messageId := fun d f t top ph len =>
    s!"{d.chainId}|{d.genesisHash}|{d.protocolVersion}|{f}|{t.getD "*"}|{top}|{ph}|{len}"
}

def main : IO Unit := do
  IO.println "=== Post Fiat Network Framing Formal Model Executable Checks ==="

  -- 1. Topology port assignment and collision rejection
  let localHosts := ["127.0.0.1", "127.0.0.1", "127.0.0.1", "127.0.0.1"]
  match buildPeers localHosts 26650 none with
  | some peers =>
    assertTrue "local topology builds 4 peers" (peers.length == 4)
    assertTrue "local topology bindings are collision-free" ((hostPortBindings peers).length == 8)
  | none => throw (IO.userError "[FAIL] expected local topology to succeed")

  let colliding := ["127.0.0.1", "127.0.0.1"]
  assertTrue "same-host port collision rejected (26650 vs 26652)"
    (buildPeers colliding 26650 (some 26652) == none)
  assertTrue "empty host list rejected"
    (buildPeers [] 26650 none == none)

  -- 2. Domain-bound message framing and verification
  let payload : List UInt8 := [123, 97, 125]
  match frameMessage demoHashModel sampleDomain "validator-0" (some "validator-1") "batch_reference" payload with
  | some msg =>
    assertTrue "framed message verifies under same domain and payload"
      (verifyMessagePayload demoHashModel sampleDomain msg payload)
    assertTrue "tampered payload rejected"
      (!verifyMessagePayload demoHashModel sampleDomain msg [1, 2, 3])
    let otherDomain := { sampleDomain with chainId := "postfiat-other" }
    assertTrue "cross-domain verification rejected"
      (!verifyMessagePayload demoHashModel otherDomain msg payload)
  | none => throw (IO.userError "[FAIL] expected valid domain framing to succeed")

  let badDomain := { sampleDomain with protocolVersion := 0 }
  assertTrue "zero protocol_version rejected"
    (frameMessage demoHashModel badDomain "validator-0" none "topic" payload == none)

  -- 3. Deterministic fault plan delivery and conflict rejection
  let mkMsg (idx : Nat) : FramedMessage := {
    messageId := s!"m-{idx}"
    fromPeer := s!"validator-{idx}"
    toPeer := some s!"validator-{(idx + 1) % 4}"
    topic := "batch_reference"
    payloadHash := s!"h-{idx}"
    payloadLen := 8
  }
  let msgs := [mkMsg 0, mkMsg 1, mkMsg 2, mkMsg 3]
  let plan : FaultPlan := {
    dropIds := ["m-1"]
    duplicateIds := ["m-2"]
    delayIds := ["m-3"]
  }
  match applyFaultPlan msgs plan with
  | some delivery =>
    let ids := delivery.delivered.map (·.messageId)
    assertTrue "fault delivery order matches [m-0, m-2, m-2, m-3]"
      (ids == ["m-0", "m-2", "m-2", "m-3"])
    assertTrue "conservation: 4 + 1 == 4 + 1"
      (delivery.delivered.length + plan.dropIds.length == msgs.length + plan.duplicateIds.length)
  | none => throw (IO.userError "[FAIL] expected valid fault plan to succeed")

  let conflictPlan : FaultPlan := {
    dropIds := ["m-0"]
    duplicateIds := ["m-0"]
    delayIds := []
  }
  assertTrue "drop+duplicate conflict rejected"
    (applyFaultPlan msgs conflictPlan == none)

  IO.println "=== ALL NETWORK FRAMING MODEL CHECKS PASSED ==="
