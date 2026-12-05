# Orchard private payments v1.1 · Wire reference

The [payment rules](orchard-private-payments-v1.md) define which actions a node accepts. This companion defines their byte encodings and the reference wallet format at [the same source revision](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210). The example inputs are public interoperability fixtures.

## Common encodings

Unless stated otherwise:

- integers use fixed-width little-endian encoding;
- field elements and compressed nonidentity Pallas points use 32 bytes;
- `L(x)` means `u32_le(byte_length(x)) || x`;
- JSON hex fields are decoded only where the preimage calls for bytes; accounting references remain length-prefixed text;
- a ciphertext is an opaque encoded byte string to consensus and is limited to 4,096 bytes;
- a proof is limited to 1 MiB.

### Asset tag

R1 computes:

```text
SHA3-384(
    ASCII("postfiat.asset_orchard.asset_tag.v1") ||
    u32_le(len(asset_id_bytes)) ||
    asset_id_bytes
)
```

Bytes 0–15 and 16–31 are interpreted as little-endian 128-bit limbs. The pair must not be zero.

Complete example for asset ID `a651`:

```text
asset bytes:       61 36 35 31
length prefix:     04 00 00 00
SHA3-384 digest:   2a1b2c06b83e0e5de291d9e2ebc1189f
                   a3891a7c89864eb455ea4891a9523986
                   aa29c106d90668f25c20679c0afc6e14
tag.lo numeric:    9f18c1ebe2d991e25d0e3eb8062c1b2a
tag.hi numeric:    863952a99148ea55b44e86897c1a89a3
```

### Pool domain

The 32-byte genesis adapter is:

```text
SHA3-256(
    ASCII("postfiat.asset_orchard.chain_genesis_32.v1") ||
    u32_le(48) ||
    raw_genesis_hash_48
)
```

The pool-domain input is:

```text
L(chain_id) ||
genesis32 ||
u32_le(protocol_version) ||
L(pool_id) ||
u16_le(note_version)
```

Call this input `msg`. Set `dst` to the ASCII bytes of `postfiat.asset_orchard.pool_domain.v1`. Starting at counter 0, compute SHA3-512 over the raw ASCII domain `postfiat.hash_to_pallas_base.v1`, then `L(dst) || L(msg) || u32_le(counter)`. Read the first 32 digest bytes as a little-endian integer. Return the first candidate below the Pallas base modulus `40000000000000000000000000000000224698fc094cf91b992d30ed00000001`. See `asset_orchard.rs:4143,4187`.

For chain `postfiat-local`, 48 zero genesis bytes, pool `asset-orchard-v1` and both versions set to 1, the expected bytes are:

```text
genesis32   eed43546cd054af866d57e471c65f9710595f80869d17a346d6d03d0b0489d29
pool domain bbdc6b5c57a0c2c71d2d9fe6ea448cf01f561847e909ebb5d2f1a49eb7d4cf34
counter     1
```

### Poseidon convention

Use P128Pow5T3 over the Pallas base field, width 3 and rate 2, starting from zero. Absorb:

1. the field encoding of the hash name;
2. the field count;
3. the fields in order.

Pad an odd final rate block with one zero. The name constant is:

```text
HashToPallasBase("postfiat.asset_orchard.const.v1", name)
```

R4 uses `asset_orchard_note_version_1`. R11 uses `postfiat.asset_orchard.h_action.v1` and takes both rate outputs.

## Binding hashes and key derivation

### Shared primitives and literals

Use the length prefix, field encoding and SHA3-512 counter defined under “Pool domain”. Use FIPS SHA-3 for all SHA3 hashes.

`const_field(name) = HashToPallasBase("postfiat.asset_orchard.const.v1", ASCII(name))`.
`text_to_field(label,text) = HashToPallasBase(label, UTF8(text))`.
`bytes_to_field(label,bytes) = HashToPallasBase(label, bytes)`.

`Poseidon2` returns both fields under the Poseidon convention above.

Exact identifiers are:

