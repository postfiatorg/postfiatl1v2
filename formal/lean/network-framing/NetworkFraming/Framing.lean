/-
  Hand-written model of domain-bound message framing and payload verification from
  `crates/network/src/lib.rs` (`NetworkDomain`, `FramedMessage`, `validate_domain`,
  `frame_message`, `verify_message_payload`, `network_payload_hash`).

  Hashes are modelled abstractly via a `HashModel` whose equal-length
  injectivity property (`HashModel.EqualLenPayloadHashInjective`, combining hash
  collision resistance with preimage encoding injectivity) is an explicit
  theorem hypothesis, not an axiom. See `README.md` for differences from the
  newline-delimited Rust preimage encoding.
-/

namespace NetworkFraming

/-- Models `NetworkDomain` in `crates/network/src/lib.rs`. -/
structure NetworkDomain where
  chainId : String
  genesisHash : String
  protocolVersion : Nat
  deriving DecidableEq, Repr

/-- Models `FramedMessage` in `crates/network/src/lib.rs`. -/
structure FramedMessage where
  messageId : String
  fromPeer : String
  toPeer : Option String
  topic : String
  payloadHash : String
  payloadLen : Nat
  deriving DecidableEq, Repr

/-- Lowercase ASCII hex digit predicate, modelling `is_lower_hex_len`. -/
def isLowerHexChar (c : Char) : Bool :=
  ('0' ≤ c && c ≤ '9') || ('a' ≤ c && c ≤ 'f')

/-- Checks exact length and lowercase hex characters (`is_lower_hex_len(s, 96)`). -/
def isLowerHex96 (s : String) : Bool :=
  s.length == 96 && s.toList.all isLowerHexChar

/-- Models `validate_domain` in `crates/network/src/lib.rs`. -/
def validDomain (d : NetworkDomain) : Bool :=
  !d.chainId.trim.isEmpty &&
  !d.genesisHash.trim.isEmpty &&
  isLowerHex96 d.genesisHash &&
  d.protocolVersion != 0

/-- Abstract domain-separated hash oracle for payload and message IDs. -/
structure HashModel where
  payloadHash : NetworkDomain → List UInt8 → String
  messageId : NetworkDomain → String → Option String → String → String → Nat → String

/-- Injectivity of `payloadHash` (hash + preimage encoding combined) on equal-length
    payloads. This is stronger than hash collision resistance alone because it also
    assumes injective domain+payload encoding; in Rust, `validate_domain`
    (`crates/network/src/lib.rs:286-304`) allows embedded `\n` in `chain_id`, which
    can cause preimage ambiguity. -/
def HashModel.EqualLenPayloadHashInjective (hm : HashModel) : Prop :=
  ∀ d1 d2 p1 p2,
    p1.length = p2.length →
    hm.payloadHash d1 p1 = hm.payloadHash d2 p2 →
    d1 = d2 ∧ p1 = p2

/-- Models `frame_message` in `crates/network/src/lib.rs`. -/
def frameMessage (hm : HashModel) (d : NetworkDomain)
    (fromPeer : String) (toPeer : Option String) (topic : String)
    (payload : List UInt8) : Option FramedMessage :=
  if validDomain d then
    let pHash := hm.payloadHash d payload
    let mId := hm.messageId d fromPeer toPeer topic pHash payload.length
    some {
      messageId := mId
      fromPeer := fromPeer
      toPeer := toPeer
      topic := topic
      payloadHash := pHash
      payloadLen := payload.length
    }
  else
    none

/-- Models `verify_message_payload` in `crates/network/src/lib.rs`. -/
def verifyMessagePayload (hm : HashModel) (d : NetworkDomain)
    (msg : FramedMessage) (payload : List UInt8) : Bool :=
  match frameMessage hm d msg.fromPeer msg.toPeer msg.topic payload with
  | none => false
  | some expected =>
    msg.payloadHash == expected.payloadHash &&
    msg.payloadLen == payload.length &&
    expected.messageId == msg.messageId

