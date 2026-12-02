/-
  Hand-written model of `pf.message.v1` raw-byte ML-DSA-65 signing preimage
  framing, sealed recipient anonymity, and explorer sender/reward badge rules
  from `docs/specs/message-protocol-v1.md`, `wallet-proxy/message-protocol.js`,
  and `scripts/test-message-protocol-vectors.py`.

  Proves full byte-level injectivity of the length-prefixed signing preimage:
  two valid tuples `(version, header_bytes, encryption_header_bytes, body_bytes)`
  with identical preimage bytes are strictly equal field-by-field.

  This is a model, not verification of the JS/Python/protobuf code. See `README.md`.
-/

namespace MessageProtocol

/-- Maximum exclusive 32-bit unsigned integer bound (`2^32`). -/
def u32Bound : Nat := 4294967296

/-- Big-endian 4-byte encoding of a `u32` natural number (`struct.pack(">I", n)`). -/
def u32Be (n : Nat) : List UInt8 :=
  [ UInt8.ofNat (n / 16777216)
  , UInt8.ofNat ((n / 65536) % 256)
  , UInt8.ofNat ((n / 256) % 256)
  , UInt8.ofNat (n % 256)
  ]

/-- ASCII bytes of `"postfiat-l1-v2/message-envelope/v1\x00"`. -/
def domainEnvelopeSign : List UInt8 :=
  ("postfiat-l1-v2/message-envelope/v1".toUTF8.toList) ++ [0x00]

/-- Length-prefixed byte frame `u32Be(len(bs)) ++ bs`. -/
def lengthPrefixed (bs : List UInt8) : List UInt8 :=
  u32Be bs.length ++ bs

/-- Exact Section 4.1 raw-byte ML-DSA-65 signing preimage:
    `"postfiat-l1-v2/message-envelope/v1\x00" || u32_be(version) ||
     u32_be(len(header)) || header || u32_be(len(encHeader)) || encHeader ||
     u32_be(len(body)) || body`. -/
def envelopeSigningPreimage
    (version : Nat) (headerBytes encHeaderBytes bodyBytes : List UInt8) : List UInt8 :=
  domainEnvelopeSign ++
  u32Be version ++
  lengthPrefixed headerBytes ++
  lengthPrefixed encHeaderBytes ++
  lengthPrefixed bodyBytes

private theorem ofNat_val_eq_mod (k : Nat) : (UInt8.ofNat k).toNat = k % 256 := by
  rfl

/-- Big-endian `u32Be` encoding is injective on `[0, 2^32)`. -/
theorem u32Be_injective (a b : Nat) (ha : a < u32Bound) (hb : b < u32Bound)
    (heq : u32Be a = u32Be b) : a = b := by
  unfold u32Be at heq
  unfold u32Bound at ha hb
  simp only [List.cons.injEq, and_true] at heq
  rcases heq with ⟨h3, h2, h1, h0⟩
  have hv3 : (UInt8.ofNat (a / 16777216)).toNat = (UInt8.ofNat (b / 16777216)).toNat :=
    congrArg UInt8.toNat h3
  have hv2 : (UInt8.ofNat ((a / 65536) % 256)).toNat = (UInt8.ofNat ((b / 65536) % 256)).toNat :=
    congrArg UInt8.toNat h2
  have hv1 : (UInt8.ofNat ((a / 256) % 256)).toNat = (UInt8.ofNat ((b / 256) % 256)).toNat :=
    congrArg UInt8.toNat h1
  have hv0 : (UInt8.ofNat (a % 256)).toNat = (UInt8.ofNat (b % 256)).toNat :=
    congrArg UInt8.toNat h0
  simp only [ofNat_val_eq_mod] at hv3 hv2 hv1 hv0
  omega