| Kind | Literal |
| --- | --- |
| Pool | `asset-orchard-v1` |
| Proof system | `postfiat.privacy.asset-orchard-halo2.v1` |
| Swap schema | `postfiat-asset-orchard-swap-action-v2` |
| Disclosed-egress schema | `postfiat-asset-orchard-disclosed-egress-v1` |
| Private-egress schema | `postfiat-asset-orchard-private-egress-action-v1` |
| Primary issue schema | `postfiat-asset-orchard-private-primary-issue-action-v1` |
| Primary redemption schema | `postfiat-asset-orchard-private-primary-redeem-action-v1` |
| Swap circuit IDs | `asset_orchard.swap.pricing_bound.v3`, `.v4`, `.v5` |
| Private-egress and primary circuit IDs | `asset_orchard.private_egress.v1`, `.v2`, `.v3` |

The frozen proof-binding IDs are swap `.v3` and private-egress `.v1`, independently of the generation-specific recorded circuit ID signed by the action.

### Ciphertext and pricing commitments

For output index `i ∈ {0,1}`:

```text
digest = SHA3-384(
  ASCII("postfiat.asset_orchard.encrypted_output_hash.v1") ||
  u8(i) || L(raw_ciphertext)
)
```

The three fields are the little-endian `u128` values of `digest[0..16]`, `digest[16..32]`, and `digest[32..48]`.

The pricing-claim digest is:

```text
SHA3-384(
  ASCII("postfiat.asset_orchard.pricing_claim.v1") ||
  u64_le(nav_epoch) ||
  raw_48_bytes(reserve_packet_hash) ||
  u64_le(ratio_numerator) ||
  u64_le(ratio_denominator) ||
  L(UTF8(mode)) ||
  u16_le(band_bps) ||
  u128_le(base_asset_tag_lo) ||
  u128_le(base_asset_tag_hi) ||
  u128_le(quote_asset_tag_lo) ||
  u128_le(quote_asset_tag_hi)
)
```

Its three fields are consecutive little-endian 128-bit digest limbs. Epoch and ratio terms are nonzero; `mode` is `at_nav`, `at_nav_with_band`, or `negotiated`; `band_bps ≤ 10000`.

### Swap and private-egress action bindings

The swap action sequence is, in order:

```text
const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
const_field("circuit:asset_orchard.swap.pricing_bound.v3")
const_field("schema:postfiat-asset-orchard-swap-action-v2")
const_field("pool:asset-orchard-v1")
const_field("note_version:1")
swap_instance[0] ... swap_instance[25]
const_field("pricing_claim_version:1")
```

Apply `Poseidon2("postfiat.asset_orchard.h_action.v1", sequence)`. The two outputs occupy swap rows 26–27. The 64-byte swap-binding hash is `field_enc(output[0]) || field_enc(output[1])`.

The private-egress action-context sequence is:

```text
const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
const_field("circuit:asset_orchard.private_egress.v1")
const_field("schema:postfiat-asset-orchard-private-egress-action-v1")
const_field("pool:asset-orchard-v1")
const_field("note_version:1")
one_note_instance[0] ... one_note_instance[10]
```

Apply `Poseidon2("postfiat.asset_orchard.private_egress.h_action.v1", sequence)`. Its outputs are one-note rows 11–12; their concatenated field encodings form the 64-byte private-egress action-binding hash.

The private-egress exit-binding sequence is:

```text
const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
const_field("circuit:" || supported_recorded_circuit_id)
const_field("schema:postfiat-asset-orchard-private-egress-action-v1")
const_field("pool:" || pool_id)
const_field("note_version:1")
text_to_field("private_egress.chain_id", chain_id)
bytes_to_field("private_egress.genesis_hash", genesis32)
Base(protocol_version)
pool_domain
text_to_field("private_egress.to", recipient)
text_to_field("private_egress.asset_id", asset_id)
Base(amount)
Base(fee)
text_to_field("private_egress.policy_id", policy_id)
text_to_field("private_egress.disclosure_hash", disclosure_hash)
```

Apply `Poseidon2("postfiat.asset_orchard.private_egress.exit_binding.v1", sequence)`. Concatenate its two field encodings to obtain the 64-byte exit-binding hash used in rows 9–10 and the private-withdrawal signature.

