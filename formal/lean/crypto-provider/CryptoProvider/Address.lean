/-
  Hand-written model of PFTL `pf` address validation, EIP-55-style SHA3-256
  checksummed display, canonical lowercase enforcement, and recipient error
  codes from `crates/crypto_provider/src/address.rs`.

  This is a model, not verification of the Rust code. See `README.md`.
-/

namespace CryptoProvider

/-- Address error variants matching `AddressError` in `crates/crypto_provider/src/address.rs`. -/
inductive AddressError where
  | missingPrefix
  | uppercasePrefix
  | wrongLength
  | nonHex
  | badChecksum
  | notCanonical
  deriving DecidableEq, Repr

/-- Matches `AddressError::is_malformed`. -/
def AddressError.isMalformed : AddressError → Bool
  | .missingPrefix | .uppercasePrefix | .wrongLength | .nonHex => true
  | .badChecksum | .notCanonical => false

/-- Matches `AddressError::recipient_error_code`. -/
def AddressError.recipientErrorCode : AddressError → String
  | .badChecksum => "invalid_recipient_checksum"
  | .notCanonical => "noncanonical_recipient_address"
  | .missingPrefix | .uppercasePrefix | .wrongLength | .nonHex => "invalid_recipient_address"

theorem malformed_iff_invalid_recipient_address (e : AddressError) :
    e.isMalformed = true ↔ e.recipientErrorCode = "invalid_recipient_address" := by
  cases e <;> decide

/-- Hex character helpers matching `crates/crypto_provider/src/address.rs`. -/
def isHexDigit (c : Char) : Bool :=
  ('0' ≤ c && c ≤ '9') || ('a' ≤ c && c ≤ 'f') || ('A' ≤ c && c ≤ 'F')

def isLowerHexDigit (c : Char) : Bool :=
  ('0' ≤ c && c ≤ '9') || ('a' ≤ c && c ≤ 'f')

def toLowerHexChar (c : Char) : Char :=
  match c with
  | 'A' => 'a' | 'B' => 'b' | 'C' => 'c' | 'D' => 'd' | 'E' => 'e' | 'F' => 'f'
  | other => other

def toUpperHexChar (c : Char) : Char :=
  match c with
  | 'a' => 'A' | 'b' => 'B' | 'c' => 'C' | 'd' => 'D' | 'e' => 'E' | 'f' => 'F'
  | other => other

/-- Apply EIP-55-style nibbles (abstracted as a `Nat → Bool` uppercase mask from
    SHA3-256(`postfiat.address.checksum.v1 || 0x00 || hex40`)) to lowercase hex chars. -/
def applyChecksumMask (upperMask : List Char → Nat → Bool) (lowerHex : List Char) : List Char :=
  let rec go (idx : Nat) : List Char → List Char
    | [] => []
    | c :: cs =>
      let c' := if upperMask lowerHex idx then toUpperHexChar c else c
      c' :: go (idx + 1) cs
  go 0 lowerHex

/-- Structural + checksum address validation returning canonical lowercase `pf` + 40 hex chars. -/
def parseAddress (upperMask : List Char → Nat → Bool) (input : List Char) :
    Except AddressError (List Char) :=
  match input with
  | p0 :: p1 :: rest =>
    if (p0 == 'p' || p0 == 'P') && (p1 == 'f' || p1 == 'F') then
      if !(p0 == 'p' && p1 == 'f') then
        .error .uppercasePrefix
      else if rest.length != 40 then
        .error .wrongLength
      else if !(rest.all isHexDigit) then
        .error .nonHex
      else
        let lower := rest.map toLowerHexChar
        if rest == lower || rest == applyChecksumMask upperMask lower then
          .ok ('p' :: 'f' :: lower)
        else
          .error .badChecksum
    else
      .error .missingPrefix
  | _ => .error .missingPrefix

