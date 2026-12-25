# Post Fiat Message Protocol v1 Specification (Contract C1)

Source baseline · `db159c4e1`

Frozen v1 wire contract · Testnet-1

Scope: `pf.msg.v1` signed artifacts and `pf.ptr` v5 payment memos

**SPEC ONLY / NOT YET LIVE** for the complete interoperable security profile.
`db159c4e1` contains v1 codecs, signing helpers and vectors. The contract below
describes stored artifacts. It does not establish a live secure chat service,
a prekey directory or group membership consensus.

## 1. What an anchor proves

An auditor with a payment record and the referenced block can check three separate claims.
The payment signer authorized the memo. The CID identifies the exact block. The envelope
signer authenticated the header, encryption header and body. Only after binding the
signing key to the claimed account and comparing it with the anchor can a reader attribute
the artifact to the payer. A valid signature alone says nothing about payment finality.

`pf.message.v1` and `pf.msg.v1` name the same `postfiat.message.v1.Envelope`.
A publisher can prepare a task notice, protocol update, bilateral record or private
`pf.reward.v1` receipt without a live recipient or a shared conversation history.
A verified signature provides transferable evidence of key use (cryptographic non-repudiation). It does not prove that the other
party read, agreed to or countersigned the record.

**Do not use static-key envelopes for disappearing or forward-secret chat.**
Anyone can keep a copy of an IPFS block. Later disclosure of a recipient's wallet-derived
key can expose every retained artifact wrapped to that key, including SEALED artifacts.

The tables specify valid wire values. **MUST** and **MUST NOT** describe the contract.
Sections 2–7 distinguish checks performed by the named functions from checks left to callers.
Section 8 lists open hardening work. All repository line references use the baseline above.
The dependency references in §4.4 identify the exact package selected by its lockfile.

Sources — `proto/postfiat/message/v1/message.proto:1-21`, `proto/postfiat/message/v1/message.proto:337-358`, `proto/postfiat/message/v1/message.proto:394-405`,
`wallet-proxy/message-protocol.js:1621-1648`, `wallet-proxy/message-protocol.js:1668-1716`.

## 2. Protobuf schema and canonical bytes

### 2.1 Encoding

Use proto3. The tables give field numbers in decimal. `u32` and `u64` mean `uint32`
and `uint64`, `str` means UTF-8 `string`, and `[]` marks a repeated field.
Lengths count bytes. The wire key is the minimal varint of `(field_number << 3) | wire_type`.

| Wire type | Encoding | Sources |
|---|---|---|
| 0 | Minimal unsigned base-128 varint for integers, booleans and enums. Omit zero and false. | `wallet-proxy/message-protocol.js:185-236`, `python/postfiat_rpc/message_protocol.py:219-258` |
| 2 | Minimal varint byte length followed by bytes, UTF-8 or an encoded submessage. Omit empty byte strings and strings. | `wallet-proxy/message-protocol.js:245-278`, `python/postfiat_rpc/message_protocol.py:261-270` |

Emit known fields in ascending order, keeping repeated elements together and in order.
Sort string maps by UTF-8 key bytes (NFT extensions in `proto/postfiat/nft/v1/metadata.proto:152`,
`crates/wallet_wasm/src/nft_signing.rs:105-115`). Use the sorted wrap order in §4.5. Do not emit unknown fields or duplicate singular fields.
The field readers reject field zero, truncation and non-minimal varints. Order checking is
optional and tests for decreasing numbers. It does not establish uniqueness. Strict pointer
decoding additionally compares the re-encoded pointer with the input.
See `wallet-proxy/message-protocol.js:280-320`, `wallet-proxy/message-protocol.js:709-761`, `python/postfiat_rpc/message_protocol.py:273-308`, `python/postfiat_rpc/message_protocol.py:681-758`.

### 2.2 Signed envelope

| Message | Numbered fields | Source |
|---|---|---|
| `Envelope` | 1 `version u32` = 1, 2 `header_bytes bytes`, 3 `encryption_header_bytes bytes`, 4 `body_bytes bytes` | `proto/postfiat/message/v1/message.proto:337-351` |
| | 5 `signature_algorithm SignatureAlgorithm`, 6 `sender_pubkey bytes`, 7 `signature bytes` | `proto/postfiat/message/v1/message.proto:352-358` |
| `MessageHeader` | 1 `protocol_version u32` = 1, 2 `chain_id str`, 3 `schema_name str`, 4 `schema_id u32` | `proto/postfiat/message/v1/message.proto:310-318` |
| | 5 `kind ContentKind`, 6 `visibility Visibility`, 7 `body_encoding BodyEncoding`, 8 `cipher_suite CipherSuite` | `proto/postfiat/message/v1/message.proto:319-322` |
| | 9 `sender_account str`, 10 `created_at_unix_ms u64`, 11 `task_id str`, 12 `thread_id str`, 13 `context_id str` | `proto/postfiat/message/v1/message.proto:323-328` |
| | 14 `reply_to_cid IpfsCidRef`, 15 `payment_ref FastPayPaymentRef`, 16 `x402_receipt X402PaymentResponse`, 17 `sender_key_epoch u64` | `proto/postfiat/message/v1/message.proto:329-335` |
| `XWingEncryptionHeader` | 1 `cipher_suite CipherSuite`, 2 `aead_nonce bytes`, 3 `aad_context bytes`, 4 `chunk_index u32` | `proto/postfiat/message/v1/message.proto:194-204` |
| | 5 `kdf_info str`, 6 `recipients RecipientWrap[]`, 7 `cek_commitment bytes` | `proto/postfiat/message/v1/message.proto:205-212` |
| `RecipientWrap` | 1 `recipient_key_id bytes`, 2 `recipient_account str`, 3 `xwing_ciphertext bytes`, 4 `wrap_nonce bytes`, 5 `wrapped_cek bytes` | `proto/postfiat/message/v1/message.proto:177-192` |
| `MessageKeyBinding` | 1 `chain_id str`, 2 `account str`, 3 `xwing_public_key bytes`, 4 `key_id bytes`, 5 `created_at_unix_ms u64`, 6 `key_epoch u32` | `proto/postfiat/message/v1/message.proto:214-225` |
| | 7 `signature_algorithm SignatureAlgorithm`, 8 `account_pubkey bytes`, 9 `signature bytes`, 10 `sender_key_epoch u64` | `proto/postfiat/message/v1/message.proto:226-234` |

**Zero re-serialization.** Retain the received block and the exact contents of fields 2–4.
Verify the CID over the whole block and the signature over §4.1 before interpreting nested
messages. Never rebuild signed fields from decoded objects for either check. An omitted
encryption header still contributes a four-byte zero length to the signing input.
See `proto/postfiat/message/v1/message.proto:337-350`, `wallet-proxy/message-protocol.js:1668-1696`, `python/postfiat_rpc/message_protocol.py:2175-2194`.

### 2.3 Registry and payloads

Enum values below omit the common uppercase prefix. Zero is `UNSPECIFIED`.
For `ContentKind`, values 1–11 are TASK, TASK_UPDATE, TASK_SUBMISSION, CHAT, CONTEXT,
REWARD, POLICY, IDENTITY, ASSET, DOCUMENT and SYSTEM in that order. GOVERNANCE = 12,
NFT = 13, X402 = 14 and TEST = 99. See `proto/postfiat/message/v1/message.proto:19-38`.

| Registry ID | Body or use | Source |
|---|---|---|
| 1 | Custom. Identify the schema by name, e.g. `org.example.custom.packet.v1`. | `proto/postfiat/message/v1/message.proto:149-162`, `scripts/test-message-protocol-vectors.py:874-886` |
| 100 | `pf.message.text.v1` · `TextMessage` has 1 `text str`, 2 `format str`, 3 `attachments IpfsCidRef[]`. | `proto/postfiat/message/v1/message.proto:386-392`, `scripts/test-message-protocol-vectors.py:830-867` |
| 101–105 | `pf.governance.*.v1` in packet, snapshot, transcript, minutes, ruling order. | `wallet-proxy/message-protocol.js:59-63`, `proto/postfiat/governance/v1/packet.proto:3-13` |
| 201 | `pf.reward.v1` · `RewardNotice` has 1 `reward_id str`, 2 `task_id str`, 3 `recipient_account str`, 4 `amount_atoms u64`, 5 `asset_id str`, 6 `summary str`, 7 `payment_ref FastPayPaymentRef`. | `python/postfiat_rpc/message_protocol.py:116`, `proto/postfiat/message/v1/message.proto:394-405` |
| 400, 401, 403 | `pf.nft.metadata.v1`, `pf.nft.claim.v1`, `pf.nft.provenance.v1` respectively. | `python/postfiat_rpc/message_protocol.py:117-120`, `proto/postfiat/nft/v1/metadata.proto:3-8` |
| 402 | x402 request hash in an INLINE pointer. | `wallet-proxy/message-protocol.js:67`, `scripts/test-message-protocol-vectors.py:888-897` |

`BodyEncoding` selects PROTOBUF = 1, CANONICAL_JSON = 2 (RFC 8785), RAW_UTF8 = 3
or RAW_BYTES = 4 before encryption. The JS helper sorts keys and uses `JSON.stringify`.
Python uses compact `json.dumps(sort_keys=True, ensure_ascii=False)`. Do not assume
byte equality for arbitrary numbers or Unicode keys. Sign the final UTF-8 bytes.
See `proto/postfiat/message/v1/message.proto:95-106`, `wallet-proxy/message-protocol.js:446-461`, `python/postfiat_rpc/message_protocol.py:380-382`.

### 2.4 Visibility and reader policy

A reader MUST reject omitted, zero and unknown visibility. Never infer it from a memo,
a nonempty encryption header or a successful decryption. Compare the pointer bit to the
signed header using this mapping. The bit values differ from the enum numbers.

| `MessageHeader.visibility` | `Pointer.flags` visibility bit | Required `CipherSuite` | Body and recipient rules |
|---|---|---|---|
| `VISIBILITY_PUBLIC` = 1 | PUBLIC `0x02` | `CIPHER_SUITE_NONE` = 1 | Plaintext, empty encryption header, no wraps |
| `VISIBILITY_PRIVATE` = 2 | PRIVATE `0x01` | `CIPHER_SUITE_XWING_XCHACHA20_POLY1305` = 2 | Ciphertext and tag, static recipient key ID, optional account |
| `VISIBILITY_SEALED` = 3 | SEALED `0x20` | Same suite 2 | Ciphertext and tag, omit recipient account, blinded tag by default |

`CIPHER_SUITE_LEGACY_X25519_XCHACHA20_POLY1305` = 3 is reserved for historical
reads. New encrypted envelopes MUST use 2 in both headers. Neither sealer writes 3, and
the JS and Python readers refuse it in either header.
See `proto/postfiat/message/v1/message.proto:51-84`, `proto/postfiat/message/v1/message.proto:177-198`, `wallet-proxy/message-protocol.js:1602-1613`, `python/postfiat_rpc/message_protocol.py:2128-2138`.