### Private-primary output action and binding

`output_validity_action` is compact `serde_json::to_vec` output with this exact field order:

```text
version
schema
pool_id
proof_system_id
circuit_id
pool_domain
anchor
nullifier
randomized_verification_key
asset_tag_lo
asset_tag_hi
amount
fee
exit_binding_hash
proof
spend_authorization_signature
```

Consensus serializes the parsed action in declaration order without whitespace for this hash. The outer transport JSON may have different formatting. Each value uses its declared Rust serde representation; `asset_tag_lo` and `asset_tag_hi` use the hexadecimal `u128` serializer. The resulting complete JSON byte string, not a parsed or normalized object, is bound below and included length-prefixed in the signature preimage.

Both issue and redemption use the field labels `private_primary_issue.*` below. Redemption changes the outer schema and the binding and signature domains. It retains the wire field names, including `mint_amount_atoms` for the NAVCoin quantity and `settlement_value_atoms` for the settlement quantity. In the binding, IDs explicitly marked raw are hex-decoded. In the signature, `L(reservation_id)`, `L(subscription_nonce)`, `L(policy_hash)` and `L(pricing_reserve_packet_hash)` all frame the literal hex text. The primary binding contains these fields in order:

```text
1  const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
2  const_field("circuit:" || recorded_circuit_id)
3  const_field("schema:" || primary_schema)
4  const_field("pool:" || pool_id)
5  const_field("note_version:1")
6  text_to_field("private_primary_issue.chain_id", chain_id)
7  bytes_to_field("private_primary_issue.genesis_hash", genesis32)
8  Base(protocol_version)
9  pool_domain
10 text_to_field("private_primary_issue.route_id", route_id)
11 text_to_field("private_primary_issue.settlement_asset_id", settlement_asset_id)
12 text_to_field("private_primary_issue.native_nav_asset_id", native_nav_asset_id)
13 text_to_field("private_primary_issue.subscriber", subscriber)
14 text_to_field("private_primary_issue.ethereum_recipient", ethereum_recipient)
15 bytes_to_field("private_primary_issue.reservation_id", raw_48_bytes(reservation_id))
16 bytes_to_field("private_primary_issue.subscription_nonce", raw_32_bytes(subscription_nonce))
17 Base(route_epoch)
18 Base(policy_epoch)
19 bytes_to_field("private_primary_issue.policy_hash", raw_48_bytes(policy_hash))
20 Base(pricing_nav_epoch)
21 bytes_to_field("private_primary_issue.pricing_reserve_packet_hash",
                  raw_48_bytes(pricing_reserve_packet_hash))
22 Base(mint_amount_atoms)
23 Base(settlement_value_atoms)
24 Base(expires_at_height)
25 output_commitment
26 encrypted_output_hash[0]
27 encrypted_output_hash[1]
28 encrypted_output_hash[2]
29 Base(settlement_asset_tag_lo)
30 Base(settlement_asset_tag_hi)
31 Base(native_nav_asset_tag_lo)
32 Base(native_nav_asset_tag_hi)
33 bytes_to_field("private_primary_issue.output_validity_action",
                  compact_output_validity_action_json)
```

Compute the three ciphertext limbs at output index 0. Use `Poseidon2("postfiat.asset_orchard.private_primary_issue.binding.v1", fields)` for issue and `Poseidon2("postfiat.asset_orchard.private_primary_redeem.binding.v1", fields)` for redemption. The 64-byte expected binding is the two output field encodings in order.

### Disclosed-withdrawal authorization

The disclosed signature preimage is:

```text
ASCII("postfiat.asset_orchard.disclosed_egress.sighash.v1") ||
u16_le(1) ||
L("postfiat-asset-orchard-disclosed-egress-v1") ||
L(chain_id) || genesis32 || u32_le(protocol_version) ||
L(pool_id) || pool_domain ||
L(recipient) || L(asset_id) || u64_le(amount) ||
output_commitment || nullifier ||
compressed_ak || scalar_enc(alpha) || compressed_rk
```