/-- Canonical lowercase check for signed transactions (models `validate_canonical_address`
    in `crates/crypto_provider/src/address.rs`, returning the canonical address on success). -/
def parseCanonicalAddress (upperMask : List Char → Nat → Bool) (input : List Char) :
    Except AddressError (List Char) :=
  match parseAddress upperMask input with
  | .error e => .error e
  | .ok canonical =>
    if input == canonical then .ok canonical else .error .notCanonical

private theorem toLower_toUpper_cancel (c : Char) (h : isLowerHexDigit c = true) :
    toLowerHexChar (toUpperHexChar c) = c := by
  unfold isLowerHexDigit at h
  unfold toUpperHexChar toLowerHexChar
  by_cases ha : c = 'a'
  · subst ha; rfl
  · by_cases hb : c = 'b'
    · subst hb; rfl
    · by_cases hc : c = 'c'
      · subst hc; rfl
      · by_cases hd : c = 'd'
        · subst hd; rfl
        · by_cases he : c = 'e'
          · subst he; rfl
          · by_cases hf : c = 'f'
            · subst hf; rfl
            · have hnotUpper : ¬(c = 'A' ∨ c = 'B' ∨ c = 'C' ∨ c = 'D' ∨ c = 'E' ∨ c = 'F') := by
                intro hu
                rcases hu with rfl | rfl | rfl | rfl | rfl | rfl <;> simp at h
              simp [ha, hb, hc, hd, he, hf]
              split <;> simp_all

private theorem toLower_id_of_lower (c : Char) (h : isLowerHexDigit c = true) :
    toLowerHexChar c = c := by
  unfold isLowerHexDigit at h
  unfold toLowerHexChar
  split <;> simp_all

private theorem isHexDigit_toUpper (c : Char) (h : isLowerHexDigit c = true) :
    isHexDigit (toUpperHexChar c) = true := by
  unfold isLowerHexDigit at h
  unfold toUpperHexChar
  split <;> simp_all [isHexDigit]

private theorem isHexDigit_of_lower (c : Char) (h : isLowerHexDigit c = true) :
    isHexDigit c = true := by
  unfold isLowerHexDigit at h
  simp_all [isHexDigit]

private theorem applyChecksumMask_go_len (m : List Char → Nat → Bool) (orig : List Char)
    (idx : Nat) (cs : List Char) :
    (applyChecksumMask.go m orig idx cs).length = cs.length := by
  induction cs generalizing idx with
  | nil => rfl
  | cons c rest ih => simp [applyChecksumMask.go, ih]

private theorem applyChecksumMask_go_all_hex (m : List Char → Nat → Bool) (orig : List Char)
    (idx : Nat) (cs : List Char)
    (h : cs.all isLowerHexDigit = true) :
    (applyChecksumMask.go m orig idx cs).all isHexDigit = true := by
  induction cs generalizing idx with
  | nil => rfl
  | cons c rest ih =>
    simp only [List.all_cons, Bool.and_eq_true] at h
    simp only [applyChecksumMask.go, List.all_cons, Bool.and_eq_true]
    refine ⟨?_, ih (idx + 1) h.2⟩
    split
    · exact isHexDigit_toUpper c h.1
    · exact isHexDigit_of_lower c h.1

private theorem applyChecksumMask_go_map_lower (m : List Char → Nat → Bool) (orig : List Char)
    (idx : Nat) (cs : List Char)
    (h : cs.all isLowerHexDigit = true) :
    (applyChecksumMask.go m orig idx cs).map toLowerHexChar = cs := by
  induction cs generalizing idx with
  | nil => rfl
  | cons c rest ih =>
    simp only [List.all_cons, Bool.and_eq_true] at h
    simp only [applyChecksumMask.go, List.map_cons, List.cons.injEq]
    refine ⟨?_, ih (idx + 1) h.2⟩
    split
    · exact toLower_toUpper_cancel c h.1
    · exact toLower_id_of_lower c h.1

