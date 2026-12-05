/-
  Hand-written model of `pf.ptr` v5 Pointer flag validation, CIDv1 raw header
  rules, and inline-vs-CID mutual exclusion from `docs/specs/message-protocol-v1.md`,
  `proto/postfiat/message/v1/message.proto`, `wallet-proxy/message-protocol.js`,
  and `scripts/test-message-protocol-vectors.py`.

  This is a model, not verification of the JS/Python/protobuf code. See `README.md`.
-/

namespace MessageProtocol

def pointerFlagPrivate : Nat := 1    -- 0x01
def pointerFlagPublic : Nat := 2     -- 0x02
def pointerFlagEphemeral : Nat := 4  -- 0x04
def pointerFlagTombstone : Nat := 8  -- 0x08
def pointerFlagMultipart : Nat := 16 -- 0x10
def pointerFlagSealed : Nat := 32    -- 0x20

def allowedPointerFlagMask : Nat :=
  pointerFlagPrivate + pointerFlagPublic + pointerFlagEphemeral +
  pointerFlagTombstone + pointerFlagMultipart + pointerFlagSealed

/-- Extract the visibility flag bits `{0x01, 0x02, 0x20}` from `flags` using arithmetic. -/
def hasPrivateBit (flags : Nat) : Bool := (flags % 2) == 1
def hasPublicBit (flags : Nat) : Bool := ((flags / 2) % 2) == 1
def hasSealedBit (flags : Nat) : Bool := ((flags / 32) % 2) == 1

/-- Count how many mutually exclusive visibility bits `{PRIVATE, PUBLIC, SEALED}` are set. -/
def visibilityBitCount (flags : Nat) : Nat :=
  (if hasPrivateBit flags then 1 else 0) +
  (if hasPublicBit flags then 1 else 0) +
  (if hasSealedBit flags then 1 else 0)

/-- Valid `Pointer.flags`: no bits outside `0x3f` (`flags < 64`) and exactly one
    visibility bit from `{0x01, 0x02, 0x20}` is set. -/
def validPointerFlags (flags : Nat) : Bool :=
  flags ≤ allowedPointerFlagMask && visibilityBitCount flags == 1

/-- `Pointer.target` enum (`proto/postfiat/message/v1/message.proto`). -/
inductive PointerTarget where
  | unspecified
  | contentBlob
  | manifest
  | inline
  deriving DecidableEq, Repr

/-- Exact 4-byte IPFS CIDv1 `raw` SHA-256 prefix: `0x01 || 0x55 || 0x12 || 0x20`. -/
def cidV1RawPrefix : List UInt8 := [0x01, 0x55, 0x12, 0x20]

/-- Exact CIDv1 `raw` binary length (4-byte header + 32-byte SHA-256 digest). -/
def cidV1RawLen : Nat := 36

/-- Maximum `PaymentMemo` decoded `memo_data` bytes (`MAX_PAYMENT_MEMO_DATA_BYTES`). -/
def maxPaymentMemoDataBytes : Nat := 256

/-- Checks that `cid` is a 36-byte IPFS CIDv1 `raw` SHA-256 binary CID. -/
def validCidV1Raw (cid : List UInt8) : Bool :=
  cid.length == cidV1RawLen && cid.take 4 == cidV1RawPrefix

/-- Model of a `postfiat.message.v1.Pointer` record. -/
structure Pointer where
  flags : Nat
  target : PointerTarget
  cidBin : List UInt8
  inlinePayload : List UInt8
  deriving DecidableEq, Repr

/-- Validates a `pf.ptr` v5 `Pointer` per Section 3.2 of `docs/specs/message-protocol-v1.md`. -/
def validPointer (p : Pointer) : Bool :=
  if !validPointerFlags p.flags then
    false
  else
    match p.target with
    | .unspecified => false
    | .inline => !p.inlinePayload.isEmpty && p.cidBin.isEmpty && p.inlinePayload.length ≤ maxPaymentMemoDataBytes
    | .contentBlob | .manifest => validCidV1Raw p.cidBin && p.inlinePayload.isEmpty