Hash once with SHA3-256 and verify under `rk`.

### CommitIvk and accounting commitments

For nonidentity `ak`, let `ak_x` be its affine x-coordinate. Orchard `CommitIvk` is Sinsemilla `CommitDomain("z.cash:Orchard-CommitIvk").short_commit` over the first 255 little-endian bits of `ak_x`, followed by the first 255 little-endian bits of `nk`, with blinding scalar `rivk`. The result is `ivk`, and:

```text
pk_d = [ivk]g_d
```

For accounting tag `tag`, amount `v > 0`, and scalar blinding `r`:

```text
G_tag = PallasHashToCurve(
  "postfiat.asset_orchard.swap_accounting.value_commitment_g.v1",
  u128_le(tag.lo) || u128_le(tag.hi)
)
H = PallasHashToCurve(
  "postfiat.asset_orchard.swap_accounting.value_commitment_h.v1",
  ASCII("H")
)
ValueCommitment = [v]G_tag + [r]H
```


### Public interoperability example

These are encoding inputs. They do not describe a payment. Use the Orchard SpendAuth generator for all public points, pool domain 1, anchor 2, nullifiers 3 and 4, output commitments 5 and 6, and the single-byte ciphertexts ASCII A and B. Use the tag limbs (1, 2) and (3, 4), a unit price, epoch 1, a zero 48-byte reserve packet, mode `at_nav`, band 0 and fee 0. Amount and blinding for the value commitment are both 1. For CommitIvk use `ak = SpendAuthG`, `nk = rivk = 1`.

For the one-note example, use the first key, tag and nullifier with amount 1. For its exit binding, use chain `postfiat-local`, an all-zero 32-byte genesis adapter, protocol version 1, the v1 pool ID and v3 egress ID, recipient `alice`, asset `a651`, policy `default` and a disclosure hash of 96 ASCII zeros. The tag and asset ID are independent inputs to these individual functions. Compare the following lowercase hex bytes. Each long binding line is two consecutive field encodings.

```text
Pricing SHA3-384  ee55fbf5ad0c872f6dd49aba1e31d79b8a94c61d168a5843a94d324d828a10094a02fbebdbdf06ec60f2e144e47118dd
Swap binding      612a4fb5222f79ba8750e126325827e260e02229c4479409c915192071fc1d2ba23f128cd99c5af170de1c4e72c85a62608fb1a67ac80ea5dbc4cfabc6b4502f
Exit binding      bc6115dc743109a38d067e5dc7e28e3af01574c4d3ff78f3ca8219a0eab21f044fed4ed56213e88f1798a9f0b1237674bf7eae8536b5fa328587dd4b3cf24e33
One-note context  231c8d801fcebd1521ac969562809e8851f049a373982da41a5b770cb779b21ffe5b19caa87c6b99c2334219bbeb83fcb411398d83e36b80854a647196813626
Value commitment  1765db33559daf1dc818539992e572e729a214856bf2478cadb5c059435c7386
CommitIvk         9e2eae8b486e60a89e10fb4af2dc72be8c277c533afd93da8c66858ae0e57710
```

## Public proof instances

Both production circuits use Halo2 with `k = 15`.

### Swap instance: 28 rows

| Rows | Bound fields |
| --- | --- |
| 0–1 | Pool domain; anchor |
| 2–7 | Two nullifiers; then x and y for each randomized verification key |
| 8–15 | Two output commitments; then three 128-bit ciphertext-hash limbs for each output |
| 16–22 | Zero fee; two limbs for each public asset tag; price numerator; price denominator |
| 23–25 | Three pricing-claim-hash limbs |
| 26–27 | Two action-hash elements |

The R11 action hash absorbs exactly 32 fields: five proof-context constants, rows 0–25, and the pricing-claim version constant. The host and circuit must construct the same sequence. See `asset_orchard.rs:2774,4021`.

### One-note instance: 13 rows

