# Wallet Specification v1 (web, extension, WASM)

**Source revision** `13a1affac19915333bf46854d352a5d45d9dff2f`. The browser account screens use ML-DSA-65. The bundled module also exports Option D. Start with the backup you hold. Restoring a signing key, unlocking a vault and proving payment are three different checks.

## 1. Scope and trust model

Use this specification to implement or review account recovery, local key storage, signing and payment confirmation in the web client, extension, Rust SDK and browser WASM. The account screens, direct library calls and appointed-key paths have different checks. Apply only the rows for the entry point in use.

**Normative scope.** Section 2 defines conformance. The formats and procedures in §§3–7 are binding where those rules reference them. Examples, source pointers, standards comparisons, model results, findings, reproduction steps and change history are informative.

**Trust assumptions.** The user relies on the serving origin or installed extension, its packaged WASM and the local review code to handle secrets and display intent faithfully. The client takes chain state and receipts from RPC and committee membership from the supplied roster. Section 10 records what these assumptions leave unverified. Deployment and live configuration require independent evidence.

### Glossary

| Term | Meaning |
| --- | --- |
| Web and extension | The web account screens and Chrome MV3 popup. The extension worker tracks lock status and address. The Rust SDK supplies signing operations and WASM exposes browser bindings. |
| Option D | An offline SLH-DSA root controls a `pf` address with 64 hex digits. An appointed everyday key signs at a specific epoch. A v1 address uses 40 hex digits. |
| FastPay | Committee-certified payments using deposits and owned objects. FastPay v2 and v3 refer to order formats. Committee and recovery checks appear in §5.2. |
| C1 | The message protocol. The wallet derives a seed for its X-Wing message keys (§3.6). |
| Orchard | The shielded pool. Asset-Orchard delivery binds a public burn to an encrypted output under the active rules (§5.3). |
| 24-word seed phrase | A BIP-39 English mnemonic encoding 256 entropy bits and eight checksum bits. The passphrase is a separate derivation input. |
| Recovery code | `pfseed1` encodes a 32-byte master seed and checksum. Legacy hex carries the seed alone. |
| Signing backup | SDK v1 contains master material. SDK v2 contains one signing child and a checksum. Both are plaintext. |
| Vault | The encrypted master seed. V1 uses PBKDF2. V2 authenticates an Argon2id header and encrypts with AES-256-GCM. |
| Mnemonic derivation | V1 selects the historical path. V2 uses hardened, role-specific derivation. Preserve the version with the phrase. |
| Transfer and payment | A plain native transfer and a payment v2 with memo support take different signing paths. These versions do not select recovery formats. |

### Which backup restores which account?

Version numbers belong to different formats. A **v2 vault** can hold the
same master seed used for a **v1 address**. Unlocking it can produce a
**v2 signing backup** without changing the address. The **v2 mnemonic
derivation** changes the input to key generation and can change the address.

| What you have | What it recovers | What else you need |
| --- | --- | --- |
| `pfseed1` code or legacy seed hex | The 32-byte master seed | Original chain ID and account index. Compare the address before use (§3.2). |
| Encrypted web or extension export | The master seed after successful decryption | Vault password, matching metadata and the correct client wrapper (§4). |
| SDK `postfiat-wallet-backup-v2` JSON | One ML-DSA-65 signing child | Treat it as plaintext. Feeding the child into master-seed import derives another key (§3.1). |
| English mnemonic | Keys for the selected derivation and roles | Original passphrase, derivation version, chain and indices. Use the exported bindings (§3.4). |
| Option D everyday backup | One operational signer | Current appointment and epoch. Recovery of signing authority requires the current root (§3.5). |

### 1.1 What a successful signature establishes

A signature authenticates a message under a key and context. The review snapshot binds the intent checked by the caller. The local transaction ID then ties a response to those bytes. For a payment, require the accepted receipt in §5.1. For FastPay, use the separate committee checks in §5.2.

## 2. Normative requirements

An atom is the integer unit. One PFT is 1,000,000 atoms. `MAX_SAFE = 2^53 − 1` and `MAX_U64 = 2^64 − 1`. `H(d,m) = SHA3-384(UTF8(d) ‖ 00 ‖ m)` where `00` is one byte. Section 2.1 identifies implementation symbols and related checks.

| ID | Scope | Requirement |
| --- | --- | --- |
| R1 | WASM | A new recovery code MUST encode 32 fresh random bytes in the checksummed `pfseed1` format (§3.1). |
| R2 | SDK | V1 key derivation MUST reproduce the §3.1 ML-DSA-65 child for the supplied master seed, chain ID and u32 account index. |
| R3 | SDK | A v1 address MUST equal `pf` followed by the first 20 bytes of `H("postfiat.address.v1", pk)` in lowercase hex. |
| R4 | SDK | A newly generated signing backup MUST be a valid checksummed `postfiat-wallet-backup-v2` record (§3.1). |
| R5 | Web, extension | Each new vault MUST use the authenticated v2 profile with fresh salt and IV (§4.1). |
| R6 | Web, extension | Creation, seed restore and web password changes MUST reject passwords shorter than ten UTF-16 code units. |
| R7 | Web, extension | Unlock MUST authenticate the declared vault format and verify seed equality on reopening any v1-to-v2 replacement before saving it. |
| R8 | Web, extension | File import MUST NOT replace a wallet before successful decryption and address equality at the validated index and matching domain. |
| R9 | Web, extension | Locking the web wallet or popup MUST clear that client’s references to unlocked secrets. |
| R10 | Web | The outbound custody check MUST refuse inspected requests containing forbidden fields, registered secrets or data exceeding the §6 inspection bounds. |
| R11 | Web, extension | Reviewed transfer signing MUST require a registered frozen snapshot matching the network, sender, recipient, exact amount and affirmative reserve check. |
| R12 | SDK, WASM | The default account fee check MUST reject a network fee above 100,000 PFT atoms. |
| R13 | SDK | A designated destination MUST be canonical for the selected profile, with 40 lowercase hex digits after `pf` for v1 or 64 for appointed accounts. |
| R14 | SDK | `WalletAccount::sign` MUST verify the signature with the same key, context and message before returning it. |
| R15 | Web, WASM | Asset and escrow quote signing MUST reject a source or operation differing from the reviewed request (§5.1). |
| R16 | Web, extension | Account submission MUST report success only for matching local, submitted and receipt IDs with strict acceptance and the expected code. |
| R17 | Web, extension | RPC configuration MUST reject nonempty endpoint strings without a `ws://` or `wss://` prefix. |
| R18 | Extension | The MV3 manifest MUST request only `storage`, omit host permissions, content scripts and external connections, and expose only the packaged wallet JS and WASM to `chrome-extension://*/*`. |
| R19 | Extension | The worker MUST accept only `unlock` with a nonempty address, `lock`, `getState` or `poke` from its own extension ID. |
| R20 | Web, extension | Account Send MUST reject recipients outside the canonical v1 address format or, in the popup only, its exact checksummed form. |
| R21 | Web, extension | Send MUST reject any typed amount that cannot be represented exactly as a positive integer within the selected asset’s precision and range (§7). |
| R22 | Web, extension | RPC parsing MUST preserve integer tokens outside the safe JavaScript range as decimal strings. |
| R23 | Web, extension | The shared JSON writer MUST serialize normalized `BigInt` values as unquoted integer tokens. |
| R24 | Web, extension | Exact u64 parsing MUST accept only in-range bigint, nonnegative safe integer or canonical unsigned decimal string inputs. |
| R25 | WASM | The lossless JSON converter MUST return signed and unsigned 64-bit integers outside the safe JavaScript range as `BigInt`. |
| R26 | SDK, WASM | Fungible offer quote signing MUST require the originating request and validate the response ID, source, supplied sequence and operation against it. |
| R27 | Web | The web ingress builder MUST include the locally computed `orchard_delivery` digest exactly when the supplied root hash or next-height activation requires it. |

### 2.1 Rule-to-source index

Each symbol below belongs to the listed file at the source revision above. The tests in §11 exercise different layers. Inspect the corresponding implementation when a boundary case fails.

| Rules | Repository path | Symbols or manifest fields |
| --- | --- | --- |
| R1, R12, R25 | `crates/wallet_wasm/src/lib.rs` | `random_master_seed`, `check_wallet_fee`, `serde_value_to_js_lossless` |
| R2, R4 | `crates/rpc_sdk/src/wallet_sdk.rs` | `derive_child`, `derive_wallet_seed`, `backup_checksum`, `validate_wallet_backup_file` |
| R3 | `crates/crypto_provider/src/lib.rs` | `address_from_public_key` |
| R5–R8 | `wallet-extension/lib/keystore.js` | `validateNewPassphrase`, `validateVault`, `encryptSeed`, `decryptSeed`, `upgradeVault` |
| R5, R9 | `wallet-web/src/lib/vault.js` | `encryptVault`, `clearSensitiveMemory` |
| R6–R8 | `wallet-web/src/App.jsx` | `handleUnlock`, `handleImportBackup` |
| R8–R9 | `wallet-extension/popup/popup.js` | `onVaultAction`, `clearSensitiveMemory` |
| R10 | `wallet-web/src/lib/custody-boundary.js` | `registerCustodyMaterial`, `assertNoCustodyMaterial` |
| R11, R15–R16 | `wallet-extension/lib/reviewed-signing.js` | `snapshotQuote`, `createReviewedSigner`, `submittedId`, `hasAcceptedReceipt` |
| R12–R14, R26 | `crates/rpc_sdk/src/wallet_sdk.rs` | `WalletFeeLimit`, `check_destinations`, `WalletAccount`, `sign`, `validate_offer_quote_for_request` |
| R15, R26 | `crates/wallet_wasm/src/lib.rs` | `wallet_sign_asset_transaction`, `wallet_sign_escrow_transaction`, `wallet_sign_offer_transaction` |
| R17, R22 | `wallet-web/src/lib/rpc-client.js` | `RpcClient`, `setUrl`, `parseRpcJson` |
| R17 | `wallet-extension/lib/rpc-client.js` | `RpcClient` |
| R18 | `wallet-extension/manifest.json` | `permissions`, `web_accessible_resources` |
| R19 | `wallet-extension/background.js` | `onMessage`, `EXTENSION_ID`, `resetAutoLock` |
| R20 | `wallet-extension/lib/address.js` | `parseAddress` |
| R20–R21 | `wallet-web/src/lib/utils.js` | `isValidAddress`, `parsePftToAtomsBigInt`, `parseIssuedAssetAmount` |
| R21–R24 | `wallet-extension/lib/units.js` | `parseDecimalAtoms`, `parseRpcJson`, `stringifyRpcJson`, `normalizeQuoteForWasm`, `parseExactUint64` |
| R27 | `wallet-web/src/lib/shielded-navswap.js` | `orchardIngressBindingActivationHeightFromStatus`, `buildAssetOrchardIngressBurnOperation` |