* **JS and Python** refuse zero and unknown visibility before either body path. JS allows
  only 1, 2 and 3, after the signature and sender checks (#460, `85b6e7d11`). Python refuses
  unknown visibility and suite integers while decoding the signed header (`Visibility(val)`
  and `CipherSuite(val)`, a plain `ValueError`) and
  zero after the sender check. Signed regression cases cover zero and 7 in both.
  See `wallet-proxy/message-protocol.js:1777-1784`, `wallet-proxy/test_message_protocol.js:645-667`,
  `python/postfiat_rpc/message_protocol.py:2295-2298`, `python/tests/test_message_protocol.py:801`.
* Both openers then require the suite in the table above, in the signed header and in the
  encryption header. The sealers have never written another pairing. Both SDK tests read the
  same signed messages from `docs/fixtures/message-protocol/reader-labels-v1.json`.
  See `wallet-proxy/message-protocol.js:1785-1813`, `wallet-proxy/test_message_protocol.js:776`,
  `python/postfiat_rpc/message_protocol.py:2299-2325`.
* Both openers check encryption-header presence and reject a nonempty SEALED account.
  Neither takes a pointer to compare. Callers MUST compare the pointer bit to the header
  and validate the body encoding before accepting data.

The JS and Python codecs reject unknown fields in `Pointer`, `Envelope` and `MessageKeyBinding`.
Standalone x402 headers also reject unknown fields. A signed nested receipt allows them
(`wallet-proxy/test_message_protocol.js:703-709`, `python/postfiat_rpc/message_protocol.py:1374-1375`,
`python/postfiat_rpc/message_protocol.py:1497-1499`). JS header and wrap readers skip unrecognized fields. Preserve the originals
for forwarding. Decoded objects need not retain extensions. Assign new numbers for new
meanings and use a new version for incompatible semantics.
See `wallet-proxy/message-protocol.js:746-761`, `wallet-proxy/message-protocol.js:802-818`, `wallet-proxy/message-protocol.js:893-906`, `wallet-proxy/message-protocol.js:1132-1152`,
`wallet-proxy/message-protocol.js:1184-1194`, `python/postfiat_rpc/message_protocol.py:749-758`, `python/postfiat_rpc/message_protocol.py:1032-1040`, `python/postfiat_rpc/message_protocol.py:1574-1585`.

## 3. On-chain `pf.ptr` v5

### 3.1 PaymentMemo and consensus limits

| Field | Exact v5 value | Decoded limit |
|---|---|---|
| `memo_type` | `70662e707472` (ASCII `pf.ptr`) | `MAX_PAYMENT_MEMO_TYPE_BYTES` = 64 |
| `memo_format` | `7635` (ASCII `v5`) | `MAX_PAYMENT_MEMO_FORMAT_BYTES` = 64 |
| `memo_data` | Lowercase hex of one serialized `Pointer` | `MAX_PAYMENT_MEMO_DATA_BYTES` = 256 |

Every field uses even-length lowercase hex. At least one field per memo must be nonempty.
`MAX_PAYMENT_MEMOS` = 4 and `MAX_PAYMENT_MEMO_TOTAL_BYTES` = 512 across all fields
of all memos. A maximum-size pointer costs 6 + 2 + 256 = 264 bytes, so two such pointers
exceed the aggregate budget. The JS and Python memo helpers check one memo at a time.
See `crates/types/src/core_chain.rs:308-312`, `crates/types/src/transactions_validation_helpers.rs:468-490`, `crates/types/src/transactions_mempool_receipts.rs:121-176`,
`wallet-proxy/message-protocol.js:52-54`, `wallet-proxy/message-protocol.js:639-657`, `wallet-proxy/message-protocol.js:1327-1346`, `python/postfiat_rpc/message_protocol.py:583-607`, `python/postfiat_rpc/message_protocol.py:1813-1831`.

| Carrier | Where the memo is committed and checked |
|---|---|
| `payment_v2` | Nonzero amount, memo validation and signing bytes in `crates/types/src/transactions_mempool_receipts.rs:206-263`. |
| `issued_payment_v2` | Count, fields, aggregate and signing bytes in `crates/types/src/transactions_mempool_receipts.rs:478-522`. |
| FastPay `OwnedTransferOrderV3` | The lock preimage includes the ordered memo strings. Owner signing covers that preimage. See `crates/types/src/fastpay_recovery_types.rs:1177-1186`, `crates/types/src/fastpay_recovery_types.rs:2062-2069`, `crates/execution/src/owned_transfer_recovery.rs:22-29`. |
| FastPay admission | Memo copies reach the shared validator via `crates/execution/src/owned_transfer_recovery.rs:372-383`, `crates/execution/src/owned_transfer_recovery.rs:578-607`, `crates/execution/src/owned_transfer.rs:883-904`, `crates/execution/src/owned_transfer.rs:1260-1278`. |

These Rust paths validate the payment container. They do not parse a `Pointer`, fetch
IPFS data or verify an envelope. The application must do all three for CID targets.

### 3.2 Pointer schema

`Pointer` has no version field. The memo format selects v5. Each hex tag below is
the protobuf wire key, with no length or value included. Omit default fields.

| Field | Tag | Type and name | Interpretation |
|---:|---|---|---|
| 1 | `0a` | `bytes cid_bin` | Raw binary CID for targets 1 and 2 |
| 2 | `10` | `PointerTarget target` | 1 CONTENT_BLOB, 2 MANIFEST, 3 INLINE |
| 3 | `18` | `ContentKind kind` | Public classification |
| 4 | `20` | `uint32 schema` | Registry ID |
| 5 | `2a` | `string task_id` | Optional task |
| 6 | `32` | `string thread_id` | Optional thread or session |
| 7 | `3a` | `string context_id` | Optional context |
| 8 | `40` | `uint32 flags` | Visibility and modifiers |
| 9 | `4a` | `bytes inline_payload` | Only for target 3 |
| 10 | `52` | `string schema_name` | Custom schema name when ID = 1 |

Sources — `proto/postfiat/message/v1/message.proto:40-49`, `proto/postfiat/message/v1/message.proto:139-163`, `wallet-proxy/message-protocol.js:709-726`, `python/postfiat_rpc/message_protocol.py:681-701`.
Both SDKs reject an unsupported target, a malformed CID prefix or size, mixed CID and
inline data, empty INLINE data and pointers over 256 bytes. JS keeps numeric kinds.
Python constructs `ContentKind(val)`. See `wallet-proxy/message-protocol.js:689-707`, `wallet-proxy/message-protocol.js:729-761`, `python/postfiat_rpc/message_protocol.py:668-679`, `python/postfiat_rpc/message_protocol.py:704-733`.

Set exactly one visibility bit (`flags & 0x23`). Reject bits outside `0x3f`.
`POINTER_FLAG_EPHEMERAL` = `0x04`, `POINTER_FLAG_TOMBSTONE` = `0x08` and
`POINTER_FLAG_MULTIPART` = `0x10` are modifiers. The generic validators do not enforce
PUBLIC for INLINE or MULTIPART for MANIFEST. Use PUBLIC for inline bytes, which anyone
can read. Both envelope producers add MULTIPART for target 2 and copy the public
classification, schema ID and task, thread and context IDs from the header.
See `proto/postfiat/message/v1/message.proto:51-62`, `proto/postfiat/message/v1/message.proto:370-373`, `wallet-proxy/message-protocol.js:97-114`, `wallet-proxy/message-protocol.js:627-637`, `wallet-proxy/message-protocol.js:1633-1647`,
`python/postfiat_rpc/message_protocol.py:573-580`, `python/postfiat_rpc/message_protocol.py:2134-2148`.

### 3.3 CID and legacy reads

```text
cid_bin       = hex("01551220") || SHA-256(raw_block_bytes)
multibase_cid = "b" || base32lower_without_padding(cid_bin)
```

Here and in §4.4, `hex` decodes pairs of hexadecimal digits to bytes.
The 36 bytes encode CIDv1, raw codec, SHA2-256 and a 32-byte digest.
`IpfsCidRef` carries 1 `cid_bin bytes`, 2 `byte_length u64`, 3 `multibase_cid str`.
Check any supplied display string against the binary ID. A CONTENT_BLOB addresses the
serialized envelope. A MANIFEST pointer addresses the envelope containing the manifest.
The entire encoded envelope is limited to 1,048,576 bytes, including keys and signature.
See `proto/postfiat/message/v1/message.proto:128-137`, `proto/postfiat/message/v1/message.proto:40-49`, `wallet-proxy/message-protocol.js:402-443`, `wallet-proxy/message-protocol.js:1154-1174`, `python/postfiat_rpc/message_protocol.py:385-430`, `python/postfiat_rpc/message_protocol.py:1529-1551`.

For historical `v4` (`7634`), accept legacy uppercase hex. `LegacyPointerV4` has
1 `cid str`, 2 `target u32`, then fields 3–8 as in v5. Do not emit it on this chain.
See `proto/postfiat/message/v1/message.proto:165-175`, `wallet-proxy/message-protocol.js:1348-1359`, `python/postfiat_rpc/message_protocol.py:1834-1845`.

## 4. Authentication and encryption

### 4.1 Raw signing input

`||` concatenates bytes. `Z` is one zero byte. Quoted labels are ASCII, strings are
UTF-8, `U32` and `U64` are unsigned big-endian integers and `LP(x) = U32(len(x)) || x`.
Let `H`, `E` and `B` be the original `header_bytes`, `encryption_header_bytes` and
`body_bytes`. For encrypted messages `B` includes the authentication tag.

```text
signing_preimage = "postfiat-l1-v2/message-envelope/v1" || Z
                || U32(version) || LP(H) || LP(E) || LP(B)
```

Sign this byte sequence directly. The outer algorithm, key and signature are outside
the preimage but inside the CID. Verify with the declared algorithm and check the key's
authority independently. The pointer also sits outside the envelope signature.
See `wallet-proxy/message-protocol.js:38-45`, `wallet-proxy/message-protocol.js:479-494`, `python/postfiat_rpc/message_protocol.py:433-450`, `crates/wallet_wasm/src/nft_signing.rs:228-253`, `wallet-proxy/message-protocol.js:1616-1648`.

| `SignatureAlgorithm` | Public key | Signature | Account and signed epoch |
|---|---:|---:|---|
| `SIGNATURE_ALGORITHM_ML_DSA_65` = 1 | 1,952 B | 3,309 B | `pf<40-hex>`, `sender_key_epoch` zero or omitted |
| `SIGNATURE_ALGORITHM_ML_DSA_87` = 2 | 2,592 B | 4,627 B | Option D `pf<64-hex>`, appointed everyday key, `sender_key_epoch` ≥ 1 |

Sources — `proto/postfiat/message/v1/message.proto:86-93`, `proto/postfiat/message/v1/message.proto:323-334`, `proto/postfiat/message/v1/message.proto:352-357`, `python/postfiat_rpc/message_protocol.py:45-49`.
The generic JS ML-DSA-65 path uses Noble's default empty context. The Option D signer
explicitly uses the empty context. Python delegates signing to the caller. The Rust
public NFT helper uses the envelope domain **also as the ML-DSA context**. Its signature
requires that same context for verification. Select the context by profile before verification.
The default JS path uses a different context from the NFT verifier.
See `wallet-proxy/message-protocol.js:1616-1628`, `wallet-proxy/message-protocol.js:1684-1689`, `crates/wallet_wasm/src/root_account_signing.rs:1057-1066`, `python/postfiat_rpc/message_protocol.py:2120-2129`,
`crates/wallet_wasm/src/nft_signing.rs:726-731`, `crates/wallet_wasm/src/nft_signing.rs:892-895` and §4.4's `ml-dsa.js:650-665`, `utils.js:410-416`.

### 4.2 Bind the signer to the chain

For legacy accounts, derive `"pf" || lowerhex(SHA3-384("postfiat.address.v1" || Z || pk)[0:20])`
from the ML-DSA-65 public key. Both SDKs check the key length here.
See `wallet-proxy/message-protocol.js:47-50`, `wallet-proxy/message-protocol.js:559-566`, `python/postfiat_rpc/message_protocol.py:95-102`.

For Option D, the canonical address is `pf` followed by 64 lowercase hex digits.
The 32-byte address digest prefix comes from the configured chain hash over
`"postfiat.address.v2" || Z || ROOT.algorithm_id() || Z || root_public_key`.
The 64-byte SLH-DSA-SHA2-256s root appoints the everyday signer. Hashing the
ML-DSA-87 key cannot recover this address.
See `crates/wallet_wasm/src/root_account_signing.rs:189-214`, `crates/types/src/root_accounts.rs:10-18`, `crates/types/src/root_accounts/address.rs:6-12`, `crates/types/src/root_accounts/address.rs:23-40`, `crates/types/src/root_accounts/address.rs:44-64`, `crates/types/src/root_accounts/address.rs:83-86`.

An anchored reader MUST match the root account, signed epoch, scheme and exact key
against trusted appointment state for the anchor. For historical records, check
`active_from_height <= height` and, if set, `height < superseded_at_height`.
Without that evidence, leave the account attribution unverified. The feature-gated
execution check uses `root_authority` and `account.public_key_hex` with a transaction
lane context. It does not authenticate IPFS bytes.
See `proto/postfiat/message/v1/message.proto:332-334`, `crates/types/src/root_accounts.rs:80-97`, `crates/execution/src/entrypoints.rs:205-226`.

The WASM signer checks outer version 1, a nonempty header, canonical root address,
positive signing argument and ML-DSA-87 scheme. It inspects fields 9 and 17 without
re-encoding. It rejects a conflicting **nonzero** header epoch but accepts zero
or omission. The returned epoch cannot repair a missing signed field. Self-verification
checks the signature under the supplied key, leaving the appointment check to the reader. See `crates/wallet_wasm/src/root_account_signing.rs:847-898`, `crates/wallet_wasm/src/root_account_signing.rs:1004-1055`, `crates/wallet_wasm/src/root_account_signing.rs:1063-1097`.

### 4.3 Wallet keys and signed registration

```text
sk = HKDF-SHA256(ikm = wallet_master_entropy, salt = UTF8(chain_id),
                 info = "postfiat-l1-v2/message-key/v1", L = 32)
key_id = SHA-256(xwing_public_key)

key_bind_preimage = "postfiat-l1-v2/message-key-bind/v1" || Z
                 || LP(UTF8(chain_id)) || LP(UTF8(account))
                 || xwing_public_key || key_id
                 || U64(created_at_unix_ms) || U32(key_epoch)
                 || (U64(sender_key_epoch) if sender_key_epoch > 0 else empty)
```

The wallet KDF uses no terminator on its info label and no epoch input.
Rust takes exactly 32 entropy bytes and 1–255 chain ID bytes. The Option D root backup
also checks profile 1, chain equality and the derived root address. The JS and Python
seed helpers accept at least 32 entropy bytes and require a nonempty chain ID.
Use the Rust input limits for interoperability. Profile-2 backups created
by signing-root rotation do not reproduce the original message seed.
Generate an independent X-Wing key for the next registration.
See `crates/wallet_wasm/src/unified_kdf.rs:22`, `crates/wallet_wasm/src/unified_kdf.rs:78-92`,
`crates/rpc_sdk/src/root_accounts.rs:121-149`, `wallet-proxy/message-protocol.js:392-400`, `wallet-proxy/message-protocol.js:515-537`,
`python/postfiat_rpc/message_protocol.py:364-377`, `python/postfiat_rpc/message_protocol.py:471-482`.

`MessageKeyBinding` allows a wallet to advertise a KEM key before funding.
`key_epoch` identifies a KEM registration. `sender_key_epoch` identifies the signing
appointment. Supply the expected chain, account and minimum trusted epoch.
The registration lifetime is 90 days (7,776,000,000 ms). Require
`created_at_unix_ms ≤ trusted_now < created_at_unix_ms + lifetime` before
advancing a pin. Use the system clock for new registrations and a trusted
historical instant only for archival verification. A cached raw public key
carries no lifetime. Verify the binding before selecting a key for each send.
Rotate with fresh entropy before expiry. An expired key may still decrypt
historical records (Appendix [1,2]).

After authentication, JS and Python pin the highest epoch, SHA-256 of the
canonical encoded binding (including its signature) and key ID per chain and
account. They reject a higher epoch reusing the last key, reject lower epochs
and accept an equal epoch only if the digest matches. Legacy epoch/digest
pins acquire the key ID on revalidation. A single pin cannot detect reuse
of an older, superseded key.
The default pins last for the life of the process. To preserve them across
restarts, persist and restore a wallet-specific `bindingPins` map in JS or
`binding_pins` dictionary in Python.
See `proto/postfiat/message/v1/message.proto:214-234`, `wallet-proxy/message-protocol.js:1480-1542`, `python/postfiat_rpc/message_protocol.py:1972-2036`.

* WASM Option D requires both epochs positive, a canonical root account, a 1–255 byte
  chain ID and a 1,216-byte key. It signs and self-verifies with ML-DSA-87.
  See `crates/wallet_wasm/src/root_account_signing.rs:807-845`, `crates/wallet_wasm/src/root_account_signing.rs:900-950`, `crates/wallet_wasm/src/root_account_signing.rs:960-973`.
* JS and Python provide independent random seed generation and helpers that require
  exactly the next positive u32 epoch on rotation. Both check the 1,216-byte X-Wing
  key width on creation and verification. JS defaults to epoch 1.
  See `wallet-proxy/message-protocol.js:1380-1394`, `wallet-proxy/message-protocol.js:1491-1503`, `python/postfiat_rpc/message_protocol.py:1914-1920`, `python/postfiat_rpc/message_protocol.py:1997-2004`.
  Neither an epoch number nor a new registration erases an old seed. Repeating the
  wallet KDF on the same inputs reproduces the old key.
  See `wallet-proxy/message-protocol.js:1380-1394`, `wallet-proxy/message-protocol.js:1442-1478`, `python/postfiat_rpc/message_protocol.py:90-92`, `python/postfiat_rpc/message_protocol.py:1943-1968`.
* The wallet identity checker accepts an optional `message_key` of 2,432 lowercase
  hex characters and checks the ML-KEM modulus. It supplies no automatic directory
  lookup to either sealer. See `crates/wallet_wasm/src/identity_signing.rs:33`,
  `crates/wallet_wasm/src/identity_signing.rs:271-285`, `wallet-proxy/message-protocol.js:1574-1585`, `python/postfiat_rpc/message_protocol.py:2076-2084`.

### 4.4 Cryptographic primitives and key lengths

| Value | Wire or local representation | Source |
|---|---|---|
| X-Wing private key | 32 B seed, local only | `crates/wallet_wasm/src/root_account_signing.rs:693-705`, `wallet-proxy/message-protocol.js:526-537` |
| X-Wing public key | 1,216 B = ML-KEM-768 encapsulation key (1,184) followed by X25519 public key (32) | `proto/postfiat/message/v1/message.proto:220-223` |
| X-Wing ciphertext | 1,120 B = ML-KEM-768 ciphertext (1,088) followed by ephemeral X25519 public key (32) | `proto/postfiat/message/v1/message.proto:186-187` |
| Shared secret, AAD digest, recipient tag, KEK | 32 B each, HKDF-SHA256 for KEK | `wallet-proxy/message-protocol.js:546-555`, `python/postfiat_rpc/message_protocol.py:491-506` |
| Content encryption key (CEK), body and wrap nonces | 32 B key, 24 B per XChaCha20-Poly1305 nonce | `wallet-proxy/message-protocol.js:25-32`, `python/postfiat_rpc/message_protocol.py:537-558` |
| Wrapped CEK, encrypted body | 48 B wrapped key, body length = plaintext length + 16 B | `proto/postfiat/message/v1/message.proto:188-191`, `proto/postfiat/message/v1/message.proto:348-351` |
| CEK commitment | 32 B SHA-256 when present | `proto/postfiat/message/v1/message.proto:209-211`, `python/postfiat_rpc/message_protocol.py:72-78` |

**Provider boundary.** `wallet-proxy/message-protocol.js:164-176` selects `ml_kem768_x25519` from
[`@noble/post-quantum` 0.7.1](https://registry.npmjs.org/@noble/post-quantum/-/post-quantum-0.7.1.tgz).
`wallet-proxy/package-lock.json:51-62` pins the package and integrity digest.
The following bare JS filenames refer to that package. They describe the default
JS provider. Custom callbacks must establish their own conformance.

1. Expand `sk` with SHAKE256 to 96 bytes. Use the first 64 bytes for ML-KEM-768
   and the last 32 for X25519. Return the concatenated public keys and the compact seed.
   See `hybrid.js:295-332`, `hybrid.js:343-370`, `hybrid.js:701-713`, `ml-kem.js:326-345`, `ml-kem.js:351-366`.
2. Encapsulation splits the public key in that order and uses fresh randomness for
   each component. Decapsulation splits the ciphertext and regenerates the component
   keys from the seed. Both compute the same combiner below, where `X` denotes the
   X25519 component. See `hybrid.js:177-209`, `hybrid.js:433-448`,
   `hybrid.js:470-516`, `hybrid.js:706-713`.

```text
ss = SHA3-256(ss_M || ss_X || ct_X || pk_X || hex("5c2e2f2f5e5c"))
```

The provider checks seed size and fixed composite input lengths before splitting.
ML-KEM encapsulation checks the encoded public coefficients. See `hybrid.js:270-279`,
`hybrid.js:308-310`, `utils.js:277-305`, `ml-kem.js:329-340`, `ml-kem.js:385-398`.
The openers check all 1,120-byte ciphertexts, 32-byte tags, 24-byte nonces
and 48-byte wrapped keys before decapsulation. Rust, JS and Python validate
the 1,216-byte X-Wing key, including the 1,184-byte ML-KEM-768 prefix.
Decode each little-endian pair of 12-bit coefficients from its first 1,152
bytes and reject either value ≥3329. An expanded component secret has 2,400
bytes. Check the embedded public key at [1152,2336) and its SHA3-256 against
[2336,2368). A 32-byte X-Wing seed is a separate input type. Providers that
own their private keys must validate those internally (Appendix [4,5]).
See `crates/crypto_provider/src/mlkem.rs` and `validate_mlkem768_private` in
`python/postfiat_rpc/message_protocol.py`. See `wallet-proxy/message-protocol.js:802-818`, `python/postfiat_rpc/message_protocol.py:849-873`.

### 4.5 Encrypt once and wrap for each reader

For PRIVATE and SEALED, supply 1–64 recipient keys. Select only authorized readers.
Each gets the same CEK. Use a fresh random CEK and body nonce, and a separate random
nonce per wrap. The SDKs permit caller-supplied CEKs and body nonces. Never reuse a
nonce with the same key. Single-block `i` defaults to zero. Reject empty and NUL-containing
chain IDs for AAD. Both zero separators in the AAD input are significant.

```text
A = SHA-256("postfiat-l1-v2/message-aad/v1" || Z || UTF8(chain_id) || Z
           || SHA-256(H) || U32(i))
B = XChaCha20-Poly1305.Seal(CEK, aead_nonce, plaintext, A)
cek_commitment = SHA-256("postfiat-l1-v2/cek-commit/v1" || Z || CEK || A)

static_id = SHA-256(pk)
(ct, ss) = XWing.Encapsulate(pk)
blinded_id = SHA-256("postfiat-l1-v2/sealed-recipient-tag/v1" || Z || ss || A)
tag = blinded_id if SEALED and blinding enabled else static_id
kdf_info = "postfiat-l1-v2/xwing-wrap/private/v2" if PRIVATE else "postfiat-l1-v2/xwing-wrap/v1"
label = kdf_info || "/" || lowerhex(SHA-256(UTF8(recipient_account))) if PRIVATE else kdf_info
KEK = HKDF-SHA256(ikm = ss, salt = A, info = UTF8(label) || Z || tag, L = 32)
wrapped_cek = XChaCha20-Poly1305.Seal(KEK, wrap_nonce, CEK, A)
```

The PRIVATE label binds the exact account spelling and the wire tag binds
the recipient key. Pin the expected account with `expected_recipient_account`
or `expectedRecipientAccount`. An empty account identifies only a key.
SEALED binds the per-message tag and carries no public account identifier.
Upgrade readers before emitting PRIVATE v2. Reading an old PRIVATE v1 wrap
requires explicit legacy mode as in §4.6. The frozen vectors retain v1 bytes.

Each Seal returns ciphertext followed by its Poly1305 tag. Write `A` as `aad_context`
and `tag` as `recipient_key_id`. Reject duplicate **static** IDs before wrapping.
Sort completed wraps lexicographically by **wire** tag. SEALED strips the account
even if blinding is disabled. Both producers enable blinding and commitment by default.
An encapsulation error propagates out of the loop before signing.
See `wallet-proxy/message-protocol.js:38-45`, `wallet-proxy/message-protocol.js:496-513`, `wallet-proxy/message-protocol.js:597-620`, `wallet-proxy/message-protocol.js:1418-1440`, `wallet-proxy/message-protocol.js:1530-1536`, `wallet-proxy/message-protocol.js:1556-1619`,
`python/postfiat_rpc/message_protocol.py:61-87`, `python/postfiat_rpc/message_protocol.py:453-468`, `python/postfiat_rpc/message_protocol.py:2023-2031`, `python/postfiat_rpc/message_protocol.py:2061-2121`.

### 4.6 Open and authenticate

1. Obtain the memo and payer from trusted settlement data. For a CID target, supply
   the expected CID, chain ID and transaction sender. Keep sender checking enabled.
   Without expected values the openers compute a CID but cannot establish that anchor.
   Check §4.1, the account binding, §2.4 and the pointer's copied metadata.
   See `wallet-proxy/message-protocol.js:1651-1725`, `python/postfiat_rpc/message_protocol.py:2159-2210`.
2. Decode the encryption header, reject more than 64 wraps, recompute `A` from raw `H`
   and the supplied chunk index and require equality. See `wallet-proxy/message-protocol.js:837-862`, `wallet-proxy/message-protocol.js:1740-1758`,
   `python/postfiat_rpc/message_protocol.py:905-938`, `python/postfiat_rpc/message_protocol.py:2223-2236`.
3. First look for a supplied recipient ID. A direct match selects one ciphertext for
   decapsulation. PRIVATE requires a match. Otherwise SEALED trials are allowed only
   if the entire list fits the scan budget (default 16, configurable). A blinded
   17-recipient envelope can therefore be produced but fail default scanning.
   Reject wrong-size tags. Skip failed trial decapsulations and nonmatching blinded tags.
   Fail if no match. See `wallet-proxy/message-protocol.js:18-22`, `wallet-proxy/message-protocol.js:1760-1808`, `python/postfiat_rpc/message_protocol.py:39-43`, `python/postfiat_rpc/message_protocol.py:2245-2278`.
4. Derive the KEK using the selected wire tag and signed `kdf_info` (empty falls back
   to §4.5). Authenticate and unwrap the CEK. PRIVATE and SEALED readers require
   a signed 32-byte commitment by default. Only for legacy records, explicitly set
   `requireCekCommitment: false` or `require_cek_commitment=False` to allow its
   absence. Always verify a present commitment before decrypting the body.
   Release plaintext only after body authentication.
   See `wallet-proxy/message-protocol.js:1781-1790`, `wallet-proxy/message-protocol.js:1842-1853`, `python/postfiat_rpc/message_protocol.py:2262-2269`, `python/postfiat_rpc/message_protocol.py:2312-2322`.

## 5. Multipart and application records

### 5.1 Manifest

| Message | Fields in wire order | Source |
|---|---|---|
| `Manifest` | 1 `version u32`, 2 `total_plaintext_bytes u64`, 3 `chunk_size_bytes u32`, 4 `media_type str`, 5 `inner_schema_name str`, 6 `inner_body_encoding BodyEncoding`, 7 `cipher_suite CipherSuite`, 8 `chunks ManifestChunk[]` | `proto/postfiat/message/v1/message.proto:370-384` |
| `ManifestChunk` | 1 `chunk_index u32`, 2 `cid IpfsCidRef`, 3 `aead_nonce bytes` | `proto/postfiat/message/v1/message.proto:360-368` |

Use a signed manifest for up to 16,777,216 plaintext bytes. Index chunks from zero
without gaps. Splitters cap plaintext per chunk at 1,048,576 bytes for public data or
1,048,560 for encrypted data so the tag fits. For suite 2 pass the CEK and exact header
bytes to the chunk helpers. Each chunk has its own nonce and index-bound AAD. Public
chunks omit the nonce. Verify count, each stored block's CID and length, authentication
where encrypted, and final plaintext length. Validate the suite first, since the helpers
select encryption by equality with 2.
See `wallet-proxy/message-protocol.js:1215-1227`, `wallet-proxy/message-protocol.js:1851-1899`, `wallet-proxy/message-protocol.js:1902-1934`,
`python/postfiat_rpc/message_protocol.py:1639-1651`, `python/postfiat_rpc/message_protocol.py:2321-2342`, `python/postfiat_rpc/message_protocol.py:2379-2406`.

### 5.2 Rewards and settlement

Display **Task reward** only for a PRIVATE `pf.reward.v1` envelope verified against
both the pinned Task Node payout key and the transaction signer. Otherwise withhold
the badge. A public kind or schema hint alone cannot establish the issuer. See `proto/postfiat/message/v1/message.proto:394-405`.

| Record | Numbered fields | Source |
|---|---|---|
| `FastPayPaymentRef` | 1 `lane PaymentLane`, 2 `chain_id str`, 3 `order_hash bytes`, 4 `certificate_digest bytes`, 5 `tx_hash bytes`, 6 `asset_id str`, 7 `payer_account str`, 8 `payee_account str`, 9 `amount_atoms u64`, 10 `fee_atoms u64`, 11 `finalized_height u64` | `proto/postfiat/message/v1/message.proto:236-259` |
| `X402PaymentRequired` | 1 `x402_version u32`, 2 `scheme X402Scheme`, 3 `network str`, 4 `lane PaymentLane`, 5 `asset_id str`, 6 `max_amount_atoms u64`, 7 `pay_to str`, 8 `request_hash bytes`, 9 `nonce bytes`, 10 `expires_at_unix_ms u64`, 11 `resource_uri str`, 12 `facilitator_url str` | `proto/postfiat/message/v1/message.proto:261-279` |
| `X402PaymentSignature` | Fields 1–4 as above, 5 `request_hash bytes`, 6 `nonce bytes`, 7 `order_hash bytes`, 8 `tx_hash bytes`, 9 `signed_payload bytes`, 10 `certificate_payload bytes` | `proto/postfiat/message/v1/message.proto:281-299` |
| `X402PaymentResponse` | 1 `x402_version u32`, 2 `settled bool`, 3 `payment_ref FastPayPaymentRef`, 4 `settled_at_unix_ms u64`, 5 `facilitator_id str` | `proto/postfiat/message/v1/message.proto:301-308` |

Deduplicate FASTPAY (lane 1) by `order_hash` and CONSENSUS_PFT (2) or
CONSENSUS_ISSUED (3) by `tx_hash`. Each is 48 raw bytes. FastPay hashes the order's
signing bytes. The optional 48-byte certificate digest can vary with vote arrival.
See `proto/postfiat/message/v1/message.proto:108-117`, `proto/postfiat/message/v1/message.proto:236-250`, `crates/execution/src/owned_transfer_recovery.rs:40-45`, `crates/crypto_provider/src/lib.rs:250-256`,
`wallet-proxy/message-protocol.js:264-272`, `wallet-proxy/message-protocol.js:909-916`, `wallet-proxy/message-protocol.js:1051-1058`.

x402 v2 uses EXACT (1) or PF_FASTPAY_SETTLED (2). Encode the three protobufs in
unpadded base64url as `PAYMENT-REQUIRED`, `PAYMENT-SIGNATURE`, `PAYMENT-RESPONSE`.
The challenge has a 16–32 byte nonce. The facilitator builds a PUBLIC + EPHEMERAL
INLINE pointer for the 32-byte request hash. In V2B the 43-byte pointer is
`10 03 18 0e 20 92 03 40 06 4a 20` followed by that hash. No envelope is encrypted here.
See `proto/postfiat/message/v1/message.proto:119-126`, `proto/postfiat/message/v1/message.proto:261-308`, `wallet-proxy/message-protocol.js:1361-1373`, `python/postfiat_rpc/message_protocol.py:1848-1862`,
`tools/x402-facilitator/facilitator.js:93-129`, `scripts/test-message-protocol-vectors.py:888-897`.

### 5.3 NFT and governance profiles

* **NFT.** Check the PUBLIC issuer signature and `ipfs://` CID against the same bytes
  used for `metadata_hash = lowerhex(SHA3-384(raw_envelope))`. Persist and pin the
  claimant's signed migration claim before burn. The burn memo binds SHA-256 of that
  envelope. Migrated serials set bit 63 on the first big-endian 64 bits of
  `SHA3-384("postfiat.nft.migrated_serial.v1" || Z || source_chain || Z || uppercase(nftoken_id))`.
  Pin-only records establish provenance only.
  See `proto/postfiat/nft/v1/metadata.proto:3-8`, `proto/postfiat/nft/v1/metadata.proto:109-131`, `proto/postfiat/nft/v1/metadata.proto:155-158`, `crates/wallet_wasm/src/nft_signing.rs:28-42`, `crates/wallet_wasm/src/nft_signing.rs:212-225`, `crates/wallet_wasm/src/nft_signing.rs:836-932`.
* **Governance.** Use PUBLIC protobuf or canonical JSON, `payment_v2`, kind 12 and
  `thread_id = session_id`. Check pinned authority membership. Snapshot reads share
  one finalized height and record response hashes and CIDs. In server receipt order,
  hash `"postfiat.governance.transcript_root.v1" || Z` followed by each
  `U64(receipt_seq) || event_id_bytes32 || raw_event_sha256` with SHA-256.
  Minutes separate decisions and carry-over from quoted community input.
  Rulings require an explicit flag and founder review.
  See `proto/postfiat/governance/v1/packet.proto:10-13`, `proto/postfiat/governance/v1/packet.proto:82-107`, `proto/postfiat/governance/v1/packet.proto:132-141`, `proto/postfiat/governance/v1/packet.proto:205-210`, `proto/postfiat/governance/v1/packet.proto:285-302`, `scripts/test-message-protocol-vectors.py:102`, `scripts/test-message-protocol-vectors.py:326-335`.

## 6. Cross-SDK implementation and verification matrix

| Surface | Implemented at this baseline | Verification boundary |
|---|---|---|
| Rust / WASM | Seed exports, Option D binding and raw envelope signing, public NFT signing and verification. `crates/wallet_wasm/src/lib.rs:1322-1337`, `crates/wallet_wasm/src/root_account_signing.rs:693-706`, `crates/wallet_wasm/src/root_account_signing.rs:990-1002`, `crates/wallet_wasm/src/root_account_signing.rs:1099-1110`, `crates/wallet_wasm/src/nft_signing.rs:834-895` | Supplies a seed to JS and accepts prebuilt envelope fields. No general X-Wing wrap/open or v5 pointer codec in these exports. The ML-DSA-87 tests exercise local signatures and CID checks. `crates/wallet_wasm/src/root_account_signing.rs:1425-1468`, `crates/wallet_wasm/src/root_account_signing.rs:1518-1540` |
| JS `wallet-proxy` | v5 memo codec, Noble KEM and AEAD, optional `encapFn(pk)` returning `{cipherText, sharedSecret}`, `xwingDecapFn(ct)` returning a secret. `wallet-proxy/message-protocol.js:1327-1346`, `wallet-proxy/message-protocol.js:1574-1598`, `wallet-proxy/message-protocol.js:1760-1766` | `sealEnvelope` writes algorithm 1 even with `signFn`. `openEnvelope` rejects other algorithms before `verifySignatureFn`. Binding APIs also use 65 only. `wallet-proxy/message-protocol.js:1403-1415`, `wallet-proxy/message-protocol.js:1487-1489`, `wallet-proxy/message-protocol.js:1616-1629`, `wallet-proxy/message-protocol.js:1672-1689` |
| Python `postfiat_rpc` | v5 memo codec and PyCryptodome AEAD. Caller provides `xwing_encap_fn(pk) -> (ct, ss)` and `xwing_decap_fn(ct) -> ss`. `python/postfiat_rpc/message_protocol.py:537-570`, `python/postfiat_rpc/message_protocol.py:1813-1831`, `python/postfiat_rpc/message_protocol.py:2032-2037`, `python/postfiat_rpc/message_protocol.py:2238-2253` | `sign_fn(preimage)` and `verify_signature_fn(preimage, signature, public_key)` supply signature operations. High-level binding and envelope APIs select 65 only. `python/postfiat_rpc/message_protocol.py:1929-1939`, `python/postfiat_rpc/message_protocol.py:1986-1993`, `python/postfiat_rpc/message_protocol.py:2120-2131`, `python/postfiat_rpc/message_protocol.py:2182-2189` |

Both JS and Python can encode algorithm 2 and both appointment fields. Parsing V10 does
not establish Option D verification. See `wallet-proxy/message-protocol.js:130-134`, `wallet-proxy/message-protocol.js:865-906`, `wallet-proxy/message-protocol.js:1108-1109`, `wallet-proxy/message-protocol.js:1149-1150`,
`python/postfiat_rpc/message_protocol.py:188-191`, `python/postfiat_rpc/message_protocol.py:986-989`, `python/postfiat_rpc/message_protocol.py:1424`, `python/postfiat_rpc/message_protocol.py:1500-1503`, `python/postfiat_rpc/message_protocol.py:1574-1576`.

## 7. Threat model and intentional divergences

| Threat or comparison | v1 decision and consequence |
|---|---|
| Substitution or replay | CID, signature and anchor checks cover different bytes (§§3–4). Reposting identical signed bytes preserves their signature. Check the payer and deduplicate by settlement ID (§5.2). |
| Passive observer | The memo, sender, header, number of wraps and sizes remain visible. PRIVATE tags link to directory keys. Blinded SEALED tags reduce that linkage, while the sender and routing IDs remain public (§§2.2, 3.2, 4.5). |
| Compromised recipient | Anyone holding one matching private key can recover the common CEK. Ephemeral encapsulation randomness cannot protect old wraps after that key leaks. There is no per-message forward secrecy or post-compromise security (§§4.3–4.6). |
| [X-Wing draft-11 §§5.1–5.8](https://www.ietf.org/archive/id/draft-connolly-cfrg-xwing-kem-11.html#section-5) | Fixed-length raw bytes fit the protobuf fields directly. The account supplies authority without X.509 or ASN.1 wrapping. X-Wing has no authenticated encapsulation. ML-DSA authenticates the complete wrap list and body. Wallet recovery uses deterministic seeds in place of fresh key generation (§4). |
| [Signal PQXDH rev. 3 §§3–4](https://signal.org/docs/specifications/pqxdh/) | Third parties can verify attribution of an anchored reward without a prekey service or a reply. This deliberately sacrifices chat deniability. There is no one-time prekey consumption or mutually authenticated session (§§1, 4.1–4.3). |
| [Double Ratchet rev. 4 §§2–4, 8](https://signal.org/docs/specifications/doubleratchet/) | Independent artifacts remain readable out of order without retaining chain state. No message-key deletion schedule, encrypted ratchet header or healing exchange follows a send (§§4.5–4.6). |
| [RFC 9420 §§7–9, 12](https://www.rfc-editor.org/rfc/rfc9420.html#section-7) | One wrap per reader makes the authorized set explicit to the publisher. Cost grows linearly. There is no TreeKEM, membership commit or group epoch. Omitting someone later cannot revoke an earlier copy (§4.5). |

**Out of scope for `pf.msg.v1` and Testnet-1** are interactive one-to-one sessions
(PQXDH plus Triple Ratchet), PQ-MLS group messaging, self-destructing chat and guaranteed
erasure from public IPFS. A CHAT kind, thread identifier or modifier grants none of these properties.

## 8. Tracked v1 hardening gates before mainnet

These are review criteria. They confer no additional guarantees on existing artifacts.

| Gate | Baseline evidence and remaining check |
|---|---|
| Exact lengths before use | Both SDKs validate every wrap before invoking the decapsulation provider (§4.4). |
| Encapsulation key validation | `check_xwing_public`, `checkXWingPublic` and `_check_xwing` enforce the modulus and width at key use (§4.4). |
| Python backend | Require a reviewed constant-time native KEM provider and cross-language known-answer tests. The callback interface supplies no such assurance or built-in PyO3 backend. `python/postfiat_rpc/message_protocol.py:2065-2066`, `python/postfiat_rpc/message_protocol.py:2238-2269`, `python/tests/test_message_protocol.py:53-78` |
| Key custody | Prohibit export of expanded component secrets between implementations per [X-Wing §5.5.1](https://www.ietf.org/archive/id/draft-connolly-cfrg-xwing-kem-11.html#section-5.5.1). Audit seed storage separately. Noble returns a compact seed, which is itself secret. `hybrid.js:343-361`, `wallet-proxy/message-protocol.js:526-537` |
| Recipient identity | PRIVATE v2 binds the account in the KEK. Independently authenticate the directory binding (§§4.3–4.5). |
| Retention claims | Forbid `POINTER_FLAG_EPHEMERAL` and `POINTER_FLAG_TOMBSTONE` on static-key envelopes. The validators still permit both. Neither deletes a ciphertext or a key. Keep the public INLINE x402 case separate (§5.2). `wallet-proxy/message-protocol.js:627-637`, `python/postfiat_rpc/message_protocol.py:573-580` |
| Reader parity | Both envelope openers refuse signed zero/unknown visibility and a suite that does not match it (§2.4). Still require a suite check in the manifest helpers (§5.1), nonzero signed Option D epochs and appointment verification across readers. Retain negative cases for wrong payer, missing commitments under strict policy and oversized scans (§§2.4, 4.2, 4.6). `wallet-proxy/test_message_protocol.js:645-667`, `crates/wallet_wasm/src/root_account_signing.rs:1000-1001`, `python/postfiat_rpc/message_protocol.py:2295-2325` |

### Proposed strict reader and publisher policy

Apply these checks together at the application boundary. They tighten local
acceptance without changing v1 bytes. Preserve incompatible archival records
as unverified input. Never silently retry with weaker options.

1. Pin the finalized chain, payer, sender appointment, recipient account and
   allowed suite before processing. Persist the highest binding epoch and
   canonical binding digest per chain and account. Accept an equal epoch only
   for the identical binding. Require a fresh authenticated status snapshot
   and reject expiry, revocation or conflicting bindings. The JS verifier
   rejects `key_epoch < minKnownEpoch`, permitting equality
   (`wallet-proxy/message-protocol.js:1480-1517`). Its ML-DSA-65 check cannot
   verify an Option D appointment. Refuse unsupported profiles.
2. Enforce §4 lengths and component validity before invoking a provider.
   Pin the KDF label and suite to the protocol version. Generate a fresh
   content key and nonce per encryption, including retries that change bytes.
   Reserve caller-selected material for deterministic tests. Require the
   signed 32-byte CEK commitment on encrypted records, recompute after unwrap,
   then verify the body before release. JS and Python emit and require it by default (§4.6). Two readers should reject a missing
   commitment even when their individual wraps authenticate.
3. For default SEALED interoperability, send at most 16 wraps. Reject 17
   before decapsulation under that policy. The structural limit is 64
   (`MAX_ENVELOPE_RECIPIENTS`, `DEFAULT_MAX_SEALED_SCAN_WRAPS`, lines 21–22).
   Do not split a message into linkable subsets while claiming anonymity.
   Refuse chat, deletion promises and disappearing-message flags in this profile.

A successor needs independently random, revocable device keys. Changing an
epoch integer alone reproduces the same wallet-derived secret. Bind both
account identities, device keys, epochs, role, suite and chain to each
authenticated wrap in a new version, keeping private names out of public
headers. Reject downgrade and test key substitution across accounts. A chat
protocol also needs authenticated prekey expiry and depletion behavior,
atomic one-time use, bounded skipped-key storage, erasure and recovery after
device removal. For groups, select a reviewed MLS profile with authenticated
proposals, authorized membership changes, a common revocation snapshot and
epoch confirmation, including on reinitialization. None can be inferred from
a successful v1 round trip. See `python/tests/test_message_protocol.py`,
`test_cek_commitment_blinded_sealed_and_epoch_rotation`, for the narrower test.

## 9. Deterministic worked hex test vectors

The marked block is machine input. V1 points to V4. V2A exercises a memo budget.
V5 uses a compact ciphertext. The 32-byte stand-ins for signing keys and signatures
and synthetic full-width size tests exercise framing only. V10 is an Option D encoding
example (`scripts/test-message-protocol-vectors.py:1443-1494`). JS tests exercise real X-Wing
and ML-DSA-65. Python tests use a toy KEM and HMAC to exercise the callback interface.
See `scripts/test-message-protocol-vectors.py:825-828`, `scripts/test-message-protocol-vectors.py:858-886`, `scripts/test-message-protocol-vectors.py:954-969`, `scripts/test-message-protocol-vectors.py:2390-2422`, `scripts/test-message-protocol-vectors.py:2557-2570`,
`wallet-proxy/test_message_protocol.js:226-292`, `wallet-proxy/test_message_protocol.js:493-516`, `python/tests/test_message_protocol.py:53-78`.

<!-- BEGIN_CANONICAL_TEST_VECTORS_JSON -->
```json
{
  "V1_POINTER_V5_PUBLIC_TEXT": {
    "proto_type": "postfiat.message.v1.Pointer",
    "memo_type_hex": "70662e707472",
    "memo_format_hex": "7635",
    "memo_data_hex": "0a24015512202acc209da9af312de8e9d20175c075a22b31b329a3e6d856dec9cf66436d523d100118042064320d7468726561642d63312d3030314002",
    "byte_len": 61,
    "cid_bin_hex": "015512202acc209da9af312de8e9d20175c075a22b31b329a3e6d856dec9cf66436d523d",
    "cid_multibase": "bafkreibkzqqj3knpgew6r2osaf24a5ncfmy3gknd43mfnxwjz5teg3kshu"
  },
  "V2A_POINTER_V5_WORST_CASE_BUDGET": {
    "proto_type": "postfiat.message.v1.Pointer",
    "memo_data_hex": "0a24015512202acc209da9af312de8e9d20175c075a22b31b329a3e6d856dec9cf66436d523d1002180c20012a287461736b2d323032362d31312d32372d3030303030303030303030303030303030303030303030313228676f762d73657373696f6e2d323032362d31312d32372d30303030303030303030303030303030313a286374782d736e617073686f742d323032362d31312d32372d303030303030303030303030303030314012521c6f72672e6578616d706c652e637573746f6d2e7061636b65742e7631",
    "byte_len": 202
  },
  "V2B_POINTER_V5_INLINE_X402": {
    "proto_type": "postfiat.message.v1.Pointer",
    "request_hash_hex": "ee159abe7875173448aac81f2ac10748b46f3f8261f8d78d2b2d98b063a2bb56",
    "memo_data_hex": "1003180e20920340064a20ee159abe7875173448aac81f2ac10748b46f3f8261f8d78d2b2d98b063a2bb56",
    "byte_len": 43
  },
  "V3_LEGACY_POINTER_V4_DECODE": {
    "proto_type": "postfiat.message.v1.LegacyPointerV4",
    "memo_type_hex": "70662E707472",
    "memo_format_hex": "7634",
    "memo_data_hex_upper": "0A3B6261666B726569676832616B69736361696C646371616273796733646672366368753366677072656769796D73636B376537617161347335327A791001180620012A107461736B2D6C65676163792D303034324001",
    "byte_len": 87
  },
  "V4_ENVELOPE_PUBLIC_TEXT": {
    "proto_type": "postfiat.message.v1.Envelope",
    "header_hex": "08011211706f7374666961742d6465766e65742d321a1270662e6d6573736167652e746578742e7631206428043001380140014a2a70663173656e6465723030303030303030303030303030303030303030303030303030303030303030305080a8f094ac33620d7468726561642d63312d303031",
    "body_hex": "0a1548656c6c6f20506f73742046696174204c31763221120a746578742f706c61696e",
    "signing_preimage_sha256_hex": "e9d50d27fa79f160fda793f8133fc9ce19f5a507ed539e2a4bbea19d67c53ba7",
    "envelope_hex": "0801127508011211706f7374666961742d6465766e65742d321a1270662e6d6573736167652e746578742e7631206428043001380140014a2a70663173656e6465723030303030303030303030303030303030303030303030303030303030303030305080a8f094ac33620d7468726561642d63312d30303122230a1548656c6c6f20506f73742046696174204c31763221120a746578742f706c61696e28013220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a13a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
    "cid_bin_hex": "015512202acc209da9af312de8e9d20175c075a22b31b329a3e6d856dec9cf66436d523d",
    "cid_multibase": "bafkreibkzqqj3knpgew6r2osaf24a5ncfmy3gknd43mfnxwjz5teg3kshu"
  },
  "V5_ENVELOPE_PRIVATE_XWING_REWARD": {
    "proto_type": "postfiat.message.v1.Envelope",
    "order_hash_hex": "36480e7b3e38fec90ea5af2b15296f17da4d38b0077e4a67328a9a5ff655e8490720a9c51be74ed2e609d6c385ffa4af",
    "header_hex": "08011211706f7374666961742d6465766e65742d321a0c70662e7265776172642e763120c90128063002380140024a2a7066317461736b6e6f64653030303030303030303030303030303030303030303030303030303030303050e0fcf394ac335a107461736b2d7265776172642d303030317adf0108011211706f7374666961742d6465766e65742d321a3036480e7b3e38fec90ea5af2b15296f17da4d38b0077e4a67328a9a5ff655e8490720a9c51be74ed2e609d6c385ffa4af2230de06e9927f18fb6fe9f75ffd54b23cacd56d28635a61af2d85dbbc51e6fcf69510eab54bbb147ad64d87a878c8ba15df32035046543a2a7066317461736b6e6f646530303030303030303030303030303030303030303030303030303030303030422a7066317265636970303030303030303030303030303030303030303030303030303030303030303030304880cab5ee01508208",
    "aad_context_hex": "b57d20818e367f1b68e8707871f1c0c880305f1a2314e91e89a5b76322f8b140",
    "derived_kem_seed_hex": "430e4662271619e3e43878bddafd267013540a0e72aec34a4eeb1225af12199a",
    "recipient_key_id_hex": "9f72ea0cf49536e3c66c787f705186df9a4378083753ae9536d65b3ad7fcddc4",
    "derived_wrap_kek_hex": "45276bc1f6737eded01434e1d9ab971820316dca764ac588b37c22e27061ca0a",
    "key_binding_preimage_sha256_hex": "6c4a3977bfc8b2f67e028c5b648d375fe21fe2dda86832e83ae6e5d0545560e4",
    "encryption_header_hex": "080212187777777777777777777777777777777777777777777777771a20b57d20818e367f1b68e8707871f1c0c880305f1a2314e91e89a5b76322f8b1402a1c706f7374666961742d6c312d76322f7877696e672d777261702f763132bc010a209f72ea0cf49536e3c66c787f705186df9a4378083753ae9536d65b3ad7fcddc4122a7066317265636970303030303030303030303030303030303030303030303030303030303030303030301a20444444444444444444444444444444444444444444444444444444444444444422185555555555555555555555555555555555555555555555552a30666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666",
    "signing_preimage_sha256_hex": "c95c8e29207b30d5a11fbe3881f0c86e011aef71a225ca751c3956f3a97a68f5",
    "envelope_hex": "080112d50208011211706f7374666961742d6465766e65742d321a0c70662e7265776172642e763120c90128063002380140024a2a7066317461736b6e6f64653030303030303030303030303030303030303030303030303030303030303050e0fcf394ac335a107461736b2d7265776172642d303030317adf0108011211706f7374666961742d6465766e65742d321a3036480e7b3e38fec90ea5af2b15296f17da4d38b0077e4a67328a9a5ff655e8490720a9c51be74ed2e609d6c385ffa4af2230de06e9927f18fb6fe9f75ffd54b23cacd56d28635a61af2d85dbbc51e6fcf69510eab54bbb147ad64d87a878c8ba15df32035046543a2a7066317461736b6e6f646530303030303030303030303030303030303030303030303030303030303030422a7066317265636970303030303030303030303030303030303030303030303030303030303030303030304880cab5ee015082081a9b02080212187777777777777777777777777777777777777777777777771a20b57d20818e367f1b68e8707871f1c0c880305f1a2314e91e89a5b76322f8b1402a1c706f7374666961742d6c312d76322f7877696e672d777261702f763132bc010a209f72ea0cf49536e3c66c787f705186df9a4378083753ae9536d65b3ad7fcddc4122a7066317265636970303030303030303030303030303030303030303030303030303030303030303030301a20444444444444444444444444444444444444444444444444444444444444444422185555555555555555555555555555555555555555555555552a3066666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666622408888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888828013220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a13a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
    "cid_bin_hex": "015512203bf9c430b3423d7503d30da0284e874248c2b6134e67834d14f8c4647551840f",
    "cid_multibase": "bafkreib37hcdbm2chv2qhuynuaue5b2cjdblme2om6bu2fhyyrshkumeb4"
  },
  "V6_MANIFEST_MULTICHUNK": {
    "proto_type": "postfiat.message.v1.Manifest",
    "manifest_hex": "0801108080601880804022186170706c69636174696f6e2f6f637465742d73747265616d2a1570662e646f63756d656e742e62756e646c652e76313004380242830112670a24015512200147e682a1ce4cf491afa19c10b08a40f6559f657576398a7788c37c60fcf88a109080401a3b6261666b72656961626937746966696f6f6a74326a646c35627471696c62637361367a6b7a367a6c766f79347975353469796e36676237687972691a18909090909090909090909090909090909090909090909090428501080112670a24015512205b914ae0bd580f1a94824cfc2cff2cf61c2988f46c36e00aa87c5e46ecb584c2109080201a3b6261666b72656963337366666f62706b7962346e6a6a61736d37717770366c6877647175797235646d67337161766b64346c7a646f7a6e6d6579691a18919191919191919191919191919191919191919191919191",
    "byte_len": 333
  },
  "V7_X402_HEADERS": {
    "required_proto_type": "postfiat.message.v1.X402PaymentRequired",
    "required_hex": "080210011a11706f7374666961743a6465766e65742d3220012a0350465430a08d063a2a7066317265636970303030303030303030303030303030303030303030303030303030303030303030304220ee159abe7875173448aac81f2ac10748b46f3f8261f8d78d2b2d98b063a2bb564a10c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c150e0cf8295ac335a2568747470733a2f2f6170692e706f7374666961742e6f72672f76312f696e666572656e6365621968747470733a2f2f783430322e706f7374666961742e6f7267",
    "signature_proto_type": "postfiat.message.v1.X402PaymentSignature",
    "signature_hex": "080210011a11706f7374666961743a6465766e65742d3220012a20ee159abe7875173448aac81f2ac10748b46f3f8261f8d78d2b2d98b063a2bb563210c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c13a30dbaa9afe5a060e7b3d3fa0a5d59bccdf2922f1bc179335d1a97884b99a9570ca258e7a6bfd8bef7c36f5e269a897bdac4a20d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2",
    "response_proto_type": "postfiat.message.v1.X402PaymentResponse",
    "response_hex": "080210011adc0108011211706f7374666961742d6465766e65742d321a30dbaa9afe5a060e7b3d3fa0a5d59bccdf2922f1bc179335d1a97884b99a9570ca258e7a6bfd8bef7c36f5e269a897bdac22304916711407090bb42c52ef59dac8aa31a97554a224b5e9283196f50ccc4c6451d7e80713ecec9d05515d0086f732f19932035046543a2a70663173656e646572303030303030303030303030303030303030303030303030303030303030303030422a70663172656369703030303030303030303030303030303030303030303030303030303030303030303048a08d06501a20faa9f094ac332a17706f7374666961742d666163696c697461746f722d7631",
    "dedup_order_hash_hex": "dbaa9afe5a060e7b3d3fa0a5d59bccdf2922f1bc179335d1a97884b99a9570ca258e7a6bfd8bef7c36f5e269a897bdac"
  },
  "V8_NFT_METADATA_AND_MIGRATION": {
    "claim_proto_type": "postfiat.nft.v1.MigrationClaim",
    "claim_hex": "08011211706f7374666961742d6465766e65742d321a14706f7374666961742d6c65676163792d7872706c2240303030383030303036323033463439433231443544364530323243423136444533353338463234383636324643373343323941424136413930303030303030312a22724f6c644f776e65724c656761637941646472657373303030303030303030303031322a7066317265636970303030303030303030303030303030303030303030303030303030303030303030303a135441534b4e4f44452d50524f46494c452d5631422a7066316e66746d696772303030303030303030303030303030303030303030303030303030303030303048baaffbe095f5ec9fe40150015887ad4b60a0b5f694ac336a650a24015512208e55e24fdf10441efc4371a93f29bf99eb0210d3be95719c3afd36c4dd47305210251a3b6261666b726569656f6b787265377879716971707079713372766537737470347a356d6262627535367376797a796f78356733636e32727a716b69",
    "claim_envelope_cid_multibase": "bafkreid72tro6pxpyto6x6oeqdnrwortn2gqhszmn3odovh7d4y6zv7oma",
    "claim_hash_hex": "7fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee60",
    "migrated_serial_uint64": 16447061904156710842,
    "metadata_proto_type": "postfiat.nft.v1.NftMetadata",
    "metadata_hex": "08011214506f737420466961742050726f66696c652023311a214d6967726174656420706f73742d7175616e74756d2070726f66696c65204e46542242697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a72712a650a2401551220e4a307eb3fa590779ab780a48e91a7797d3120656472d60bfadbd4f6ad7d598c101c1a3b6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727132f2010a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727112650a2401551220e4a307eb3fa590779ab780a48e91a7797d3120656472d60bfadbd4f6ad7d598c101c1a3b6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a72711a09696d6167652f706e672001288008308008381c42301cf2f78f77f73b57a872a81634b406a1e4e23f394ba921eac5f43613d44e9f8815ff1ab572a753c30c9d7ce00a26354b3a170a0474696572120747656e657369731a06737472696e6742590a135441534b4e4f44452d50524f46494c452d5631122a7066316e66746d69677230303030303030303030303030303030303030303030303030303030303030301a16506f737420466961742050726f66696c65204e4654734a7a0a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727110011a301cf2f78f77f73b57a872a81634b406a1e4e23f394ba921eac5f43613d44e9f8815ff1ab572a753c30c9d7ce00a26354b201c5230158d8c492d5b612b047ec92cc7425d447b49f14541a81c83967c42c6515e4ae764b1cf63affa4777059ffad5917b88935a0943432d42592d342e30621a68747470733a2f2f706f7374666961742e6f72672f6e66742f316aee040a14706f7374666961742d6c65676163792d7872706c1240303030383030303036323033463439433231443544364530323243423136444533353338463234383636324643373343323941424136413930303030303030311a22724f6c644973737565724c65676163794164647265737330303030303030303030312222724f6c644f776e65724c6567616379416464726573733030303030303030303030312a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727132404142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414238e0914340014a404344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434450a8ad4b5a660a24015512207fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee6010ae041a3b6261666b72656964373274726f3670787079746f3678366f6571646e72776f72746e32677168737a6d6e336f646f766837643479367a76376f6d6162207fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee606a650a240155122067cca5fef9729b0de598e232e3bd79771b21caa9d8ebbbfd7d5c5598b7055acf10231a3b6261666b72656964687a73733735366c73746d67366c676863676c723332366c78646d7134766b6f79356f353732376b346b776d6c6f626b327a3470baaffbe095f5ec9fe401721b0a0e6d6967726174696f6e5f776176651209666f756e6465722d31",
    "metadata_envelope_hex": "0801126708011211706f7374666961742d6465766e65742d321a1270662e6e66742e6d657461646174612e7631209003280d3001380140014a2a7066316e66746d696772303030303030303030303030303030303030303030303030303030303030303050b083f794ac3322b20b08011214506f737420466961742050726f66696c652023311a214d6967726174656420706f73742d7175616e74756d2070726f66696c65204e46542242697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a72712a650a2401551220e4a307eb3fa590779ab780a48e91a7797d3120656472d60bfadbd4f6ad7d598c101c1a3b6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727132f2010a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727112650a2401551220e4a307eb3fa590779ab780a48e91a7797d3120656472d60bfadbd4f6ad7d598c101c1a3b6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a72711a09696d6167652f706e672001288008308008381c42301cf2f78f77f73b57a872a81634b406a1e4e23f394ba921eac5f43613d44e9f8815ff1ab572a753c30c9d7ce00a26354b3a170a0474696572120747656e657369731a06737472696e6742590a135441534b4e4f44452d50524f46494c452d5631122a7066316e66746d69677230303030303030303030303030303030303030303030303030303030303030301a16506f737420466961742050726f66696c65204e4654734a7a0a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727110011a301cf2f78f77f73b57a872a81634b406a1e4e23f394ba921eac5f43613d44e9f8815ff1ab572a753c30c9d7ce00a26354b201c5230158d8c492d5b612b047ec92cc7425d447b49f14541a81c83967c42c6515e4ae764b1cf63affa4777059ffad5917b88935a0943432d42592d342e30621a68747470733a2f2f706f7374666961742e6f72672f6e66742f316aee040a14706f7374666961742d6c65676163792d7872706c1240303030383030303036323033463439433231443544364530323243423136444533353338463234383636324643373343323941424136413930303030303030311a22724f6c644973737565724c65676163794164647265737330303030303030303030312222724f6c644f776e65724c6567616379416464726573733030303030303030303030312a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727132404142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414238e0914340014a404344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434450a8ad4b5a660a24015512207fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee6010ae041a3b6261666b72656964373274726f3670787079746f3678366f6571646e72776f72746e32677168737a6d6e336f646f766837643479367a76376f6d6162207fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee606a650a240155122067cca5fef9729b0de598e232e3bd79771b21caa9d8ebbbfd7d5c5598b7055acf10231a3b6261666b72656964687a73733735366c73746d67366c676863676c723332366c78646d7134766b6f79356f353732376b346b776d6c6f626b327a3470baaffbe095f5ec9fe401721b0a0e6d6967726174696f6e5f776176651209666f756e6465722d3128013220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a13a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
    "onchain_metadata_uri": "ipfs://bafkreiczlekh55wwngmvkywfi3igkp4gqm5tssvvhh34wxg4xf55kripji",
    "onchain_metadata_hash_sha3_384_hex": "58348df460ecc12e87eb48cd3e97604344b24734bca83955cee2e69ad78455aca54243f55fae787f15143244a2f7296b"
  },
  "V9_GOVERNANCE_PACKET_AND_LIFECYCLE": {
    "packet_proto_type": "postfiat.governance.v1.GovernancePacket",
    "packet_proto_hex": "08011212676f762d323032362d31312d32372d3030311a11706f7374666961742d6465766e65742d3220012a15476f7665726e616e63652053657373696f6e202331322852657669657720433120667265657a6520616e6420547261696e20412061637469766174696f6e2e3a9d010a0a666f756e6465722d763110011801222a706631666f756e64657230303030303030303030303030303030303030303030303030303030303030302a4066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630321d666f756e646572407461736b6e6f64652e706f7374666961742e6f726742650a24015512200d1fab1ee1f5dfaba030702451ef3054f7d40f387baddc70b2f0f48d906943be101f1a3b6261666b726569616e643676723579707633367632616d647165726936366d637536376b61366f643376786f68626d78713673677a61326b6478794a200d1fab1ee1f5dfaba030702451ef3054f7d40f387baddc70b2f0f48d906943be526c0a0b64656c69762d3030302d311212676f762d323032362d31312d32302d3030311a17467265657a652043312070726f746f20736368656d617320012a1a4d6572676564207769746820434920766563746f722067617465321270723a706f7374666961746c3176322363315a2741726520616c6c20362076616c696461746f727320726561647920666f7220547261696e20413f624c0a076465632d3030311217416374697661746520547261696e2041206865696768741a2653657420547261696e20412061637469766174696f6e20686569676874206174203530303030200172b0010a17686976652d676f762d323032362d31312d32372d30303110021802201e280f300a3819400f4a650a2401551220c5d35f2d54a65a818dc75d8987985b3e474be012f7140d7d4245d4dc7cab5e9310081a3b6261666b7265696766326e7073327666676c6b6179337232357267647a71777a366935663661657878637167783271736632746f687a6b3236736d5220c5d35f2d54a65a818dc75d8987985b3e474be012f7140d7d4245d4dc7cab5e9378c0c2fc94ac33",
    "packet_canonical_json_sha256_hex": "db5d97cc3a6980147fc30bdc058568732a9f4af9d68a7041a7fe347f6954b4f7",
    "packet_envelope_hex": "0801127f08011211706f7374666961742d6465766e65742d321a1770662e676f7665726e616e63652e7061636b65742e76312065280c3001380240014a2a706631666f756e646572303030303030303030303030303030303030303030303030303030303030303050c0c2fc94ac336212676f762d323032362d31312d32372d30303122c5047b22617574686f72697479223a7b22617574686f72697a65645f6163636f756e7473223a5b22706631666f756e6465723030303030303030303030303030303030303030303030303030303030303030225d2c22666f756e6465725f6e6f7374725f7075626b6579223a2266306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630222c227369676e65725f7365745f6964223a22666f756e6465722d7631222c227468726573686f6c64223a312c22746f74616c5f7369676e657273223a317d2c22636861696e5f6964223a22706f7374666961742d6465766e65742d32222c22637265617465645f61745f756e69785f6d73223a313736343230313830303030302c2270726576696f75735f64656c6976657261626c65735f737461747573223a5b7b2264656c6976657261626c655f6964223a2264656c69762d3030302d31222c226f726967696e5f73657373696f6e5f6964223a22676f762d323032362d31312d32302d303031222c22737461747573223a2244454c4956455241424c455f5354415455535f444f4e45222c227469746c65223a22467265657a652043312070726f746f20736368656d6173227d5d2c22736368656d615f76657273696f6e223a312c2273657373696f6e5f6964223a22676f762d323032362d31312d32372d303031222c2273657373696f6e5f6e756d626572223a312c227469746c65223a22476f7665726e616e63652053657373696f6e202331227d28013220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a13a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
    "packet_envelope_cid_multibase": "bafkreigqgygl2g7pgmd3bnnva564mselpxohmwxey4lb3xelo43ceqduj4",
    "anchor_pointer_v5_hex": "0a2401551220d0360cbd1bef3307b0b5b5077dc6488b7ddc765ae4c7161ddc8b77362240744f1001180c20653212676f762d323032362d31312d32372d3030314002",
    "anchor_pointer_v5_len": 66,
    "transcript_proto_type": "postfiat.governance.v1.SessionTranscript",
    "transcript_root_sha256_hex": "8f09fe8eba7966cedcbe9269c2e692ea63a5ae7d7f6b0b9c5b1672dda3a1747a",
    "transcript_hex": "08011212676f762d323032362d31312d32372d3030311a17686976652d676f762d323032362d31312d32372d30303122660a2401551220d0360cbd1bef3307b0b5b5077dc6488b7ddc765ae4c7161ddc8b77362240744f1091061a3b6261666b72656967716779676c32673770676d6433626e6e76613536346d73656c70786f686d77786579346c623378656c6f343363657164756a342a650a2401551220c5d35f2d54a65a818dc75d8987985b3e474be012f7140d7d4245d4dc7cab5e9310081a3b6261666b7265696766326e7073327666676c6b6179337232357267647a71777a366935663661657878637167783271736632746f687a6b3236736d30c0c2fc94ac333880b1ea95ac3342a50208011240313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131311a40663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066302207666f756e64657228d2aa9ec90630c494fd94ac333a2048a91f06e3a9dbe7bc655b9132de8f2ce3e16f68ae4f41b886ced6fb56062fdc42650a240155122048a91f06e3a9dbe7bc655b9132de8f2ce3e16f68ae4f41b886ced6fb56062fdc10111a3b6261666b7265696369766570716e79356a33707433797a6b3373657a6e35647a6d347071773632666f6a3561337262776f323335766d62727033714aa2010a40323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232321240333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333331805221a65786365656465642031206d7367202f20313573206c696d697452650a240155122088c5963e926bd34a910a4973f856958449352d65e917c0e0479b676278b13b4010231a3b6261666b726569656979776c643565746c326e666a6363736a6f7034666e666d656a653273327a706a6337616f617234336d357268726d6a3369615a208f09fe8eba7966cedcbe9269c2e692ea63a5ae7d7f6b0b9c5b1672dda3a1747a",
    "minutes_proto_type": "postfiat.governance.v1.GovernanceMinutes",
    "minutes_hex": "08011212676f762d323032362d31312d32372d303031180120062a9d010a0a666f756e6465722d763110011801222a706631666f756e64657230303030303030303030303030303030303030303030303030303030303030302a4066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630321d666f756e646572407461736b6e6f64652e706f7374666961742e6f726732660a2401551220d0360cbd1bef3307b0b5b5077dc6488b7ddc765ae4c7161ddc8b77362240744f1091061a3b6261666b72656967716779676c32673770676d6433626e6e76613536346d73656c70786f686d77786579346c623378656c6f343363657164756a343a660a2401551220eb6b021ae4a15986a3656ad18badafddb0a35e1c63701b19fb93018308eb378810e2061a3b6261666b726569686c6e6d6262767a66626c67646b677a6c6b32676632336c363577637276346864646f616e72743634746167627172327a78726142208f09fe8eba7966cedcbe9269c2e692ea63a5ae7d7f6b0b9c5b1672dda3a1747a4a32417070726f76656420547261696e20412061637469766174696f6e20616e64207363686564756c656420726f6c6c6f75742e526c0a0b64656c69762d3030302d311212676f762d323032362d31312d32302d3030311a17467265657a652043312070726f746f20736368656d617320012a1a4d6572676564207769746820434920766563746f722067617465321270723a706f7374666961746c3176322363315a8b010a076465632d3030311217416374697661746520547261696e2041206865696768741a23417070726f7665642061637469766174696f6e20617420686569676874203530303030224031313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131280162d3010a0b64656c69762d3030312d311212676f762d323032362d31312d32372d3030311a145368697020547261696e204120726f6c6c6f75742220526f6c6c206f757420547261696e204120746f20362076616c696461746f72732a2a706631666f756e6465723030303030303030303030303030303030303030303030303030303030303030320a323032362d31322d30343a40313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131316a83010a1356616c696461746f722072656164696e657373122a54776f2076616c696461746f727320636f6e6669726d65642073746167696e672075706772616465732e1a403434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343472790a2a706631666f756e646572303030303030303030303030303030303030303030303030303030303030303010011a20a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a12220b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b228a0bef095ac3378a0bef095ac33",
    "ruling_proto_type": "postfiat.governance.v1.RulingAnchor",
    "ruling_hex": "08011212676f762d323032362d31312d32372d3030311a076465632d303031221572756c696e672d323032362d31312d32372d303031280132650a24015512200d1fab1ee1f5dfaba030702451ef3054f7d40f387baddc70b2f0f48d906943be101f1a3b6261666b726569616e643676723579707633367632616d647165726936366d637536376b61366f643376786f68626d78713673677a61326b6478793a660a2401551220d0360cbd1bef3307b0b5b5077dc6488b7ddc765ae4c7161ddc8b77362240744f1091061a3b6261666b72656967716779676c32673770676d6433626e6e76613536346d73656c70786f686d77786579346c623378656c6f343363657164756a3442660a240155122060518d56e2ab02fa7fa6b5058fe492acd12130f3ecc04e81f1b444fffba191ab10ba091a3b6261666b72656964616b6767766e79766c616c3568376a7676617768366a65766d326571746234376d7962686964346e756974373778696d72766d4a650a240155122068fa34826f2050f8c24fe0ccd84daf43594e5e621c521da4d27844faa627d35910151a3b6261666b72656964693769326965337a616b64346d657437617a746d65336c32646c666866347971346b696f326a7574796974356b6d6a36746c655220ea62c627d836c44a7cac60494c9d39eb2edde28cb2ca24af2714d0b704e6ef0d5a2068fa34826f2050f8c24fe0ccd84daf43594e5e621c521da4d27844faa627d3596220f718d44876058c6ce80f8e84d931616cfe7bad6bf7a81a7c0c604a7647ac07076a1d7368613235363a64657465726d696e69737469632d6d6f64656c2d7631720f636f6e737469747574696f6e2d76317a07415050524f564582019d010a0a666f756e6465722d763110011801222a706631666f756e64657230303030303030303030303030303030303030303030303030303030303030302a4066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630321d666f756e646572407461736b6e6f64652e706f7374666961742e6f72678a01790a2a706631666f756e646572303030303030303030303030303030303030303030303030303030303030303010011a20a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a12220b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b228a0bef095ac33900180e68296ac33"
  },
  "V10_OPTION_D_ML_DSA_87_ENVELOPE_AND_KEY_BINDING": {
    "proto_type": "postfiat.message.v1.Envelope",
    "sender_account": "pf0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d",
    "sender_key_epoch": 1,
    "signature_algorithm": 2,
    "header_hex": "08011211706f7374666961742d6465766e65742d321a1270662e6d6573736167652e746578742e7631206428043001380140014a427066306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430645080dd8895ac3362137468726561642d6f7074696f6e2d642d303031880101",
    "body_hex": "0a2348656c6c6f20506f73742046696174204f7074696f6e2044204d4c2d4453412d383721120a746578742f706c61696e",
    "signing_preimage_sha256_hex": "4b3d253d9452db5c397fb91ac8d27f65fe750de96b40c6b143fc34fd707bddf2",
    "envelope_hex": "080112960108011211706f7374666961742d6465766e65742d321a1270662e6d6573736167652e746578742e7631206428043001380140014a427066306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430645080dd8895ac3362137468726561642d6f7074696f6e2d642d30303188010122310a2348656c6c6f20506f73742046696174204f7074696f6e2044204d4c2d4453412d383721120a746578742f706c61696e28023220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a13a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
    "cid_bin_hex": "0155122017f6ad404a82267bdf73468bc7caeb91717baad5934608c1eb374e0a0e4648c8",
    "cid_multibase": "bafkreiax62wuasucez55642grpd4v24rof52vvmtiyemd2zxjyfa4rsiza",
    "key_binding_proto_type": "postfiat.message.v1.MessageKeyBinding",
    "key_binding_preimage_sha256_hex": "66f5db9f4754afaaa06a25422dfba3efb5980e39cd1a00a32b89992dbf1533e5",
    "key_binding_hex": "0a11706f7374666961742d6465766e65742d3212427066306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430643064306430641a20222222222222222222222222222222222222222222222222222222222222222222209f72ea0cf49536e3c66c787f705186df9a4378083753ae9536d65b3ad7fcddc42880dd8895ac33300138024220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a14a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b25001"
  }
}
```
<!-- END_CANONICAL_TEST_VECTORS_JSON -->

## 10. Focused verification

Run from the repository root with the SDK dependencies and protoc available.
For independent KEM checks, compare key generation, encapsulation and decapsulation with [draft-11 Appendix C](https://www.ietf.org/archive/id/draft-connolly-cfrg-xwing-kem-11.html#appendix-C).

```bash
python3 scripts/test-message-protocol-vectors.py --require-protoc
node wallet-proxy/test_message_protocol.js
PYTHONPATH=python python3 -m pytest -q -p no:cacheprovider python/tests/test_message_protocol*.py
```

## Appendix: Academic Literature & Standards

1. [The PQXDH Key Agreement Protocol](https://signal.org/docs/specifications/pqxdh/) — Ehren Kret, Rolfe Schmidt (2023).
2. [The Double Ratchet Algorithm](https://signal.org/docs/specifications/doubleratchet/) — Trevor Perrin, Moxie Marlinspike (2016).
3. [RFC 9420: The Messaging Layer Security (MLS) Protocol](https://datatracker.ietf.org/doc/html/rfc9420) — Richard Barnes, Benjamin Beurdouche, Raphael Robert, Jon Millican, Emad Omara, Katriel Cohn-Gordon (2023).
4. [X-Wing: General-Purpose Hybrid Post-Quantum KEM](https://datatracker.ietf.org/doc/draft-connolly-cfrg-xwing-kem/) — Deirdre Connolly, Peter Schwabe, Bas Westerbaan (2024).

5. [FIPS 203 §§7.2–7.3, ML-KEM input checking](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.203.pdf) — NIST (2024).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Authenticate identities and prekey material before asynchronous key agreement | Authenticate the account binding before wrapping a record | `wallet-proxy/message-protocol.js` · `verifyMessageKeyBinding` | No signed expiring prekey bundle or one-time key consumption |
| [2] Advance and erase message keys, injecting fresh secrets for recovery | Restrict static envelopes to durable records | `deriveMessageKemSeed` and `openEnvelope` | No sending or receiving chains, forward secrecy or post-compromise recovery |
| [3] Group membership and secrets evolve together in authenticated epochs | One encrypted body has independent recipient wraps | `sealEnvelope` and `encodeRecipientWrap` | No MLS group, removal security or transcript consensus |
| [4,5] Validate KEM inputs and use the hybrid combiner | Reject malformed encodings before use | `crypto_provider/src/mlkem.rs`, `message_protocol.py`, `message-protocol.js` | Python callbacks retain custody of their own decapsulation inputs. |