theorem invalid_domain_rejected_by_frame (hm : HashModel) (d : NetworkDomain)
    (fromPeer : String) (toPeer : Option String) (topic : String) (payload : List UInt8)
    (hInvalid : validDomain d = false) :
    frameMessage hm d fromPeer toPeer topic payload = none := by
  simp [frameMessage, hInvalid]

theorem invalid_domain_rejected_by_verify (hm : HashModel) (d : NetworkDomain)
    (msg : FramedMessage) (payload : List UInt8)
    (hInvalid : validDomain d = false) :
    verifyMessagePayload hm d msg payload = false := by
  simp [verifyMessagePayload, frameMessage, hInvalid]

theorem frame_verify_roundtrip (hm : HashModel) (d : NetworkDomain)
    (fromPeer : String) (toPeer : Option String) (topic : String) (payload : List UInt8)
    (msg : FramedMessage)
    (hFrame : frameMessage hm d fromPeer toPeer topic payload = some msg) :
    verifyMessagePayload hm d msg payload = true := by
  unfold frameMessage at hFrame
  split at hFrame
  · rename_i hValid
    injection hFrame with hMsg
    subst hMsg
    simp [verifyMessagePayload, frameMessage, hValid]
  · contradiction

theorem verify_implies_valid_domain_and_hash (hm : HashModel) (d : NetworkDomain)
    (msg : FramedMessage) (payload : List UInt8)
    (hVer : verifyMessagePayload hm d msg payload = true) :
    validDomain d = true ∧
    msg.payloadHash = hm.payloadHash d payload ∧
    msg.payloadLen = payload.length ∧
    msg.messageId = hm.messageId d msg.fromPeer msg.toPeer msg.topic (hm.payloadHash d payload) payload.length := by
  cases hValid : validDomain d with
  | false =>
    simp [verifyMessagePayload, frameMessage, hValid] at hVer
  | true =>
    simp only [verifyMessagePayload, frameMessage, hValid, ↓reduceIte, Bool.and_eq_true, beq_iff_eq] at hVer
    rcases hVer with ⟨⟨hHash, hLen⟩, hId⟩
    exact ⟨rfl, hHash, hLen, hId.symm⟩

/-- Corollary of `HashModel.EqualLenPayloadHashInjective`: a verified frame uniquely
    determines both the network domain and the exact payload bytes. -/
theorem verify_binds_domain_and_payload (hm : HashModel) (hInj : hm.EqualLenPayloadHashInjective)
    (d1 d2 : NetworkDomain) (msg : FramedMessage) (p1 p2 : List UInt8)
    (h1 : verifyMessagePayload hm d1 msg p1 = true)
    (h2 : verifyMessagePayload hm d2 msg p2 = true) :
    d1 = d2 ∧ p1 = p2 := by
  have ⟨_, hHash1, hLen1, _⟩ := verify_implies_valid_domain_and_hash hm d1 msg p1 h1
  have ⟨_, hHash2, hLen2, _⟩ := verify_implies_valid_domain_and_hash hm d2 msg p2 h2
  exact hInj d1 d2 p1 p2 (hLen1.symm.trans hLen2) (hHash1.symm.trans hHash2)

/-- Corollary of `verify_binds_domain_and_payload`: under
    `HashModel.EqualLenPayloadHashInjective`, verification fails whenever the domain
    or payload differs. -/
theorem verify_rejects_cross_domain_or_tampered_payload (hm : HashModel)
    (hInj : hm.EqualLenPayloadHashInjective)
    (d1 d2 : NetworkDomain) (msg : FramedMessage) (p1 p2 : List UInt8)
    (h1 : verifyMessagePayload hm d1 msg p1 = true)
    (hDiff : d1 ≠ d2 ∨ p1 ≠ p2) :
    verifyMessagePayload hm d2 msg p2 = false := by
  cases h2 : verifyMessagePayload hm d2 msg p2 with
  | false => rfl
  | true =>
    have ⟨hd, hp⟩ := verify_binds_domain_and_payload hm hInj d1 d2 msg p1 p2 h1 h2
    rcases hDiff with hdn | hpn
    · exact False.elim (hdn hd)
    · exact False.elim (hpn hp)

end NetworkFraming