#### How to check a rule

`scripts/check-wallet-spec-symbols` checks that all 27 rules have source pointers and that each name appears in its file. Use the following additional checks for behavior. Run the suites with the commands in §11.

| Rules | Related tests or inspection |
| --- | --- |
| R1–R4 | SDK `checksummed_recovery_and_isolated_children` and the §11 packaged derivation examples. Inspect `random_master_seed` for the entropy source. |
| R5–R9 | `wallet-web/src/lib/vault.test.js`, `wallet-extension/lib/popup-wallet.test.mjs` and `wallet-extension/lib/security-regression.test.mjs` |
| R10–R16 | `wallet-web/src/lib/custody-boundary.test.js`, `wallet-web/src/lib/signing-boundary.test.js`, extension security regression and SDK wallet tests. Inspect the SDK signature check separately. |
| R17–R20 | `wallet-web/src/lib/rpc-client.test.js` and `wallet-extension/lib/address.test.mjs`. Inspect the manifest and worker for R18–R19, including foreign sender and unknown message branches. |
| R21–R25 | `wallet-extension/lib/units.test.mjs` and `wallet-web/src/lib/wasm-lossless.test.js` |
| R26–R27 | SDK offer tests and `wallet-web/src/lib/shielded-navswap.test.js` |

## 3. Keys and signing bytes

### 3.1 V1 recovery contract

`WalletBackupFile` contains plaintext signing material. For `postfiat-wallet-backup-v2`, serialize schema, algorithm ID `ML-DSA-65`, KDF `sha3-384-domain-truncate32`, derivation domain `postfiat.wallet.seed.v1`, chain ID, account index, role `transparent-spend` and lowercase `child_seed` as a compact JSON tuple for the checksum. The checksum is the first 16 bytes of `H("postfiat.wallet.backup.v2", tuple)` in lowercase hex. Validate before use. The parent `master_seed_hex` belongs only to v1 import. Exporting a child does not grant access to sibling accounts.

For human recovery use `pfseed1-<64 lowercase seed digits>-<16 checksum digits>`. Take the first eight bytes of `H("postfiat.recovery.v1", seed_bytes)` for the suffix. Verify the complete string before extracting vault plaintext. Legacy raw seed input retains the original address mapping below. A checksum detects corruption and supplies no authentication or encryption. See `crates/rpc_sdk/src/wallet_sdk.rs` · `recovery_code`, `backup_checksum`, `derive_child` and `validate_wallet_backup_file`.

Chain IDs must be nonempty, trimmed, free of control characters and at most 256 UTF-8 bytes. The SDK decodes exactly 32 seed bytes and re-encodes lowercase. For the derivation payload, reproduce `serde_json::to_vec` on this ordered tuple as a compact UTF-8 JSON array. Use JSON string escaping, an unquoted decimal `u32` index and no formatting whitespace or trailing newline.

```text
payload  = JSON([derivation_domain,algorithm_id,chain_id,account_index,key_role,master_seed_hex])
key_seed = H(derivation_domain, payload)[0..32]
(pk, sk) = ML-DSA-65.KeyGen_internal(key_seed)
address  = "pf" ‖ lowerhex(H("postfiat.address.v1", pk)[0..20])
```

`wallet_keygen` returns `address`, `public_key_hex` and serialized `backup_json`. The SDK reconstructs the key for signing. Anyone holding that v2 JSON has the account's child seed even though the expanded secret key is absent.

#### Backup JSON records

All three Rust structs reject unknown fields. The list below gives JSON keys in declaration order. Object order is separate from the ordered checksum tuple above. Unless marked otherwise, values are strings.

| Record | Fields and constraints |
| --- | --- |
| `WalletBackupFile` common | `schema, algorithm_id, kdf, derivation_domain, chain_id, account_index` (u32), `key_role`. Use the constants above. |
| `postfiat-wallet-backup-v1` | Read the 32-byte parent from `master_seed_hex` for derivation. Omit `child_seed` and `checksum` or leave them empty. The serializer always skips the parent. |
| `postfiat-wallet-backup-v2` | Parent absent or empty, `child_seed` (64 lowercase hex digits), `checksum` (32 lowercase hex digits). |
| `RootBackup` | `origin` (optional), `profile` (u8), `chain_id, genesis_hex, protocol_version` (u32), `general_hash` (`SHA3-384` or `SHA-384`), `address` (checksummed display form), `entropy` (array of 32 bytes). |
| `EverydayBackup` | `profile` (u8), `scheme, seed` (array of 32 bytes), `public_hex`. |

See `crates/rpc_sdk/src/protocol_requests.rs` · `WalletBackupFile` and `crates/rpc_sdk/src/root_accounts.rs` · `RootBackup`, `display_address`, `EverydayBackup`. Section 3.5 covers role and appointment checks.

### 3.2 Fixed v1 examples

The first row illustrates the difference between recovery and signing.
The recovery input is 32 bytes of `11` in hex. Its signing backup contains
the `7131…9a51` child below. In `derive_wallet_seed`, a validated v2 file
supplies that child directly. A legacy v1 file supplies the parent and
runs `derive_child` once. V2 rejects a nonempty parent field. V1 rejects
nonempty child or checksum fields. Neither checksum prevents deliberate
replacement of the entire file. Compare the resulting address against a
record obtained independently of the import.

These are public test inputs computed with R2–R3 and checked against both committed modules using §11. The first two isolate the chain ID. The last covers a leading-zero input and nonzero index. The public key digest is SHA-256 over the decoded public key bytes.

| Seed byte repeated 32 times | Chain ID / index | `key_seed` | SHA-256(pk) | Address |
| --- | --- | --- | --- | --- |
| `11` | `postfiat-wan-devnet-2` / 0 | `7131ffcbad80ed0393a73ad2711144a824f5254688a731a4231bfbf6f33d9a51` | `65f4ba2872b26342d9d7708f93879f3998c87d124cc8db4c5150a556a23f8506` | `pfaf69d1d173233432bf410b391b09043d9fc5936e` |
| `11` | `postfiat-wan-devnet` / 0 | `fefddba2f7051188cc884f2884cfb374c6d08b0b2b4f5d32ab9c3add1474ec84` | `baf7769fb4775c1839146767b8c3d47241299a10c2ab22991d74d639902613e8` | `pf596ac926b2accc6984056df70595e15a43c46571` |
| `00` | `postfiat-wan-devnet-2` / 1 | `f8de941115f52554be59edd3f66d6d8d9ae021f8dce15edea3ccb44d1731afff` | `d5f4fef1a820f950864c395b76feadbdeaa2d897f42dcfb43d82d09d1b7b8777` | `pf9a7ac2297c1cce68ef3bd9639ab3432f0fe62baa` |

The first address displays as `pfaf69D1D173233432Bf410b391B09043d9Fc5936E` in the popup.

### 3.3 Signature profile and verification