| Row | Bound field |
| --- | --- |
| 0 | Pool domain |
| 1 | Anchor |
| 2 | Nullifier |
| 3 | Randomized verification key x-coordinate |
| 4 | Randomized verification key y-coordinate |
| 5 | Public asset-tag low limb |
| 6 | Public asset-tag high limb |
| 7 | Public amount |
| 8 | Fee |
| 9 | Exit-binding hash element 0 |
| 10 | Exit-binding hash element 1 |
| 11 | Action-context element 0 |
| 12 | Action-context element 1 |

Current implementation: `asset_orchard.rs:2679`.

The proof-context label remains stable where the public row shape is unchanged. Swap v5 retains `circuit:asset_orchard.swap.pricing_bound.v3`. Private-withdrawal v3 retains `circuit:asset_orchard.private_egress.v1`. The signed recorded circuit ID remains generation-specific.

## Signature preimages

### Swap spend signature

Hash the following concatenation once with SHA3-256:

1. Raw ASCII `postfiat.asset_orchard.swap.sighash.v1`, `u16_le(1)`, `L(chain_id)`, `genesis32`, `u32_le(protocol_version)`.
2. `L(pool_id)`, `L(proof_system_id)`, `L(recorded_circuit_id)`, `L(action_schema)`.
3. Pool domain, anchor, both nullifiers, both compressed randomized keys, both output commitments.
4. `L(first_raw_ciphertext)`, `L(second_raw_ciphertext)`.
5. Two input accounting records, then two output accounting records. Each record is `L(output_commitment_hex_text) || L(value_commitment_hex_text)`.
6. Raw 64-byte swap-binding hash and `u64_le(fee)`. The fee must be zero.

Current implementation: `asset_orchard.rs:3273`.

### Private-withdrawal spend signature

Hash the following concatenation once with SHA3-256:

1. Raw ASCII `postfiat.asset_orchard.private_egress.sighash.v1`.
2. `u16_le(1)`.
3. `L(ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA_V1)`.
4. `L(chain_id)`, `genesis32`, `u32_le(protocol_version)`.
5. `L(pool_id)`, `L(ASSET_ORCHARD_PROOF_SYSTEM_ID_V1)`, `L(supported recorded circuit ID)`.
6. Pool domain, anchor.
7. `L(recipient)`, `L(asset_id)`, `u64_le(amount)`, `u64_le(fee)`.
8. `L(policy_id)`, `L(disclosure_hash)`.
9. Nullifier and compressed randomized verification key.
10. `u128_le(asset_tag_lo)`, `u128_le(asset_tag_hi)`.
11. Raw exit-binding hash.

Verify under the public randomized verification key. See `asset_orchard.rs:3366`.

### Private-primary spend signature

Use the ASCII domain `postfiat.asset_orchard.private_primary_redeem.sighash.v1` for redemption or `postfiat.asset_orchard.private_primary_issue.sighash.v1` for issue. Hash this concatenation once with SHA3-256:

1. Selected domain and `u16_le(1)`.
2. `L(action_schema)`, `L(chain_id)`, `genesis32`, `u32_le(protocol_version)`.
3. `L(pool_id)`, `L(proof_system_id)`, `L(recorded_circuit_id)`.
4. Pool domain, anchor, nullifier and compressed randomized verification key.
5. `L(route_id)`, `L(settlement_asset_id)`, `L(native_nav_asset_id)`.
6. `L(subscriber)`, `L(ethereum_recipient)`, `L(reservation_id)`, `L(subscription_nonce)`.
7. `u64_le(route_epoch)`, `u64_le(policy_epoch)`, `L(policy_hash)`.
8. `u64_le(pricing_nav_epoch)`, `L(pricing_reserve_packet_hash)`.
9. `u64_le(mint_amount_atoms)`, `u64_le(settlement_value_atoms)`, `u64_le(expires_at_height)`.
10. Output commitment.
11. `L(encrypted_output)`, `L(output_validity_action)`.
12. Settlement asset-tag low and high limbs, then native NAV asset-tag low and high limbs, each as little-endian 128-bit integers.
13. Raw expected binding.

The encrypted output contributes decoded bytes. The output-validity action contributes its compact Rust `serde_json::to_vec` serialization, including the defined field order. See `asset_orchard.rs:3425`.

## Reference wallet note format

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