private theorem append_cancel_left_fixed {α : Type} (p1 p2 r1 r2 : List α)
    (hlen : p1.length = p2.length)
    (h : p1 ++ r1 = p2 ++ r2) :
    p1 = p2 ∧ r1 = r2 := by
  induction p1 generalizing p2 with
  | nil =>
    cases p2 with
    | nil => exact ⟨rfl, h⟩
    | cons _ _ => simp at hlen
  | cons x xs ih =>
    cases p2 with
    | nil => simp at hlen
    | cons y ys =>
      simp only [List.length_cons, Nat.succ.injEq] at hlen
      simp only [List.cons_append, List.cons.injEq] at h
      rcases h with ⟨rfl, htl⟩
      rcases ih ys hlen htl with ⟨rfl, rfl⟩
      exact ⟨rfl, rfl⟩

/-- Any length-prefixed byte slice followed by arbitrary trailing bytes uniquely
    determines both the slice and the trailing remainder. -/
theorem lengthPrefixed_append_injective (x y r1 r2 : List UInt8)
    (hx : x.length < u32Bound) (hy : y.length < u32Bound)
    (h : lengthPrefixed x ++ r1 = lengthPrefixed y ++ r2) :
    x = y ∧ r1 = r2 := by
  unfold lengthPrefixed at h
  rw [List.append_assoc, List.append_assoc] at h
  have h4 : (u32Be x.length).length = (u32Be y.length).length := by
    simp [u32Be]
  rcases append_cancel_left_fixed (u32Be x.length) (u32Be y.length) (x ++ r1) (y ++ r2) h4 h with
    ⟨hu32, hrest⟩
  have hlen : x.length = y.length := u32Be_injective x.length y.length hx hy hu32
  exact append_cancel_left_fixed x y r1 r2 hlen hrest

/-- Main cryptographic framing theorem: `envelopeSigningPreimage` is injective
    over `(version, headerBytes, encHeaderBytes, bodyBytes)` within `u32` bounds,
    eliminating any cross-field boundary ambiguity. -/
theorem signingPreimage_injective
    (v1 v2 : Nat) (h1 h2 e1 e2 b1 b2 : List UInt8)
    (hv1 : v1 < u32Bound) (hv2 : v2 < u32Bound)
    (hh1 : h1.length < u32Bound) (hh2 : h2.length < u32Bound)
    (he1 : e1.length < u32Bound) (he2 : e2.length < u32Bound)
    (hb1 : b1.length < u32Bound) (hb2 : b2.length < u32Bound)
    (heq : envelopeSigningPreimage v1 h1 e1 b1 = envelopeSigningPreimage v2 h2 e2 b2) :
    v1 = v2 ∧ h1 = h2 ∧ e1 = e2 ∧ b1 = b2 := by
  unfold envelopeSigningPreimage at heq
  simp only [List.append_assoc] at heq
  have hdom : domainEnvelopeSign.length = domainEnvelopeSign.length := rfl
  rcases append_cancel_left_fixed domainEnvelopeSign domainEnvelopeSign _ _ hdom heq with ⟨_, heq1⟩
  have hvlen : (u32Be v1).length = (u32Be v2).length := by simp [u32Be]
  rcases append_cancel_left_fixed (u32Be v1) (u32Be v2) _ _ hvlen heq1 with ⟨hv_bytes, heq2⟩
  have hv_eq : v1 = v2 := u32Be_injective v1 v2 hv1 hv2 hv_bytes
  rcases lengthPrefixed_append_injective h1 h2 _ _ hh1 hh2 heq2 with ⟨hh_eq, heq3⟩
  rcases lengthPrefixed_append_injective e1 e2 _ _ he1 he2 heq3 with ⟨he_eq, heq4⟩
  have heq4' : lengthPrefixed b1 ++ [] = lengthPrefixed b2 ++ [] := by
    simpa using heq4
  rcases lengthPrefixed_append_injective b1 b2 [] [] hb1 hb2 heq4' with ⟨hb_eq, _⟩
  exact ⟨hv_eq, hh_eq, he_eq, hb_eq⟩

