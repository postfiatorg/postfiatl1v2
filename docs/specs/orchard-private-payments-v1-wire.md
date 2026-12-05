# Orchard reference wallet encoding

This is the wallet companion to the [Orchard payment specification](orchard-private-payments-v1.md). The [common encodings](orchard-private-payments-v1.md#common-encodings) define canonical field and scalar hashing. Consensus verifies the commitment, proof and ciphertext binding. The following format governs construction and recovery in the reference wallet.

This section defines the reference wallet’s interoperable note record and ciphertext. Consensus treats the encrypted output as opaque bytes: it enforces the 4,096-byte limit and binds those bytes through the applicable hashes and signatures, but it does not enforce this wallet envelope, decryptability, seed derivation, or recipient custody.

### Seed-derived note material

The reference wallet accepts a 32-byte seed encoded as 64 lowercase hexadecimal characters. Define:

```text
derive_bytes(label, seed) =
    first_32_bytes(
        SHA3-512(
            ASCII("postfiat.asset_orchard.derive_bytes.v1") ||
            L(ASCII(label)) ||
            L(seed)
        )
    )
```

Use the base-field hash described under “Pool domain”. For a scalar use the same counter with the raw domain `postfiat.hash_to_pallas_scalar.v1`. Take the first canonical little-endian Pallas scalar that is nonzero. Derive fields in this order:

```text
diversifier = first_11_bytes(
    derive_bytes("postfiat.asset_orchard.wallet_note.diversifier.v1", seed)
)

rseed = derive_bytes(
    "postfiat.asset_orchard.wallet_note.rseed.v1",
    seed
)

rho = HashToPallasBase(
    "postfiat.asset_orchard.wallet_note.rho.v1",
    seed
)

nk = HashToPallasBase(
    "postfiat.asset_orchard.wallet_note.nk.v1",
    seed
)

rivk = HashToPallasScalar(
    "postfiat.asset_orchard.wallet_note.rivk.v1",
    seed
)

spend_auth_sk = HashToPallasScalar(
    "postfiat.asset_orchard.wallet_note.spend_auth_sk.v1",
    seed
)

ak = RedPallasSpendAuthVerificationKey(spend_auth_sk)

g_d = PallasPoint::hash_to_curve(
    "postfiat.asset_orchard.wallet_note.g_d.v1"
)(seed)

ivk = CommitIvk(ak, nk, rivk)
pk_d = [ivk]g_d

psi = HashToPallasBase(
    "postfiat.asset_orchard.rseed.psi.v1",
    rseed || field_enc(rho)
)

rcm = HashToPallasScalar(
    "postfiat.asset_orchard.rseed.rcm.v1",
    rseed || field_enc(rho)
)
```

An action-defined output may replace the default `rho` with the protocol-derived value, including the swap output value defined by R9; all dependent fields and the commitment are then recomputed with that `rho`.

### Plaintext record

The plaintext is compact UTF-8 JSON produced in declaration order, without insignificant whitespace. The top-level field order is:

```text
schema
pool_id
pool_domain
asset_id
value
output_commitment
note
nk
rivk
spend_auth_signing_key
rseed
```

The nested `note` field order is:

```text
diversifier
g_d
pk_d
asset_tag_lo
asset_tag_hi
value
rho
psi
rcm
```

The fixed values are:

```text
schema  = "postfiat-asset-orchard-wallet-note-v1"
pool_id = "asset-orchard-v1"
```

`pool_domain`, `output_commitment`, `rho`, and `psi` use canonical field encodings; `g_d` and `pk_d` use canonical compressed nonidentity Pallas-point encodings; `diversifier`, `rivk`, `spend_auth_signing_key`, `rseed`, and `rcm` use their canonical lowercase-hex serde forms; and `asset_tag_lo` and `asset_tag_hi` use the wallet’s fixed lowercase hexadecimal `u128` serializer. `value` is a JSON unsigned integer. Secret wrapper types serialize their contained value and do not add another record layer.

### Encryption and wire envelope

Generate a fresh nonzero Pallas scalar `esk`, then compute:

```text
epk    = [esk]g_d
shared = [esk]pk_d
```

Encode `epk`, `pk_d`, and `shared` as their canonical 32-byte compressed Pallas encodings. Let `output_commitment_text` be the canonical lowercase hexadecimal commitment string used by the wallet record. The exact context encoding is:

```text
hash_context =
    u32_le(byte_length(UTF8(chain_id))) ||
    UTF8(chain_id) ||
    raw_genesis32 ||
    u32_le(protocol_version) ||
    u32_le(byte_length(UTF8(output_commitment_text))) ||
    UTF8(output_commitment_text) ||
    epk_bytes
```

Derive the 32-byte key as:

```text
key = SHA3-256(
    ASCII("postfiat.asset_orchard.note_encryption.kdf.v1") ||
    hash_context ||
    pk_d_bytes ||
    shared_bytes
)
```

The associated data is:

```text
aad =
    ASCII("postfiat.asset_orchard.note_encryption.aad.v1") ||
    hash_context
```

Choose a fresh 12-byte nonce and encrypt the compact JSON plaintext with ChaCha20-Poly1305 using `key`, `nonce`, and `aad`. The encoded output is exactly:

```text
ASCII("PFAOENC1") ||        # 8 bytes
epk_bytes ||                # 32 bytes
nonce ||                    # 12 bytes
ciphertext_and_tag          # plaintext length plus 16-byte tag
```

A reference-wallet decoder MUST authenticate before parsing, validate the decoded note against the local pool domain, require its commitment to equal the expected chain commitment, rebuild the note from the scanning seed and decoded `rho`, and accept it only if the complete rebuilt wallet record matches.

In the checked encryption fixture the SHA3-256 digest of the entire envelope is `1df41ba0f38a66decb84814ec9c29f3088976b6a2f4b258693bf2c2df4d5c4d7`. The test also decrypts the envelope and matches its output commitment. [Encoding and round-trip fixture](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_note_encryption.rs#L395)
