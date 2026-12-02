# Message Protocol v1 (Contract C1): Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of the
`pf.ptr` v5 pointer validation rules, raw-byte ML-DSA-65 envelope signing
preimage framing, sealed-mode recipient anonymity, and explorer sender/reward
badge rules specified in `docs/specs/message-protocol-v1.md` and
`proto/postfiat/message/v1/message.proto` (with wire rules implemented in
`wallet-proxy/message-protocol.js` and `scripts/test-message-protocol-vectors.py`).

Run it with Lean 4.20.0:

```bash
cd formal/lean/message-protocol
lake build --wfail
lake exe message_protocol_check
```

Or run the repository checker from the repository root (with `LEAN4CHECKER` set
to the pinned `lean4checker v4.20.0` binary from `formal/lean/lean4checker.sha256`):

```bash
python3 scripts/check-lean-formal-proofs
```

`lean-check.toml` pins the SHA-256 fingerprint of every theorem statement and
every transitively referenced package-local definition for
`scripts/check-lean-formal-proofs`. Zero `sorry`, zero `admit`, zero
`native_decide`, zero custom axioms.

## Scope: what this does and does not show

**It is a model, not the code.** Every definition was written by hand from
`docs/specs/message-protocol-v1.md`, `proto/postfiat/message/v1/message.proto`,
`wallet-proxy/message-protocol.js`, and `scripts/test-message-protocol-vectors.py`
(at `superstructure/manifests` `bf29d01d7`). Nothing links the Lean model
mechanically to the protobuf schemas, JavaScript SDK, or Python test vectors:
no code extraction, no generated code, and no differential test.

**What this model omits:**

- Protobuf3 wire decoding/encoding, canonical map sorting, RFC 8785 JCS JSON,
  unknown-field preservation/rejection, and `LegacyPointerV4` parsing.
- Total serialized `Pointer` protobuf size cap (`<= 256` bytes across all targets):
  `Pointer.lean` enforces `inlinePayload.length ≤ 256` as a necessary upper bound
  only; protobuf framing overhead (tags/varints) is not modeled.
- Cryptographic primitives: SHA-256, ML-DSA-65 signing/verification, X-Wing
  (ML-KEM-768 + X25519) encapsulation, HKDF-SHA256, and XChaCha20-Poly1305 AEAD.
- Base32 multibase CID formatting, hex memo encoding, x402 HTTP header
  serialization, NFT provenance, and Hive governance packet payloads.

## Main proved theorems

Substantive proof weight lives in `u32Be_injective`,
`lengthPrefixed_append_injective`, `signingPreimage_injective`, and
`validPointerFlags_mutually_exclusive_visibility`; the remaining guard theorems
are direct one-step unfoldings of the corresponding validation predicates.

### `MessageProtocol/Pointer.lean`
- `validPointerFlags_rejects_unsupported_bits`: any flag mask above `0x3f` is
  rejected.
- `validPointerFlags_mutually_exclusive_visibility`: every valid `Pointer.flags`
  sets exactly one visibility bit from `{PRIVATE (0x01), PUBLIC (0x02), SEALED (0x20)}`.
- `validPointer_rejects_unspecified_target`: `POINTER_TARGET_UNSPECIFIED` is
  always rejected.
- `validPointer_inline_xor_cid`: valid inline pointers carry a non-empty payload
  within `256` bytes and an empty `cidBin`.
- `validPointer_cid_targets_require_cidv1_raw`: valid `CONTENT_BLOB` and
  `MANIFEST` pointers carry a 36-byte CIDv1 `raw` header (`0x01 0x55 0x12 0x20`)
  and an empty `inlinePayload`.

### `MessageProtocol/Envelope.lean`
- `u32Be_injective`: 4-byte big-endian encoding is injective on `[0, 2^32)`.
- `lengthPrefixed_append_injective`: length-prefixed framing uniquely splits
  framed bytes from arbitrary trailing bytes.
- `signingPreimage_injective`: `envelopeSigningPreimage` is injective over
  `(version, headerBytes, encHeaderBytes, bodyBytes)` within `u32` bounds,
  proving zero cross-field boundary ambiguity.
- `sealed_wrap_hides_recipient_account`: valid `VISIBILITY_SEALED` recipient
  wraps always carry an empty `recipientAccount`.
- `reward_badge_implies_verified_official_sender` and
  `unrecognized_sender_never_gets_reward_badge`: the `"Task reward"` badge
  requires a valid signature, derived-account match, pinned official Task Node
  key, `"pf.reward.v1"` schema, and `VISIBILITY_PRIVATE`.
