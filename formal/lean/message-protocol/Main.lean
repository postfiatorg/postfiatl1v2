import MessageProtocol

open MessageProtocol

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat Message Protocol Formal Model Executable Checks ==="

  -- 1. Pointer flag validation
  assertTrue "PRIVATE|EPHEMERAL (0x05) is valid" (validPointerFlags (pointerFlagPrivate + pointerFlagEphemeral))
  assertTrue "PUBLIC|MULTIPART (0x12) is valid" (validPointerFlags (pointerFlagPublic + pointerFlagMultipart))
  assertTrue "SEALED (0x20) is valid" (validPointerFlags pointerFlagSealed)
  assertTrue "PRIVATE|TOMBSTONE (0x09) is valid" (validPointerFlags (pointerFlagPrivate + pointerFlagTombstone))
  assertTrue "PRIVATE|PUBLIC (0x03) rejected" (!validPointerFlags (pointerFlagPrivate + pointerFlagPublic))
  assertTrue "no visibility bit (0x04) rejected" (!validPointerFlags pointerFlagEphemeral)
  assertTrue "unsupported high bit (0x40) rejected" (!validPointerFlags 64)

  -- 2. Pointer target / CIDv1 raw rules
  let sampleCid : List UInt8 := cidV1RawPrefix ++ List.replicate 32 0xab
  let blobPtr : Pointer := {
    flags := pointerFlagPublic
    target := .contentBlob
    cidBin := sampleCid
    inlinePayload := []
  }
  assertTrue "valid contentBlob pointer accepted" (validPointer blobPtr)
  assertTrue "contentBlob with inlinePayload rejected"
    (!validPointer { blobPtr with inlinePayload := [0x01] })
  assertTrue "inline pointer with empty cidBin accepted"
    (validPointer { flags := pointerFlagPrivate, target := .inline, cidBin := [], inlinePayload := [0x01, 0x02] })

  -- 3. Length-prefixed signing preimage framing
  let p1 := envelopeSigningPreimage 1 [0x01, 0x02] [] [0x03]
  let p2 := envelopeSigningPreimage 1 [0x01] [0x02] [0x03]
  assertTrue "distinct field splits yield distinct preimages" (p1 != p2)

  -- 4. Sealed wrap anonymity & Task reward badge
  let sealedWrap : RecipientWrap := {
    recipientKeyIdLen := 32, xwingCiphertextLen := 1120,
    wrapNonceLen := 24, wrappedCekLen := 48, recipientAccount := ""
  }
  assertTrue "sealed wrap with empty account accepted" (validRecipientWrap .sealedMsg sealedWrap)
  assertTrue "sealed wrap with non-empty account rejected"
    (!validRecipientWrap .sealedMsg { sealedWrap with recipientAccount := "pf_bob" })
  assertTrue "official task reward badge accepted"
    (showTaskRewardBadge true "pf_tn" "pf_tn" "pk_tn" "pk_tn" "pf.reward.v1" .privateMsg)
  assertTrue "spoofed sender reward badge rejected"
    (!showTaskRewardBadge true "pf_bob" "pf_bob" "pk_bob" "pk_tn" "pf.reward.v1" .privateMsg)

  IO.println "=== ALL MESSAGE PROTOCOL MODEL CHECKS PASSED ==="