/-- Envelope visibility enum (`MessageHeader.visibility`). -/
inductive MessageVisibility where
  | unspecified
  | publicMsg
  | privateMsg
  | sealedMsg
  deriving DecidableEq, Repr

/-- Model of a `RecipientWrap` entry in `XWingEncryptionHeader`. -/
structure RecipientWrap where
  recipientKeyIdLen : Nat
  xwingCiphertextLen : Nat
  wrapNonceLen : Nat
  wrappedCekLen : Nat
  recipientAccount : String
  deriving DecidableEq, Repr

/-- Normative wrap byte sizes (Section 4.1) and sealed-mode anonymity rule (Section 4.2).
    Recipient wraps are only valid for encrypted visibilities (`privateMsg`, `sealedMsg`). -/
def validRecipientWrap (vis : MessageVisibility) (w : RecipientWrap) : Bool :=
  (vis == .privateMsg || vis == .sealedMsg) &&
  w.recipientKeyIdLen == 32 &&
  w.xwingCiphertextLen == 1120 &&
  w.wrapNonceLen == 24 &&
  w.wrappedCekLen == 48 &&
  (if vis == .sealedMsg then w.recipientAccount == "" else true)

theorem public_wrap_rejected (w : RecipientWrap) :
    validRecipientWrap .publicMsg w = false := by
  simp [validRecipientWrap]

theorem sealed_wrap_hides_recipient_account (w : RecipientWrap)
    (h : validRecipientWrap .sealedMsg w = true) :
    w.recipientAccount = "" := by
  unfold validRecipientWrap at h
  simp only [Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq, ↓reduceIte] at h
  exact h.2

/-- Explorer display rule: "Verified sender" badge requires valid ML-DSA-65
    signature AND derived sender account matching the on-chain transaction signer. -/
def showVerifiedSender (sigValid : Bool) (derivedAccount onChainSigner : String) : Bool :=
  sigValid && (derivedAccount == onChainSigner)

/-- Explorer display rule: `"Task reward"` badge requires a verified sender whose
    pubkey matches the pinned official Task Node key, schema `"pf.reward.v1"`,
    and `VISIBILITY_PRIVATE`. -/
def showTaskRewardBadge
    (sigValid : Bool)
    (derivedAccount onChainSigner senderPubkey officialTaskNodePubkey schemaName : String)
    (vis : MessageVisibility) : Bool :=
  showVerifiedSender sigValid derivedAccount onChainSigner &&
  (senderPubkey == officialTaskNodePubkey) &&
  (schemaName == "pf.reward.v1") &&
  (vis == .privateMsg)

theorem reward_badge_implies_verified_official_sender
    (sigValid : Bool)
    (derivedAccount onChainSigner senderPubkey officialTaskNodePubkey schemaName : String)
    (vis : MessageVisibility)
    (h : showTaskRewardBadge sigValid derivedAccount onChainSigner senderPubkey
           officialTaskNodePubkey schemaName vis = true) :
    sigValid = true ∧
    derivedAccount = onChainSigner ∧
    senderPubkey = officialTaskNodePubkey ∧
    schemaName = "pf.reward.v1" ∧
    vis = .privateMsg := by
  unfold showTaskRewardBadge showVerifiedSender at h
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  exact ⟨h.1.1.1.1, h.1.1.1.2, h.1.1.2, h.1.2, h.2⟩

theorem unrecognized_sender_never_gets_reward_badge
    (sigValid : Bool)
    (derivedAccount onChainSigner senderPubkey officialTaskNodePubkey schemaName : String)
    (vis : MessageVisibility)
    (hne : senderPubkey ≠ officialTaskNodePubkey) :
    showTaskRewardBadge sigValid derivedAccount onChainSigner senderPubkey
      officialTaskNodePubkey schemaName vis = false := by
  unfold showTaskRewardBadge
  have hbeq : (senderPubkey == officialTaskNodePubkey) = false := beq_false_of_ne hne
  simp [hbeq]

end MessageProtocol