theorem validPointerFlags_rejects_unsupported_bits (flags : Nat)
    (h : flags > allowedPointerFlagMask) :
    validPointerFlags flags = false := by
  unfold validPointerFlags
  have hle : decide (flags ≤ allowedPointerFlagMask) = false := decide_eq_false (by omega)
  simp [hle]

/-- Any valid `Pointer.flags` sets exactly one of `{PRIVATE, PUBLIC, SEALED}` and
    never sets two visibility bits simultaneously. -/
theorem validPointerFlags_mutually_exclusive_visibility (flags : Nat)
    (h : validPointerFlags flags = true) :
    (hasPrivateBit flags = true ∧ hasPublicBit flags = false ∧ hasSealedBit flags = false) ∨
    (hasPrivateBit flags = false ∧ hasPublicBit flags = true ∧ hasSealedBit flags = false) ∨
    (hasPrivateBit flags = false ∧ hasPublicBit flags = false ∧ hasSealedBit flags = true) := by
  unfold validPointerFlags visibilityBitCount at h
  simp only [Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at h
  rcases h with ⟨_, hcnt⟩
  cases hp : hasPrivateBit flags <;>
  cases hu : hasPublicBit flags <;>
  cases hs : hasSealedBit flags <;>
  simp [hp, hu, hs] at hcnt
  · exact Or.inr (Or.inr ⟨rfl, rfl, rfl⟩)
  · exact Or.inr (Or.inl ⟨rfl, rfl, rfl⟩)
  · exact Or.inl ⟨rfl, rfl, rfl⟩

theorem validPointer_rejects_unspecified_target (p : Pointer)
    (h : p.target = .unspecified) :
    validPointer p = false := by
  unfold validPointer
  split
  · rfl
  · rw [h]

/-- Valid inline pointers carry a non-empty bounded payload and an empty `cidBin`. -/
theorem validPointer_inline_xor_cid (p : Pointer)
    (ht : p.target = .inline)
    (hv : validPointer p = true) :
    p.cidBin = [] ∧ p.inlinePayload ≠ [] ∧ p.inlinePayload.length ≤ maxPaymentMemoDataBytes := by
  unfold validPointer at hv
  split at hv
  · contradiction
  · rw [ht] at hv
    simp only [Bool.and_eq_true, Bool.not_eq_true', List.isEmpty_iff, List.isEmpty_eq_false_iff,
      decide_eq_true_eq] at hv
    rcases hv with ⟨⟨hne, hcid⟩, hlen⟩
    exact ⟨hcid, hne, hlen⟩

/-- Valid `contentBlob` or `manifest` pointers carry a 36-byte CIDv1 `raw` header
    and an empty `inlinePayload`. -/
theorem validPointer_cid_targets_require_cidv1_raw (p : Pointer)
    (ht : p.target = .contentBlob ∨ p.target = .manifest)
    (hv : validPointer p = true) :
    p.cidBin.length = cidV1RawLen ∧ p.cidBin.take 4 = cidV1RawPrefix ∧ p.inlinePayload = [] := by
  unfold validPointer at hv
  split at hv
  · contradiction
  · rcases ht with h1 | h2
    · rw [h1] at hv
      unfold validCidV1Raw at hv
      simp only [Bool.and_eq_true, beq_iff_eq, List.isEmpty_iff] at hv
      rcases hv with ⟨⟨hlen, hpre⟩, hinl⟩
      exact ⟨hlen, hpre, hinl⟩
    · rw [h2] at hv
      unfold validCidV1Raw at hv
      simp only [Bool.and_eq_true, beq_iff_eq, List.isEmpty_iff] at hv
      rcases hv with ⟨⟨hlen, hpre⟩, hinl⟩
      exact ⟨hlen, hpre, hinl⟩

end MessageProtocol
