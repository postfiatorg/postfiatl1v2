# Crypto Provider (ML-DSA-65 Prepared-Key Cache and `pf` Address Checksums): Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of two
parts of `crates/crypto_provider`:

1. `CryptoProvider/PreparedCache.lean`: the four ML-DSA-65 signing contexts and
   the 64-entry FIFO prepared-key verification cache (`MlDsa65PreparedCache`,
   `prepared_ml_dsa_65_verify`, `ml_dsa_65_verify_arrays_reference`) in
   `crates/crypto_provider/src/lib.rs`.
2. `CryptoProvider/Address.lean`: the `pf` + 40-hex address parser, EIP-55-style
   checksummed display, canonical lowercase transaction rule, and recipient
   error-code mapping in `crates/crypto_provider/src/address.rs`.

Run it with Lean 4.20.0:

```bash
cd formal/lean/crypto-provider
lake build --wfail
lake exe crypto_provider_check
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
`crates/crypto_provider/src/lib.rs` and `crates/crypto_provider/src/address.rs`
(at `superstructure/manifests` `bf29d01d7`). Nothing links the Lean model
mechanically to the Rust source: no code extraction, no generated code, and no
differential test.

**What this model omits:**

- FIPS 204 ML-DSA-65 lattice cryptography, NTT/polynomial arithmetic, SP1 guest
  NTT precompile circuits, key generation, signing, and constant-time or
  `Zeroizing` memory handling.
- SHA3-384 (`hash_hex` / `address_from_public_key`) and SHA3-256
  (`ADDRESS_CHECKSUM_DOMAIN`) hash implementations (abstracted in `Address.lean`
  as an arbitrary `upperMask : List Char → Nat → Bool` function).
- Rust mutex locking (`OnceLock<Mutex<MlDsa65PreparedCache>>`) and `BTreeMap`
  data structure internals.
- Non-ASCII error precedence in `crates/crypto_provider/src/address.rs`: Rust
  `address_hex_part` checks `is_ascii()` (returning `NonHex`) before checking
  `bytes.len() != 42` (`WrongLength`), whereas `Address.lean::parseAddress`
  checks length before hex-character membership. Also `validate_canonical_address`
  returns `Result<(), AddressError>` in Rust while `parseCanonicalAddress` returns
  `Except AddressError (List Char)` in Lean.

## Main proved theorems

### `CryptoProvider/PreparedCache.lean`
- `signature_contexts_pairwise_distinct`: the four signing contexts (`tx/v1`,
  `block-certificate/v1`, `bridge-witness/v1`, `admission-receipt/v1`) are
  pairwise distinct.
- `empty_cache_sound` and `prepareKey_preserves_sound`: FIFO preparation and
  eviction always preserve cache capacity (`<= 64`), unique keys, and sound
  `parseKey` bindings.
- `preparedVerify_eq_reference`: for every sound cache state, guest-accelerated
  `preparedVerify` returns the exact same boolean as uncached `referenceVerify`
  and preserves cache soundness.

### `CryptoProvider/Address.lean`
- `malformed_iff_invalid_recipient_address`: `AddressError.isMalformed` holds
  if and only if `recipientErrorCode = "invalid_recipient_address"`.
- `checksum_roundtrip_accepted`: any valid 40-char lowercase hex payload
  formatted with `applyChecksumMask` always parses back to the exact canonical
  lowercase `pf` address.
- `uppercase_prefix_rejected`: `PF`, `Pf`, and `pF` prefixes always fail with
  `AddressError.uppercasePrefix`.
- `parseCanonicalAddress_rejects_noncanonical`: mixed-case checksummed
  addresses always fail canonical transaction parsing with
  `AddressError.notCanonical`.