/-- Roundtrip theorem: formatting any valid canonical 40-char lowercase hex payload
    with `applyChecksumMask` always parses back to the exact same canonical lowercase
    `pf` address under `parseAddress`. -/
theorem checksum_roundtrip_accepted (upperMask : List Char → Nat → Bool) (lowerHex : List Char)
    (hlen : lowerHex.length = 40)
    (hlower : lowerHex.all isLowerHexDigit = true) :
    parseAddress upperMask ('p' :: 'f' :: applyChecksumMask upperMask lowerHex) =
      .ok ('p' :: 'f' :: lowerHex) := by
  unfold parseAddress applyChecksumMask
  have hlen' : (applyChecksumMask.go upperMask lowerHex 0 lowerHex).length = 40 := by
    rw [applyChecksumMask_go_len, hlen]
  have hhex' : (applyChecksumMask.go upperMask lowerHex 0 lowerHex).all isHexDigit = true :=
    applyChecksumMask_go_all_hex upperMask lowerHex 0 lowerHex hlower
  have hmap' : (applyChecksumMask.go upperMask lowerHex 0 lowerHex).map toLowerHexChar = lowerHex :=
    applyChecksumMask_go_map_lower upperMask lowerHex 0 lowerHex hlower
  simp [hlen', hhex', hmap']

/-- Any `PF`, `Pf`, or `pF` prefix is unconditionally rejected with `AddressError.uppercasePrefix`. -/
theorem uppercase_prefix_rejected (upperMask : List Char → Nat → Bool) (p0 p1 : Char) (rest : List Char)
    (hpf : (p0 = 'p' ∨ p0 = 'P') ∧ (p1 = 'f' ∨ p1 = 'F'))
    (hnotlower : ¬(p0 = 'p' ∧ p1 = 'f')) :
    parseAddress upperMask (p0 :: p1 :: rest) = .error .uppercasePrefix := by
  unfold parseAddress
  rcases hpf with ⟨rfl | rfl, rfl | rfl⟩
  · exact absurd ⟨rfl, rfl⟩ hnotlower
  · rfl
  · rfl
  · rfl

/-- `parseCanonicalAddress` only succeeds when the input equals its canonical lowercase output
    (so mixed-case checksummed addresses are rejected with `notCanonical` in signed transactions). -/
theorem parseCanonicalAddress_rejects_noncanonical
    (upperMask : List Char → Nat → Bool) (input canonical : List Char)
    (hparse : parseAddress upperMask input = .ok canonical)
    (hne : input ≠ canonical) :
    parseCanonicalAddress upperMask input = .error .notCanonical := by
  unfold parseCanonicalAddress
  rw [hparse]
  have hbeq : (input == canonical) = false := beq_false_of_ne hne
  simp [hbeq]

/-- Corollary: any valid checksummed address that differs from its lowercase form
    (contains at least one uppercased hex letter) fails `parseCanonicalAddress` with
    `AddressError.notCanonical`. -/
theorem checksummed_mixed_case_rejected_as_canonical
    (upperMask : List Char → Nat → Bool) (lowerHex : List Char)
    (hlen : lowerHex.length = 40)
    (hlower : lowerHex.all isLowerHexDigit = true)
    (hmixed : applyChecksumMask upperMask lowerHex ≠ lowerHex) :
    parseCanonicalAddress upperMask ('p' :: 'f' :: applyChecksumMask upperMask lowerHex) =
      .error .notCanonical := by
  have hparse := checksum_roundtrip_accepted upperMask lowerHex hlen hlower
  refine parseCanonicalAddress_rejects_noncanonical upperMask
    ('p' :: 'f' :: applyChecksumMask upperMask lowerHex) ('p' :: 'f' :: lowerHex) hparse ?_
  intro heq
  injection heq with _ htl
  injection htl with _ hbody
  exact hmixed hbody

end CryptoProvider