The reference is [NIST FIPS 204 Final, 13 August 2024](https://csrc.nist.gov/pubs/fips/204/final), Algorithms 2 and 3 in the [published standard](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.204.pdf). The August 2023 draft is excluded. NIST lists potential updates dated 31 July 2026. This pin does not assert that every proposed correction is incorporated or that a module is FIPS validated.

| Algorithm | Public / secret / signature bytes | Implementation |
| --- | --- | --- |
| ML-DSA-65 | 1,952 / 4,032 / 3,309 | `third_party/fips204/src/lib.rs` |
| ML-DSA-87 | 2,592 / 4,896 / 4,627 | `third_party/fips204/src/lib.rs` |
| SLH-DSA-SHA2-256s | 64 / 128 / 29,792 | [FIPS 205 Final](https://csrc.nist.gov/pubs/fips/205/final), `third_party/fips205/src/lib.rs` |

The provider uses the workspace **`fips204` 0.4.6** fork. A second registry 0.4.6 entry supplies the provider's test reference. The root profile enables the patched **`fips205` 0.5.0**. These are the algorithm implementations behind the provider names.

The lockfile also lists `fips203` 0.4.3. A package-name search of the same lockfile finds no `ml-dsa`, `slh-dsa`, `argon2` or `pbkdf2` package. The mnemonic loop is local Rust (§3.4). The vault uses bundled JavaScript Argon2id and Web Crypto AES-GCM (§4).

**Pure, hedged ML-DSA.** Normal signing selects `try_sign(message, context)`. `OsRng` fills a fresh 32-byte `rnd` and propagates failure. Seed-based key generation is reproducible. The separate seeded signature interface supports deterministic fixtures. The wallet does not select HashML-DSA by hashing a transaction ID first.

The pure interface frames `M′ = 0x00 ‖ u8(len(ctx)) ‖ ctx ‖ M`. Context length is in bytes, maximum 255. The library absorbs `tr` followed by this frame. Supply the application context once through the API. SLH root signing also selects pure, hedged mode with `try_sign(message, context, true)`.

Let `T` be ASCII `postfiat-l1-v2/tx/v1` and `E(e)` be ASCII `postfiat.account.everyday.v1/` followed immediately by the eight-byte unsigned big-endian epoch. `L` denotes the lane's existing context bytes.

| Signing path | Native `ctx` and message | Check before returning |
| --- | --- | --- |
| SDK transfer, payment v2, asset, escrow, NFT, offer | Legacy `T` or appointed `E(e)` over typed signing bytes. Appointed transactions carry intent including epoch and chain hash. | Sign then verify with the same key, context and message. `crates/rpc_sdk/src/wallet_sdk.rs` and R14. |
| Root control / everyday consent | Root uses `T` over unsigned asset signing bytes. Consent uses `postfiat.account.appointment.consent.v1`. | Control construction verifies consent. Root signing returns the resulting witness without a second root verification. `crates/rpc_sdk/src/root_accounts.rs` |
| Dedicated Option D account wrappers | `E(e)` over typed signing bytes via `sign_account_input`. | Checks scheme, source, epoch and destinations. This branch calls `signature::sign` directly. `crates/rpc_sdk/src/root_accounts.rs` |
| Owned deposit / v3 transfer / v3 unwrap | `L` is `postfiat-l1-v2/owned-deposit/v1`, `postfiat-l1-v2/owned-transfer/v3` or `postfiat-l1-v2/owned-unwrap/v3`. Appointed context is `E(e) ‖ L`. | SDK account signing verifies. Root deposit cosign verifies the everyday signature before root approval. Dedicated Option D orders sign directly. `crates/types/src/fastswap_types.rs`, `crates/execution/src/owned_transfer_recovery.rs`, `crates/rpc_sdk/src/fastswap_signing.rs`, `crates/rpc_sdk/src/wallet_sdk.rs`, `crates/rpc_sdk/src/root_accounts.rs` |
| Legacy WASM owned v2 / swap intent | `postfiat-l1-v2/owned-transfer/v2`, `postfiat-l1-v2/owned-unwrap/v2` or `postfiat.pftl_swap.intent.v1` | Direct signing without self-verification. The native SDK v2 order functions do verify. `crates/wallet_wasm/src/lib.rs`, `crates/rpc_sdk/src/wallet_sdk.rs` |
| Message and NFT envelopes | Option D message binding and envelope use empty `ctx` with domain-prefixed messages (§3.6). V1 NFT envelopes additionally use the envelope domain as `ctx`. | Both verify before return. `crates/wallet_wasm/src/root_account_signing.rs`, `crates/wallet_wasm/src/nft_signing.rs` |
| Identity and credential proofs | Identity dual binding uses `postfiat-l1-v2/identity-set-binding/v1` in the preimage and context. Rotation, controller link, self-unlink and delegated acceptance use their respective domain constants as contexts. | Dual binding self-verifies. The four individual proof constructors sign directly. `crates/wallet_wasm/src/identity_signing.rs`, `crates/wallet_wasm/src/pillar78_builders.rs` |

**Known answers and negative tests.** Provider ACVP key generation checks 25 cases per ML-DSA parameter set. External pure verification checks 15 per set, including invalid signatures. The deterministic external generation subset checks five ML-DSA-87 cases. Zero signing randomness in that fixture is a test choice. Wrong lengths, contexts, cross-scheme confusion, registry-reference comparisons and mutated signatures are covered separately. SLH tests check 14 external verification and ten key-generation cases per tested 256s variant plus hedged message/context/scheme binding. These host tests do not establish packaged-browser ACVP parity.

Wallet tests pin private intent field order and owned-order length encoding, exercise NFT tampering and lock checks, and cover identity rotation, fee builders and credential acceptance. SDK tests cover owned transfer and unwrap, foreign chains, live recovery capabilities and tampered acknowledgments. The Rust CI workspace step has explicit exclusions.

### 3.4 English BIP-39 derivation

**Mnemonic validation.** The unified path uses `bip39_seed64_from_nfkd`. Option D uses `inputs` in `crates/rpc_sdk/src/root_accounts/phrase.rs`, shared with `postfiat-root-account`, which applies the same steps. `bip39` 2.2.2 uses the English parser with zeroization enabled and `unicode-normalization` 0.1.26 supplies NFKD.

1. NFKD-normalize both inputs in Rust. Split the phrase on whitespace, require exactly 24 English words with 256 entropy bits and eight checksum bits and cap the normalized passphrase at 4,096 UTF-8 bytes. Join words with one space and lowercase the phrase. `Mnemonic::parse_in_normalized(English, …)` rejects unknown words and a bad SHA-256 checksum before stretching.
2. Run the local PBKDF2-HMAC-SHA-512 implementation for 2,048 rounds with the canonical phrase as password and UTF-8 `"mnemonic" ‖ normalized_passphrase` as salt. XOR the chain for block index `00000001` to obtain 64 bytes. Empty passphrase is valid. A different passphrase changes the derived identity.
3. For `postfiat-unified-bip39-kdf-v2`, validate the network frame. Derive 32 bytes with HKDF-SHA-384, the existing unified salt and the framed role `postfiat/ML-DSA-65/hardened/v2`, chain binding, account and address indices. Reject indices ≥ 2³¹ and set bit 31 in both big-endian indices. Apply §3.1 to that account input. See `crates/wallet_wasm/src/unified_kdf.rs` · `hardened_signing_child`.
4. For Option D use `root_wallet_keygen_from_mnemonic` and the same entropy check. Use separate `postfiat/SLH-DSA-root/hardened/v2` and `postfiat/ML-DSA-87/hardened/v2` roles at hardened key index zero. The raw Option D interface takes two distinct 32-byte inputs. Length alone cannot establish randomness.

Literature reference [3], [Generating the mnemonic and From mnemonic to seed](https://bips.dev/39/#generating-the-mnemonic), defines the 256/8/264/24 row and PBKDF2. The minimum is local policy. Literature reference [2], [CKDpriv, hardened indices](https://bips.dev/32/#private-parent-key--private-child-key), motivates secret-only derivation. This HKDF scheme has no BIP-32 public child operation. Literature reference [4], FIPS 204 Algorithms 1 and 6, covers ML-DSA key generation from 32 bytes.

**Exact signing inputs.** In `derive_role_key_bytes`, and for Option D in
the SDK's `child_key`, let `F(x)` be the
four-byte big-endian byte length followed by x. For chain-bound signing
roles the HKDF salt is the literal `postfiat/unified-bip39-kdf/v1/hkdf-salt`.
The v1 label in the salt is intentional. For account i and key index j,
use the following expansion input.

```text
F(role) ‖ F("chain-bound") ‖ F(chain_id) ‖ F(BE32(i + 2^31)) ‖ F(BE32(j + 2^31))
```

For the transparent path, the 32-byte output becomes the master input to
§3.1 with **the original i** as its account index. The unified preview
validates the genesis frame, but the transparent HKDF input contains the
chain ID alone as its network identifier. A matching address cannot
authenticate a genesis hash. Option D sets j to zero before hardening for
both roles. A single phrase and passphrase can reproduce both roles, so
storing the resulting files separately leaves that common recovery secret.

**Public v2 test vector.** Use the word `abandon` 23 times followed by `art`, with single spaces, passphrase `TREZOR`, chain `postfiat-devnet-2`, genesis byte `01` repeated 48 times and both indices zero. The packaged preview returns address `pfa736f868cb80868ffd6dbcfb2b1fdf7aeb676b66` and Nostr public key `473e5f29edcdc870cf326131515ad65ebc9207e2ba7a64178ce9c48610e63d6a`. Section 11 checks both. Never fund a public example.

**Recovery compatibility.** A v2 mnemonic derives a different signing address from the historical v1 mnemonic path. Preserve the original version and verify the address before migration. Short phrases are rejected. Existing raw seed and v1 signing backup imports use the original account mapping. See `unified_bip39_kdf_enforces_strength_and_matches_strong_golden_vector` and `option_d_enforces_mnemonic_entropy_and_separates_roles`.

Rust uses `Zeroizing` for normalized phrases, passphrases, HMAC pads, KDF outputs, serialized seed material and owned Option D inputs. `RootBackup`, `EverydayBackup` and `WalletBackupFile` erase their secrets on drop. User-held copies and JavaScript strings remain sensitive.

### 3.5 Option D authority and recovery

The Rust module is feature-gated. The release script enables the feature for both browser targets.

1. `root_wallet_keygen` accepts separate 32-byte root entropy and everyday seed inputs. The wrapper selects SHA3-384, parses a 48-byte genesis and validates a nonempty chain ID of at most 64 bytes without ASCII controls and a nonzero protocol version. It returns both public keys, address forms and both secret backup JSON strings.
2. Root profile 1 uses HKDF-SHA-384 with salt `postfiat.root-backup.v1` and info `SLH-DSA-SHA2-256s`. Split 96 output bytes into `SK.seed`, `SK.prf` and `PK.seed`. Hash `"postfiat.address.v2" ‖ 00 ‖ ROOT.algorithm_id ‖ 00 ‖ pk` with the selected chain hash. Encode the first 32 bytes as `pf` plus 64 lowercase hex digits. Root restore checks profile, hash, chain, genesis, version and rederived address.
3. The default everyday backup records profile, scheme, seed and public hex. It derives ML-DSA-87 independently. The SDK also recognizes a built SLH-DSA-SHAKE-256s successor. ML-DSA-87 is eligible before retirement. Once it retires, a first appointment or replacement requires an effective SHAKE successor schedule and build support. If the schedule starts later than retirement, neither scheme can be appointed in the gap (`LedgerState::allows_appointment`, `crates/execution/src/root_accounts.rs` · `apply_control`).
4. `root_wallet_appoint_everyday` signs initial consent at epoch 0 and a root control with sequence 1. The SDK maps initial and replacement controls to `AppointEverydayKey` and `ReplaceEverydayKey`. Execution checks the prior epoch, eligible scheme, key ownership and consent, then advances the epoch. Replacement supersedes the old key for new authorization. Existing certified effects can retain historical bindings.
5. The transfer quote wrapper matches `from/to/amount` and checks the fee. Fields wrappers cover transfer, payment v2, asset and offer. The generic everyday dispatcher also handles escrow, NFT, swap legs and FastPay families. It rejects root controls in the asset branch. An everyday backup alone supplies no trusted live appointment or network pin.

**After root rotation.** The original public key still forms the address.
The SDK's `RootBackup::accept_rotation` creates a profile-2 backup with
the original key and a new signing secret. Check `RootAuthority::active_root`
and the finalized epoch before choosing a backup. Restoring an old root
can reproduce the right address while failing to authorize a new control.
The [signature specification](signatures-multischeme-v1.md) gives the
countersignature and retirement rules. The screen API exposes neither
root rotation nor a control for a lost signing root.

The SDK tests hash/epoch mismatch and fixes root entropy `00 01 … 1f` to a public key and two addresses, one per hash. For SHA3-384 the address is `pfa16c83e4e57c2ea39e67992eff78323c42635f687eaf2746cd260970baa5415e`.

### 3.6 Message keys and shielded addresses

`wallet_derive_c1_message_key_seed` exposes a C1 X-Wing message-key **seed**. HKDF-SHA-256 uses 32 bytes of master entropy, chain ID bytes as salt, `postfiat-l1-v2/message-key/v1` as info and 32 output bytes. The root-backup route checks profile, chain and derived address. The direct entropy route has no backup to check. For `10` repeated 32 times and `postfiat-devnet-2` the C1 test expects `430e4662271619e3e43878bddafd267013540a0e72aec34a4eeb1225af12199a` and rejects a mismatched chain.

For the next two messages, `F(x) = u32be(byte_length(x)) ‖ x`. Both use ML-DSA-87 with empty FIPS context and self-verification.

- **Binding.** Sign `"postfiat-l1-v2/message-key-bind/v1" ‖ 00 ‖ F(chain_id) ‖ F(account) ‖ xwing_pk ‖ SHA256(xwing_pk) ‖ u64be(created_at_unix_ms) ‖ u32be(key_epoch) ‖ u64be(sender_key_epoch)`. Require a canonical root address, positive epochs and 1,216 public-key bytes. This length check does not perform X-Wing encapsulation.
- **Envelope.** Sign `"postfiat-l1-v2/message-envelope/v1" ‖ 00 ‖ u32be(1) ‖ F(header) ‖ F(encryption_header) ‖ F(body)`. Inspect the original protobuf header bytes. Require a canonical sender and positive signing epoch. A nonzero header epoch must agree. Zero or absence does not trigger that comparison.

The protocol assigns algorithm 2 and sender epoch fields 10 (binding) and 17 (header). JS and Python append a positive binding epoch, preserving the zero-epoch legacy encoding. Tests cover round trips, zero epoch, wrong key width, legacy address and header epoch mismatch.

The address codecs enforce the [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final) §7.2 modulus check on shielded address encode and decode. The 1,568-byte ML-KEM-1024 encapsulation key contains 1,024 packed 12-bit coefficients in the first 1,536 bytes. Each must be below 3,329. The trailing 32-byte `rho` is unrestricted. This is separate from X-Wing binding. Rust covers both coefficient slots at multiple offsets. Packaged WASM accepts 3,328, rejects 3,329 even with a recomputed address checksum and allows changed `rho`.

## 4. Storage, import and unlock

**Three different objects carry recovery material.** A recovery code holds a master seed. The SDK signing backup contains one account seed and metadata. The encrypted vault stores the master seed with authenticated metadata.

| Property | Web | Extension |
| --- | --- | --- |
| Storage | IndexedDB `postfiat-wallet`, stores `vaults` and `settings`, default account `default` | `chrome.storage.local` keys `wallet_encrypted` and `wallet_metadata` |
| Export | `{vault, metadata, exported_at}` | `{blob, metadata}` |
| New blob | v2 header and Base64 `ciphertext` | Same v2 blob |
| New metadata | `address`, `public_key_hex`, `chain_id`, `created_at` | `address`, `accountIndex`, `chainId` |
| V1 unlock candidates in order | Configured chain, legacy chain, recorded `chain_id` | Recorded `chainId`, legacy chain, current chain |
| Evidence | `wallet-web/src/lib/vault.js` and `wallet-web/src/App.jsx` · `handleUnlock` | `wallet-extension/lib/keystore.js` and `wallet-extension/popup/popup.js` · `unlockBtn` |

**Create or restore from a recovery code or legacy hex.** Web lowercases trimmed input and asks the user to check the derived address. The popup trims and requires lowercase. Both create flows require a seed preview and saved-seed acknowledgement. A prechecked popup box without a pending seed is reset. The original chain and index are required to reproduce an address.

**Import a file.** Both clients limit files to 16 KiB before reading JSON. They check the KDF fields and require canonical Base64 for the 16-byte salt, 12-byte IV and 80-byte ciphertext with tag. Web stages `pendingRestore` and saves the verified domain and derived public key on success. The popup validates the optional chain ID, keeps only known fields and requires confirmation to replace a wallet. Both validate the address and account index before reopening. An omitted metadata index defaults to zero. V1 can recover the domain by matching the derived address. V2 requires a match on the authenticated domain alone. Neither client saves a staged replacement until unlock and address verification succeed (`wallet-extension/lib/vault-format.js`, `wallet-extension/lib/keystore.js` · `KeyStore.reopen`, `wallet-web/src/lib/vault.js` · `readVaultBackup` and `reopenVault`).

**Network selection.** Web defaults to `postfiat-wan-devnet-2` and genesis `ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9`, overridable by environment. Protocol is 1. Unlock preserves a legacy address but the web review API still pins the configured network. Signing on the old domain requires a matching configuration. The popup uses the same current defaults independently of RPC status. Other domains require a separately pinned 96-lowercase-hex genesis. Local unlock reuses a pin only for the matching recorded domain. File import omits `genesisHash` from clean metadata, so an imported legacy wallet needs a fresh pin.

### 4.1 Vault v2

Serialize the following header as UTF-8 using compact `JSON.stringify` in the displayed property order, regardless of file key order. Replace placeholders with actual values. The blob adds a single `ciphertext` field to this object.

```json
{"version":2,"kdf":"argon2id","v":19,"m":65536,"t":3,"p":4,"dkLen":32,"chain_id":"<domain>","account_index":0,"address":"<address>","salt":"<base64>","iv":"<base64>"}
```

- `version` identifies the envelope. `v` identifies Argon2 version 0x13. Memory `m` is in KiB, `t` counts passes, `p` counts lanes and `dkLen` is in bytes. Floors and ceilings coincide with the values above. Reject missing, extra, mistyped or unsupported fields before allocating the memory matrix.
- Both UIs bind the signing domain, unsigned 32-bit account index and address. The popup maps `chainId` and `accountIndex` to the common header. The low-level seed-only API uses three nulls when no account was supplied. UI unlock requires the stored identity to agree with the header. Timestamps, optional genesis pins and other outer metadata are outside the header.
- Encode the password with `TextEncoder` (UTF-8, no normalization). Use the decoded salt and the header as Argon2id associated data X. The optional secret K is empty. Import the result as a non-extractable AES-256-GCM key. Encrypt the 64 UTF-8 seed hex digits with the decoded IV and the same header as GCM additional data. Append the 16-byte tag to the ciphertext. Encode salt, IV and the resulting 80 bytes with standard padded Base64.
- Web passphrase changes require an unlocked seed and generate fresh v2 encryption. Existing exported files keep their original password and KDF. Export a new backup after migration.

### 4.2 Legacy reads and lifetime

V1 uses Web Crypto PBKDF2-HMAC-SHA-256 and AES-256-GCM without additional data. The original fields are `salt`, `iv`, `ciphertext` and an optional numeric `iterations`. Readers also accept explicit `version: 1` and `kdf: "pbkdf2"`. Web uses 310,000. Extension accepts 100,000 or 310,000. Only when the count is absent does the extension try 100,000 and then 310,000 on an authentication error to recover older stripped imports. Explicit null or unsupported counts fail. V2 authentication failure ends the attempt.

Web defaults to 15 minutes idle. A lease suppresses idle locking until the last release starts a fresh interval. The worker's timer only clears its own state. Reopening a popup requires unlocking again. Failed popup account reads show `Unavailable` or `?` and failed history reads differ from an empty history.

### 4.3 Recovery and vault migration

Restoring an address, unlocking local storage and authorizing a transaction
are separate operations. A correct password proves only that a ciphertext
can be opened with that input.

| Input | Result to check before use | Implementation |
| --- | --- | --- |
| Existing web vault | Check the address and signing chain against an independent record. | `wallet-web/src/App.jsx` · `handleUnlock` and `wallet-web/src/lib/vault.js` · `saveVault` |
| Existing extension vault | Recover the matching domain before persisting the verified replacement. | `wallet-extension/lib/keystore.js` · `KeyStore.reopen` and `upgradeVault` |
| English mnemonic and passphrase | Confirm the intended derivation version and index. A different passphrase can yield a valid but unintended account. | `crates/wallet_wasm/src/unified_kdf.rs` · `bip39_seed64_from_nfkd`, `hardened_signing_child` and `derive_unified_public_preview`. |
| Appointed everyday key | Check its current appointment, epoch and limits against authenticated chain state before review. | `crates/wallet_wasm/src/root_account_signing.rs` · `root_wallet_appoint_everyday` and `root_wallet_sign_everyday_tx`. An everyday key cannot recover its root. |

The historical v1 mnemonic labels remain in compatibility vectors. Record the KDF version with the recovery information. Expansion of a short input cannot provide additional independent entropy.

#### Automatic upgrade on unlock

1. Authenticate the stored record or staged backup. Derive the address at its account index and find the matching domain. Stop on mismatch.
2. For v1, re-encrypt the recovered seed with the same password, including older short passwords. Reopen the in-memory v2 candidate and require exact seed equality before writing. A v2 unlock skips re-encryption.
3. Commit the replacement only after verification. Local web migration checks the prior ciphertext in the IndexedDB write transaction. The popup rechecks local storage before saving the blob and metadata together. Chrome storage has no atomic compare-and-swap. A failed authentication or candidate check leaves the previous record untouched. Keep an independent recovery copy.

For signing, compare the reviewed recipient, asset, amount, fee ceiling, domain and sequence with the signing input. See §10 for the limits of this check.

## 5. From review to submission

For a native transfer, follow one ID through three checks in
`wallet-extension/lib/reviewed-signing.js`.

1. **Before signing**, bind the review to the request and configured network.
   For example, `1.000001` PFT means 1,000,001 atoms. A quote for 1,000,000
   fails the amount comparison even if the address and fee are correct.
2. **After signing**, compute `wallet_transaction_id` locally over the signed
   transaction. `submittedId` throws if the submission returns another ID.
3. **On confirmation**, `hasAcceptedReceipt` requires that same ID,
   `accepted === true` and the transfer code `accepted`. A timeout or
   mismatched reply leaves the outcome unresolved. Reconcile the original
   ID and account sequence before constructing another payment.

These checks catch specific substitutions. They still rely on the serving
origin for the review code and the RPC source for chain state.

For web account Send, require the canonical v1 address. The popup also recognizes an exact checksum through `parseAddress`. For published FastPay recipient keys use §5.2.

### 5.1 Fees, intent and receipts

`snapshotQuote` clones the result, recursively freezes it and registers the clone in a `WeakSet`. The synchronous signer requires membership, exact chain ID, the configured lowercase 96-hex genesis and protocol 1. This protects against mutation and accidental re-quoting. Membership alone cannot establish that a human saw the quote. The general confirmation helper shows exact operation or amount, fee and network. The terminal helper requires an interactive affirmative answer.

**Fee policy.** `WalletFeeLimit::default()` rejects values above 100,000 native atoms (0.1 PFT), including 100,001 and `u64::MAX`. Equality passes the cap. Nonzero checks are separate. SDK `*_with_fee_limit` callers can supply a different `u64` limit. The RPC SDK CLI defaults to the same ceiling and accepts one explicit `--max-signed-fee-atoms`, rejecting duplicate or malformed values.

| Fee-bearing path | Coverage |
| --- | --- |
| V1 account and swap | WASM checks quote minimum or explicit fee and private-primary maximum fee. The SDK also caps both atomic-swap legs and each FastSwap party's burn. `crates/wallet_wasm/src/lib.rs`, `crates/wallet_wasm/src/b23_signing.rs`, `crates/wallet_wasm/src/nft_signing.rs`, `crates/rpc_sdk/src/atomic_swap_wallet.rs`, `crates/rpc_sdk/src/fastswap_signing.rs` |
| Deposits and owned orders | SDK FastLane and owned deposits, v2/v3 orders and direct WASM v2 transfer/unwrap apply limits. Web deposit sets one atom locally. `crates/rpc_sdk/src/fastswap_signing.rs`, `crates/rpc_sdk/src/wallet_sdk.rs`, `crates/wallet_wasm/src/lib.rs`, `wallet-web/src/lib/tx-builder.js` |
| Option D | Dedicated appointment, transfer, payment, asset, offer, deposit/cosign and FastPay wrappers call the cap. The generic `root_wallet_sign_everyday_tx` passes unsigned JSON to family dispatch. The direct account and order branches have no equivalent blanket cap. Deposit delegates to the capped SDK. `crates/wallet_wasm/src/root_account_signing.rs`, `crates/rpc_sdk/src/root_accounts.rs` |

#### Quote binding by entry point

| Entry point | Inputs | What the signer or reviewer checks | Finding or source |
| --- | --- | --- | --- |
| Web and popup transfers | Registered snapshot and request | Match network, destination and exact amount. Require `sender_meets_reserve_after_transfer === true`. Web discards stale review versions and spaces Send confirmations by three seconds. Popup rechecks the retained review. | `createReviewedSigner`, W21–W22 |
| Transfer WASM and SDK | Backup and intent or explicit fields | WASM rejects unknown intent fields and binds `from` to the derived address. Explicit fields need no quote. SDK request path checks requested sequence and refuses memo fields. CLI checks response ID. | W8 |
| Key publication and payment | Self-transfer or normalized quote | Publish with one atom and require acceptance. Use the quote sequence. Encode memo type, format and data as UTF-8 hex subject to 64, 64 and 256 byte limits. | W27 |
| Asset, escrow and offer screens | Source and reviewed operation | Compare sorted keys and canonical decimal forms of selected unsigned fields. Refuse explicit false reserve flags. Check any escrow template sequence. Serialize fields for the fields exports. Issued Send reuses the review. | `createReviewedSigner`, W21 |
| Asset and escrow WASM quotes | Backup, quote and originating request JSON | Check kind, method, ID, caller and wallet source, chain, optional sequence and typed operation equality. Reject recursive duplicate keys including inside `operation_json` and loss of fields on round trip. Allow recognized omitted defaults. Fields exports restrict top-level keys. | R15, W24 |
| Offer quote API | Backup, quote and mandatory request | Apply R26 with JSON value and type equality. Omitted `offer_create.expiration_height` defaults to integer zero. Reject typed field loss. Browser fields path compares the serialized signed operation. Submit `signed_offer_transaction_json`. | `validate_offer_quote_for_request` |
| Private-primary review | Request and route quote | Compare direction, quote, output mode, policy, expiry, NAV epoch, input, fee ceiling and minimum output for the route. | W16 |
| Withdrawal, NAV and bridge | Operation and receipt | Require burn and NAV acceptance. Ethereum requires matching hash, block presence and status `0x1`. Bridge completion requires `accepted` and `ACCEPTED`. | W16 |

**Submission.** Web transfer and payment v2 require finality RPCs. Asset and escrow prefer finality with plain method fallback when unavailable. Offer uses plain submit. Web accepts only an ID-matching inline or hot receipt, otherwise polling at two-second intervals against a 30-second deadline checked before each iteration. An in-flight call can outlast it. Timeout returns `accepted: null`. A certificate, round flag or confirmation field alone cannot produce success. Popup plain transfer polls up to 15 times at two-second intervals. Both require `accepted === true`, matching local ID and code `accepted` for an account success.

### 5.2 FastPay committee and recovery

- **Recipient and order review.** Self-send uses the local key. A different account requires a published 3,904-hex key whose R3 address matches. Direct even-length hex of at least 128 digits bypasses account lookup. Deposit review binds network, source, both owner keys, amount and fee. Order review checks domain, recovery capability identity, fee, destination and amount. Transfer also restricts output count, asset and change owner.
- **Committee.** `fastPayValidatorContext` requires 4–128 distinct validators, exact advertised count and quorum `floor(2n/3)+1`. Six need five. Reject empty or untrimmed IDs, malformed hex and duplicate IDs or case-normalized keys. When a domain is present, require a 96-lowercase-hex registry ID. Apply verification rechecks map size and quorum, counts distinct valid signatures and compares domain, epoch, lock and certificate digest plus agreement on order and terminal-state digests. See §10 for roster trust.
- **Option D orders.** Deposit signing and root cosigning are separate. For ordinary v3 transfer and unwrap a missing owner epoch is populated. Cancellation can use a later signer epoch than the original lock. The dispatcher calculates an empty lock ID and checks the resulting lock and epoch. Host tests cover deposit, transfer, unwrap and cancellation.
- **Recovery.** Web checks committee and status heights before choosing legacy reveal/decision tags 6/7 or compact 9/10 at the next-height activation. Conflicting sides of the activation boundary leave recovery pending. Root-profile caps change from 7 validators/16 inputs to 25/64 at compact activation, separately from the JS roster bounds. Cancellation can seek a later attesting committee. Already confirmed/cancelled status returns without a new filing.
- **Filing versus confirmation.** The SDK validates committee and domain, lowercases collected signature text, sorts responses and selects a distinct verifying quorum for a reveal or cancellation. Confirmation of an already revealed order accepts a root-profile decision without cancel attestations. Both WASM encoders default to legacy when the compact argument is omitted. Web checks the operation form, local filing ID and specific receipt code.
- **Evidence.** Host tests exercise both encoders. JS tests cover rotation, rejection, boundary disagreement and missing wrappers. The packaged test checks export presence and legacy/compact confirmation serialization with synthetic data. It supplies no ledger proof.

### 5.3 Orchard client checks

**Delivery.** The native transfer's optional `orchard_deposit_binding` and an Asset-Orchard burn's `orchard_delivery` are different fields. Ordinary SDK transfers leave the former absent. Status reports the root delivery hash, effective deposit-binding activation and current activation state. The SDK validates the status fields.

1. Resolve the **next** height from supplied status, readiness, preflight and explicit inputs. Reject inconsistent activation heights, flags or block context. A root delivery hash requires binding independently of height. Browser computation supports SHA3-384 and refuses SHA-384. With no specified deposit-binding state the merge returns inactive for next height.
2. Before activation omit delivery and reject a supplied digest. When active, compute `H("postfiat.account.orchard.delivery.v1", JSON([pool_id,asset_id,amount,output_commitment,encrypted_output,opening]))` locally before signing. Require pool `asset-orchard-v1`, normalized 96-hex asset, positive safe-integer atoms, lowercase 64-hex commitment and lowercase even hex ciphertext beginning with `PFAOENC1` bytes. Opening is null or the ordered five-field object in step 3. Reject disagreement with preflight or signed burn on payload construction.
3. The separate **ingress** activation setting governs disclosure. When configured, require `g_d`, `pk_d`, `rho`, `psi` and `rcm` as 64 lowercase hex digits each. Reject reused seed or recipient pair against available history. The local prover also remembers pairs per instance. The shielded-material guard permits matching ingress containers and top-level preflight openings on their respective routes. The custody guard remains active.
4. With no root hash, the proxy distinguishes an explicitly null activation height from an omitted field. It refuses the latter to avoid building an unbound burn against mixed-version status. Tests compare the activation boundary with a Rust digest. The proxy checks preflight shape and digest and compares the submitted burn with delivery data. The browser helper test exercises preflight through real WASM and rejects tampering. This evidence covers helper integration, without establishing a live screen-to-ledger transfer.

**Circuit selection.** Swap/private egress switch from v4/v2 to v5/v3 when `block_height + 1` reaches sound-circuit activation. Readiness needs chain context and consistent prover generation and IDs. Capabilities supply missing chain status when neither caller nor prover provides it. Standalone verifiers prefer explicit IDs, derive from cutover context when available and skip ID comparison without either. CLI `shield_batch_swap --swap-file` validates bounded local input with a batch file and requires block height for Asset-Orchard format.

## 6. Browser and service boundaries

**Web.** The production build injects a CSP meta element. Preview sends the policy as a header. The Vite development server omits it. The policy permits same-origin scripts with WASM evaluation and restricts connections to self, WSS and named loopback endpoints. These controls leave the serving origin trusted. RPC calls can make up to three attempts, so timeout alone cannot establish whether a submission was processed.

The custody guard checks names and registered seed/backup content, including nested JSON. Its limits are depth 64 and 1,048,576 string units for JSON inspection. Registration follows unlock and is cleared on lock. In addition to RPC, the guarded HTTP paths include `wallet-web/src/lib/swap-server.js`, `wallet-web/src/lib/bridge-relay.js`, `wallet-web/src/lib/pnok-fix.js`, `wallet-web/src/lib/navcoin-export-relay.js` and `wallet-web/src/lib/navcoin-return-relay.js`. This is a check at specific call sites.

**Extension.** The popup initializes the bundled module with `initSync`. Its CSP allows self and WASM evaluation and disables objects. The worker rejects foreign sender IDs and unknown messages. The popup ignores the returned lock state for access and clears its own secret references independently. Settings default to an unencrypted loopback WebSocket endpoint. Endpoint changes refresh height (`wallet-extension/popup/popup.js`, `wallet-extension/lib/keystore.js`, R18–R19).

**Manifest and worker contract.** Request only `storage`. Declare no host permissions, content scripts or external connection entry. Expose the packaged JS and WASM resources to `chrome-extension://*/*`. Accept `unlock` with a nonempty address string, `lock`, `getState` and `poke` from the same extension. The worker needs only the address and lock state.

## 7. Exact amounts and transport

The largest native `u64` amount is 18,446,744,073,709.551615 PFT. The 100-billion-PFT target is 100,000,000,000,000,000 atoms. Plain JS numbers cease to represent every atom after 9,007,199,254.740991 PFT.

**Text → atoms.** Native entry trims surrounding whitespace and accepts unsigned decimal digits, optionally with a nonempty fraction, or a leading point followed by digits. Right-pad the fraction to six places, combine as an integer and enforce `u64`. The Send helpers return `0n` on failure and Send requires a positive amount. Issued Send constructs `{operation:"issued_payment", from, to, issuer, asset_id, amount}` and reviews the operation's recipient and precision-scaled amount. Missing precision blocks signing and leaves balances labeled in atoms.

| Input | Outcome |
| --- | --- |
| `01.000001` PFT | 1,000,001 atoms |
| `.5` PFT | 500,000 atoms |
| `1.2345675`, `0.0000005`, `1.0000000` | Refused, including excess trailing zero |
| `1.`, `-1`, `1e3`, `1,000` | Refused without silently rewriting input |
| `9007199254.740993` PFT | 9,007,199,254,740,993 atoms, exact |
| `18446744073709.551616` PFT | Refused, one atom beyond `MAX_U64` |
| `1.23` at precision 2 | 123 atoms. The browser scenario checks the reviewed and signed values and quote count. |

**Display and history.** Activity formats issued amounts with the applicable precision. A positive safe block height yields “Indexed” for a nonfailed history row because there is no local signed envelope to compare. Home skips invalid precision in valuations. NAV list and detail use asset precision for balances.

**Bridge and NAV.** The USDC parser uses six decimals and a uint256 bound. NAV primary entry refuses a leading point or redundant leading zero. Private NAV defaults to a maximum of 1,000,000 atoms and checks both quote ID and idempotency key on signing, submission and polling.

**Transport.** For `9007199254740993`, plain `JSON.parse` returns `9007199254740992`. R22 returns the string `"9007199254740993"`, R23 writes the exact numeric token and R25 returns `9007199254740993n`. A JS number already rounded before entry cannot recover lost digits. The converter defines writable, enumerable and configurable own properties.

**Narrower limits.** Holder `trust_set` uses a positive safe-integer limit, `authorized: false`, `frozen: false` and `reserve_paid: 10`. Orchard ingress also requires positive safe integers and rejects integer prefixes followed by junk. FastPay recovery bounds its heights. Deposit checks the next sequence but computes `Number(capabilities.block_height) + 100` without the same local check. Order nonces use `Date.now() * 1000` plus the attempt index on legacy retries.

## 8. Academic Conformance & Intentional Design Divergences

The standards address different layers. Their conformance questions are distinct from application authorization and backup portability. The trade-offs below explain what the current design buys and what remains exposed.

### 8.1 FIPS 204 — primitive versus authorization

The Final profile, context frame, randomized signing and known answers are specified in §3.3. The wallet can authenticate the bytes it signed even when a caller supplied the wrong economic terms. Fee policy, request matching, network selection and receipt identity therefore need separate evidence (R11–R16, R26). Neither NIST's signature algorithm nor a successful self-check establishes informed review. W5, W8 and W24 identify entry points with weaker caller guarantees. W29 tracks verification and artifact integrity.

**Secret lifetime.** The SDK wipes the parsed backup seed on drop and redacts debugging output. The decoded seed, canonical hex, JSON payload, hash and derived 32-byte signing seed use `Zeroizing`. Provider private vectors and signing key arrays also use wiping wrappers. V1 WASM seed and backup inputs use owned strings wrapped directly or by `parse_browser_backup`. Random bytes and their hex encoding are wrapped. Root and everyday backup structures wipe their secret fields, but several Option D exports still take borrowed strings. Neither JS strings, every temporary copy nor the browser's native KDF working memory has a demonstrated wipe guarantee.

### 8.2 RFC 9106 — password stretching

Both clients use the [RFC 9106 §4 second recommended profile](https://www.rfc-editor.org/rfc/rfc9106.html#section-4) for memory-constrained environments. A dedicated module worker schedules four lanes serially without shared memory. Node runs the same bundled `@noble/hashes` 2.4.0 implementation directly. Rebuild the MIT-licensed subset with `node wallet-web/scripts/bundle-vault-argon2.mjs` after `npm ci` in both `wallet-proxy` and `wallet-web`. The extension needs no install or remote scripts.

Both suites verify the [§5.3 known-answer test](https://www.rfc-editor.org/rfc/rfc9106.html#section-5.3) with 32 KiB, three passes, four lanes, password `01` × 32, salt `02` × 16, secret `03` × 8 and associated data `04` × 12. The expected 32-byte tag is `0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659`. The small memory setting is confined to the primitive test. A separate independent libargon2 and AES-GCM fixture exercises the full 64 MiB profile and exact header.

The library clears its working matrix on normal completion. The worker and caller clear mutable password, key and plaintext buffers they own. JavaScript strings, engine copies and native buffers have no guaranteed erasure. Peak process memory and latency on low-end devices remain uncalibrated. Offline guessing remains possible, particularly for weak passwords and old exports.

### 8.3 BIP-32 — delegation without curve arithmetic

[Bitcoin BIP-32](https://bips.dev/32/) derives a non-hardened child public point by adding a tweak point to a parent point. The relation `(k + t)G = kG + tG` is essential. ML-DSA-65/87 and SLH-DSA expose no such elliptic-curve public-key operation. **BIP-32 CKDpub cannot be applied to these keys.** This does not rule out other post-quantum delegation schemes or a read-only list of public accounts. R2 is flat and has no chain code, extended keys, hardened child export or public derivation path.

For a post-quantum chain starting with independent root authority, §3.5 offers a different isolation property. Keep the slower hash-based root offline and provision a separate operational key. A desk holding only that everyday backup cannot derive the root from it. Root-authorized replacement changes the epoch for future use while retaining the address. This is stronger containment than sharing the same v1 master seed across desks. It depends on genuinely independent inputs, separate custody and on-chain state. The combined WASM keygen returns both secrets, and replacement cannot undo past signatures. The v1 screens still expose a master seed capable of deriving every index under it. They lack per-desk delegation and a watch-only account manifest (W30).

### 8.4 BIP-39 — what a recovery string describes

[BIP-39](https://bips.dev/39/) appends the first `ENT/32` SHA-256 checksum bits to 128–256 bits of entropy and maps 11-bit groups to words. The English parser in §3.4 enforces this check. The Rust path also normalizes both inputs. A checksum cannot identify the intended passphrase. The optional BIP-39 passphrase changes the seed. The local vault passphrase re-encrypts the same seed (§4).

The [BIP-39 shortcomings](https://bips.dev/39/#shortcomings) matter for algorithm upgrades. A bare phrase encodes neither chain nor derivation version. `WalletBackupFile` records the chain, transparent derivation domain, role and account index. It cannot reconstruct the preceding mnemonic derivation, passphrase or address index. That advantage applies to the SDK record only. A hex seed has neither checksum nor descriptor, and the encrypted exports retain different subsets of metadata. Encoding an existing v1 seed as new mnemonic entropy and feeding it through §3.4 would derive another key. There is no inverse recovery operation here. Preserve the original derivation information when restoring.

The fixed devnet strings keep existing vectors reproducible. Changing them silently would change recovered keys. They do not define a portable mainnet hierarchy. The English-only exports add an integration surface without account-screen generation, restore or complete multilingual interoperability coverage (W31).

## 9. Formal model and executable boundary

The Lean model distinguishes appointment and standalone revocation. It proves root authorization and consent for appointment, rejects everyday self-appointment, requires root authority for revocation and excludes revoked epochs from transaction authorization.

The corresponding Rust control enum exposes `Appoint` and `Replace`. The wire names are `appoint_everyday_key` and `replace_everyday_key`. The root CLI supports replacement. The browser appointment wrapper constructs the initial control only. The Lean revoke transition supplies no evidence of a standalone Rust `RevokeKey` transaction. These theorems do not prove browser custody, parsing, WASM correctness or refinement of Rust to the model.

## 10. Open items and findings

| Scope | Limit on what the rules establish |
| --- | --- |
| Web and extension | The serving origin and popup code can read unlocked material. Clearing references cannot demonstrate memory erasure. Web idle leases may defer automatic lock. |
| SDK and WASM | Direct bindings bypass browser review. Self-verification checks the supplied bytes and cannot detect an earlier UI substitution. Legacy and appointed paths have different domain checks (W8). |
| Receipts and retries | An accepted account receipt is an RPC statement. The client does not verify a block certificate or state proof there. A retry can repeat submission. An in-flight poll can exceed the local deadline. |
| Amounts | Integer handling cannot recover digits already lost before parsing. Fractional and exponent tokens remain floating point. R25 gives no wider-number guarantee. |
| FastPay | A syntactically valid registry ID cannot authenticate the RPC roster. Direct hex key entry bypasses address lookup. |
| Delivery | Reuse detection sees available history only. Activation depends on the supplied network context. |

**CLOSED** means the original behavior is corrected on the named path. **PARTIAL** identifies the remaining boundary. Severity reflects the original finding for closed rows and the residual risk otherwise. High covers plausible direct loss or lockout, medium covers missing safeguards or evidence, and low covers narrower limits or documentation.

| ID | Severity | Status | Finding at this pin | Evidence |
| --- | --- | --- | --- | --- |
| W1 | High | CLOSED | RPC height updates no longer choose the popup derivation domain. Legacy signing needs its own pin. | `wallet-extension/popup/popup.js` |
| W2 | High | CLOSED | Extension import preserves supported counts and recovers files stripped of the count. | `wallet-extension/lib/keystore.js`, `wallet-extension/popup/popup.js` |
| W3 | High | CLOSED | Popup verifies the derived address before replacing storage or displaying the unlocked identity. | `wallet-extension/popup/popup.js` |
| W4 | High | CLOSED | Send uses exact asset precision and a tagged issued payment. | `wallet-web/src/components/Send.jsx`, `wallet-web/src/lib/public-route-smoke.e2e.js` |
| W5 | High | PARTIAL | Original unbounded v1 account quote finding **CLOSED** for browser, SDK and CLI defaults. Explicit overrides exist. Generic Option D account/order dispatch lacks a uniform ceiling. The export inventory only selects `wallet_sign_` names. | `crates/rpc_sdk/src/wallet_sdk.rs`, `crates/rpc_sdk/src/main.rs`, `crates/wallet_wasm/src/root_account_signing.rs`, `crates/rpc_sdk/src/root_accounts.rs`, `wallet-web/src/lib/wasm-lossless.test.js` |
| W6 | Medium | CLOSED | RPC conversion preserves 64-bit integers. | `crates/wallet_wasm/src/lib.rs` |
| W7 | Medium | CLOSED | English word list, checksum and both NFKD inputs enforced in Rust. | `crates/wallet_wasm/src/unified_kdf.rs`, `wallet-web/src/lib/wasm-lossless.test.js` |
| W8 | Medium | PARTIAL | Reviewed browser paths **CLOSED**. Direct legacy transfer signing compares chain ID but only validates genesis syntax and nonzero version. Raw Option D transfer takes its network from the quote. | `wallet-extension/lib/reviewed-signing.js`, `crates/rpc_sdk/src/wallet_sdk.rs`, `crates/types/src/transactions_mempool_receipts.rs`, `crates/wallet_wasm/src/root_account_signing.rs` |
| W9 | Medium | PARTIAL | Both clients authenticate a common v2 header. Outer file wrappers remain distinct and extension imports omit the optional genesis pin. | §4 |
| W10 | Medium | PARTIAL | V1 input-buffer finding **CLOSED**. JS strings, native KDF memory and borrowed Option D inputs remain outside the wipe guarantee. | `crates/wallet_wasm/src/lib.rs`, `crates/wallet_wasm/src/root_account_signing.rs`, §8.1 |
| W11 | Low | OPEN | Add Asset rejects trust limits above `MAX_SAFE`. | `wallet-web/src/lib/tx-builder.js`, `wallet-web/src/lib/tx-builder.test.js` |
| W12 | Low | CLOSED | Own data properties preserve `__proto__`. | `crates/wallet_wasm/src/lib.rs`, `wallet-web/src/lib/wasm-lossless.test.js` |
| W13 | Medium | PARTIAL | Extension CI and web legacy/mismatch scenarios added. Root restoration has fixed addresses. §11 supplies manual v1 checks. No equivalent CI assertion located for the §3.2 values, full malformed-backup matrix, forced self-check failure, real Chrome worker, web minimum-length and mixed-case refusals or endpoint scheme refusal. | `.github/workflows/product-security-ci.yml`, `wallet-web/src/lib/public-route-smoke.e2e.js`, `crates/rpc_sdk/src/root_accounts.rs`, §2.1 |
| W14 | Low | OPEN | Worker timeout clears its flag and address without locking a still-open popup. | `wallet-extension/background.js`, `wallet-extension/popup/popup.js` |
| W15 | Low | OPEN | No proof supplied here for exact decimal parsing, overflow refusal or formatting round-trip. | `wallet-extension/lib/units.js`, `wallet-web/src/lib/utils.js`, §9 |
| W16 | Medium | PARTIAL | Bridge and NAV parsing tests and strict ingress parsing narrow the audit gap. No general end-to-end integer guarantee across ancillary flows. Deposit expiry still uses unchecked Number addition. | `wallet-web/src/lib/amount-input.test.js`, `wallet-web/src/lib/shielded-navswap.js`, `wallet-web/src/lib/tx-builder.js` |
| W17 | Low | OPEN | Older designs still describe absent mnemonic code, old genesis/storage defaults or extension permissions and iteration counts. | `docs/specs/wallet-mnemonic-design.md`, `docs/specs/web-wallet.md`, `docs/specs/chrome-wallet.md`, R5–R8, R18 |
| W18 | Low | CLOSED | Excess native digits are refused without rounding. | `wallet-extension/lib/units.js`, `wallet-web/src/lib/utils.js` |
| W19 | Low | CLOSED | Plain extension submit remains. Confirmation requires strict success, code and local ID. | `wallet-extension/popup/popup.js`, `wallet-extension/lib/reviewed-signing.js` |
| W20 | Medium | CLOSED | Web no longer synthesizes acceptance from finality flags. | `wallet-web/src/lib/tx-builder.js`, `wallet-web/src/lib/tx-builder.test.js` |
| W21 | High | CLOSED | Popup and issued Send reuse the snapshot. Popup checks affirmative reserve. | `wallet-extension/popup/popup.js`, `wallet-web/src/components/Send.jsx`, `wallet-web/src/lib/tx-builder.test.js` |
| W22 | High | CLOSED | A prechecked box cannot skip popup preview. | `wallet-extension/popup/popup.js`, `wallet-extension/lib/popup-wallet.test.mjs` |
| W23 | High | CLOSED | Remote FastPay key must reproduce the entered address. | `wallet-web/src/lib/fastpay.js`, `wallet-web/src/lib/fastpay.test.js` |
| W24 | Medium | PARTIAL | WASM asset/escrow request binding **CLOSED**. Native SDK and CLI quote-only asset/escrow paths lack an independent request. NFT quote signing also lacks R26-style binding. | `crates/wallet_wasm/src/b23_signing.rs`, `crates/rpc_sdk/src/wallet_sdk.rs`, `crates/rpc_sdk/src/main.rs`, `crates/wallet_wasm/src/nft_signing.rs` |
| W25 | Low | CLOSED | Web keeps literal input through validation. | `wallet-web/src/components/Send.jsx`, `wallet-web/src/lib/public-route-smoke.e2e.js` |
| W26 | Low | PARTIAL | Popup balance/history errors **CLOSED**. Web asset fetch still clears on exception and can leave stale data for an unsuccessful response. | `wallet-extension/popup/popup.js`, `wallet-web/src/components/Send.jsx` |
| W27 | Low | PARTIAL | Memo sequence normalization **CLOSED**. Combined 512-byte error remains unreachable under individual caps totaling 384. | `wallet-extension/lib/reviewed-signing.js`, `wallet-web/src/lib/wasm-lossless.test.js`, `wallet-web/src/lib/tx-builder.js` |
| W28 | High | PARTIAL | Both wallets use Argon2id, verified migration and an RFC 9106 §5.3 vector gate. Low-end device calibration and guaranteed memory erasure remain open. | `wallet-extension/lib/keystore.js`, §8.2, §4.3 |
| W29 | Medium | OPEN | Self-verification varies across exports. The packaged checks do not provide a runtime trust anchor for the web origin or full external KAT coverage. | `wallet-web/src/lib/wasm-loader.js`, `scripts/test-public-artifact-policy`, §3.3 |
| W30 | Medium | OPEN | Single-account screens, no delegated v1 sub-seed or watch-only manifest. Option D keygen returns both secrets. No standalone revoke operation identified in the Rust control path. | `wallet-web/src/lib/utils.js`, `wallet-extension/lib/reviewed-signing.js`, `crates/wallet_wasm/src/root_account_signing.rs`, §9 |
| W31 | Medium | PARTIAL | Checksummed recovery and hardened derivation are implemented. The account screens still lack mnemonic discovery and multilingual support. | §3.1, §3.4 |

## 11. Reproduction

From the pinned repository root, with dependencies available, these checks separate package behavior from host implementations. The workflow runs extension tests, web tests, a build and Chromium checks. Running a host test does not rebuild the committed WASM.

```bash
git rev-parse HEAD
scripts/check-wallet-spec-symbols
sha256sum wallet-web/src/wasm/postfiat_wallet_wasm_bg.wasm wallet-extension/wasm/postfiat_wallet_wasm_bg.wasm
scripts/test-public-artifact-policy
npm --prefix wallet-extension test
npm --prefix wallet-web test
npm --prefix wallet-web run test:public-browser
cargo test --locked -p postfiat-crypto-provider --features new-devnet-accounts --lib -- acvp_ slh_ cross_scheme wrong_length
cargo test --locked -p postfiat-wallet-wasm --lib
cargo test --locked -p postfiat-wallet-wasm --features new-devnet-accounts --lib -- option_d_ wasm_fastpay_recovery
cargo test --locked -p postfiat-rpc-sdk --features new-devnet-accounts --lib -- restore_profile_one_spec_vector everyday_wallet_binds
cargo test --locked -p postfiat-rpc-sdk --lib -- wallet_ offer_ v1_backup
cargo test --locked -p postfiat-rpc-sdk --bin postfiat-rpc-sdk -- cli_fee_override cli_shield_batch_swap_json_requires
```

The following Node 20 check reads the public examples in §3.2 and tests the §3.4 mnemonic, reconstructs the derivation input independently and checks both binaries. It uses synthetic seeds and writes no backup files.

```bash
node --input-type=module <<'JS'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
const digest = (alg, data) => createHash(alg).update(data).digest('hex')
const spec = readFileSync('docs/specs/wallet-v1.md', 'utf8')
const rows = spec.split('\n').filter(line => /^\| `(?:11|00)` \| `postfiat-/.test(line))
assert.equal(rows.length, 3)
for (const dir of ['wallet-web/src/wasm', 'wallet-extension/wasm']) {
  const w = await import('./' + dir + '/postfiat_wallet_wasm.js')
  const bytes = readFileSync(dir + '/postfiat_wallet_wasm_bg.wasm')
  assert.equal(bytes.length, 6529763)
  assert.equal(digest('sha256', bytes), '0ce47642504af9075984a3871888645649873bbd36006e3b34a36b4c0906950a')
  w.initSync({ module: bytes })
  const preview = w.wallet_bip39_derive_public_preview(
    'abandon '.repeat(23) + 'art', 'TREZOR', 'postfiat-devnet-2', '01'.repeat(48), 0, 0)
  assert.equal(preview.kdf_version, 'postfiat-unified-bip39-kdf-v2')
  assert.equal(preview.ml_dsa_address, 'pfa736f868cb80868ffd6dbcfb2b1fdf7aeb676b66')
  assert.equal(preview.nostr_v2_pubkey_hex,
    '473e5f29edcdc870cf326131515ad65ebc9207e2ba7a64178ce9c48610e63d6a')
  for (const row of rows) {
    const [, byte, network, expectedSeed, expectedHash, address] =
      row.replaceAll('`', '').split('|').map(s => s.trim())
    const [chain, i] = network.split(' / ')
    const seed = byte.repeat(32)
    const d = 'postfiat.wallet.seed.v1'
    const payload = JSON.stringify([d, 'ML-DSA-65', chain, Number(i), 'transparent-spend', seed])
    assert.equal(digest('sha3-384', d + '\0' + payload).slice(0, 64), expectedSeed)
    const v = w.wallet_keygen(chain, seed, Number(i))
    assert.equal(digest('sha256', Buffer.from(v.public_key_hex, 'hex')), expectedHash)
    assert.equal(v.address, address)
  }
  const v = w.wallet_keygen('fixture', '11'.repeat(32), 0)
  const fields = { chain_id: 'fixture', genesis_hash: '01'.repeat(48), protocol_version: 1,
    to: v.address, amount: 1, fee: 1, sequence: 1 }
  const sign = (backup, f = fields) => w.wallet_sign_transfer_fields(backup, JSON.stringify(f))
  assert.equal(sign(v.backup_json).unsigned.fee, 1)
  for (const [key, bad] of Object.entries({ schema: '', algorithm_id: 'ML-DSA-87', kdf: '',
    derivation_domain: '', chain_id: '', account_index: -1, key_role: '', master_seed_hex: 'FF'.repeat(32) })) {
    assert.throws(() => sign(JSON.stringify({...JSON.parse(v.backup_json), [key]: bad })))
  }
  assert.throws(() => sign('{'))
  assert.throws(() => sign(v.backup_json, {...fields, sequence: 0 }))
  const domain = ['restore-vector', '01'.repeat(48), 1]
  const entropy = Buffer.from(Array.from({ length: 32 }, (_, i) => i)).toString('hex')
  const root = w.root_wallet_keygen(...domain, entropy, '22'.repeat(32))
  assert.equal(root.address, 'pfa16c83e4e57c2ea39e67992eff78323c42635f687eaf2746cd260970baa5415e')
  const tx = w.root_wallet_appoint_everyday(...domain, root.root_backup_json, root.everyday_backup_json, 128n)
  assert.equal(tx.algorithm_id, 'SLH-DSA-SHA2-256s')
  assert.equal(tx.signature_hex.length, 2 * 29792)
  console.log(dir, 'passed')
}
JS
```

## 12. Change history

| Revision | Where to inspect the shipped change |
| --- | --- |
| #466, #515 | Lossless RPC conversion and input handling. |
| #482, #497, #519 | Circuit selection and activation context. |
| #542 `60a06cec3` | `wallet-extension/lib/reviewed-signing.js`, `crates/rpc_sdk/src/wallet_sdk.rs`, `crates/wallet_wasm/src/unified_kdf.rs`. See sections 3.4, 4, 5.1, 7 and W1–W27. |
| #604 `1699e9b97` | FastPay recovery encoding. |
| #616 `769ccea41` | Root and everyday keys, appointment and account signing, `crates/wallet_wasm/src/root_account_signing.rs`. |
| #622 `bc441e38a` | Option D deposit, FastPay, C1 and message signing, `crates/wallet_wasm/src/root_account_signing.rs`. |
| #649 `157d7d4a8` | Canonical BFT threshold and apply guard, `wallet-web/src/lib/tx-builder.js`. |
| #660 | Orchard delivery binding. |
| #665 `cacc851c4` | Quote binding, duplicate refusal and owned input buffers, `crates/wallet_wasm/src/b23_signing.rs`, `crates/wallet_wasm/src/lib.rs`. |
| #666 `ca25d7d93` / #670 `779afd93f` | ML-KEM modulus check and packaged regression, `crates/types/src/pq_address.rs`, `wallet-web/src/lib/wasm-pq-address-fips203.test.js`. Separate fixture classification in `scripts/test-public-artifact-policy`. |
| #682 `797bd1040` | Delivery status and preflight through submission, `crates/node/src/lifecycle_queries.rs`, `wallet-web/src/lib/shielded-navswap.js`. |
| #691 `c845b0632` | Feature-enabled release, byte comparison, recovery test and extension ZIP size check, `scripts/build-wallet-wasm-release`, `wallet-proxy/test_gate8.js`. |

## Appendix: Academic Literature & Standards

1. [RFC 9106: Argon2 Memory-Hard Function for Password Hashing and Key Derivation](https://datatracker.ietf.org/doc/html/rfc9106) — Alex Biryukov, Daniel Dinu, Dmitry Khovratovich, Simon Josefsson (2021).
2. [BIP-32: Hierarchical Deterministic Wallets](https://github.com/bitcoin/bips/blob/master/bip-0032.mediawiki) — Pieter Wuille (2012), [CKDpriv, hardened child](https://bips.dev/32/#private-parent-key--private-child-key).
3. [BIP-39: Mnemonic Code for Generating Deterministic Keys](https://github.com/bitcoin/bips/blob/master/bip-0039.mediawiki) — Marek Palatinus, Pavol Rusnak, Aaron Voisine, Sean Bowe (2013), [Generating the mnemonic, 256-bit row and seed derivation](https://bips.dev/39/#generating-the-mnemonic).
4. [FIPS 204: Module-Lattice-Based Digital Signature Standard (ML-DSA)](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.204.pdf) — National Institute of Standards and Technology (NIST) (2024), Algorithms 1 and 6.

5. [FIPS 203, ML-KEM](https://csrc.nist.gov/pubs/fips/203/final) covers the modulus check in §3.6.
6. [FIPS 205, SLH-DSA](https://csrc.nist.gov/pubs/fips/205/final) covers the root signature family in §3.3.

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Argon2id prices password guesses in memory and time | V2 uses the RFC 9106 second recommended profile and authenticates the header | `wallet-extension/lib/keystore.js`, `wallet-web/src/lib/vault.js`, §8.2 | Old exported files retain PBKDF2. Device calibration and guaranteed erasure remain open. |
| [2] Hardened secret children | Role-separated HKDF and child-only signing backup | `crates/wallet_wasm/src/unified_kdf.rs` · `hardened_signing_child` | No watch-only extended keys |
| [3] Entropy and checksum | Enforce 24 English words before PBKDF2 and checksum new exports | `bip39_seed64_from_nfkd`, `recovery_code`, `backup_checksum` | Historical raw imports have no checksum |
| [4] Key generation and seed custody | ML-DSA-65 and ML-DSA-87 use distinct secret domains and zeroizing inputs | `crates/wallet_wasm/src/root_account_signing.rs` · `option_d_inputs`, `crates/rpc_sdk/src/root_accounts.rs` | Input randomness and JavaScript erasure cannot be proven |
